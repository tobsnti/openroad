//! What the traders do in the open window: put an item in and take it back,
//! offer gold, lock, agree and leave. The checks, their order and their codes
//! are the original's [F OpenVSRO, 3fd41c714], the order of the packets is the
//! vSRO server's [V capture, peer vSRO].

use packets::agent::exchange::{
    ExchangeApproveRequest, ExchangeApproveResponse, ExchangeCompleted, ExchangeConfirmRequest,
    ExchangeConfirmResponse, ExchangeExitRequest, ExchangeExitResponse, ExchangeGoldUpdate,
    ExchangeItemsUpdate, ExchangePlayerConfirmed, StagedItem,
};
use packets::agent::inventory::{
    ExchangeGoldRequest, ExchangePutRequest, ExchangeTakeBackRequest, InventoryOperationResult,
};
use packets::Packet;

use super::state::{Side, Trades, WRONG_STEP};
use super::{asked, end, tell, tell_both, CALLED_OFF};
use crate::features::inventory::api::{
    hand_over, operation, Deed, DEAL_IMPOSSIBLE, NOTHING_OFFERED, NOTHING_THERE, NO_SUCH_SLOT,
};
use crate::held::held_item;
use crate::registrar::{Phases, Registrar};
use crate::spirit;
use crate::store::{Item, BAG_START};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    operation(r, put);
    operation(r, take_back);
    operation(r, offer_gold);
    r.handle(lock, Phases::GAME);
    r.handle(agree, Phases::GAME);
    r.handle(leave, Phases::GAME);
}

/// The most gold one offer holds; the original cuts a higher amount down to it
/// [F OpenVSRO, 3fd41c714].
const MOST_GOLD: i64 = 1_000_000_000;

// The codes of a refused request, `{2, code}` [F OpenVSRO, 3fd41c714].
const NO_TRADE: u16 = 0x181B;
const NO_GOLD: u16 = 0x1829;
const NOT_TRADABLE: u16 = 0x183A;
const ITS_PET_IS_OUT: u16 = 0x18B6;
/// It is a devil's spirit, and awake [F OpenVSRO, e404152d5].
const AWAKE: u16 = 0x18FA;

/// A trade in the item log [F OpenVSRO, 3fd41c714]; which of the two for gold is
/// whose is [U]. The original writes those only for an amount below 0, so never.
const TRADE: Deed = Deed {
    item: (57, 58),
    gold: (59, 60),
};

type Operation = Result<InventoryOperationResult, u16>;

/// The refusals that end the trade as well.
const ENDING: [u16; 3] = [WRONG_STEP, NOTHING_OFFERED, DEAL_IMPOSSIBLE];

/// 0x7034 op 4: the item goes into the offer. Its owner is told the whole
/// offer; the partner sees nothing before the lock.
fn put(world: &mut World, uid: u32, request: ExchangePutRequest) -> Operation {
    let source = request.source;
    let number = offer_item(world, uid, source);
    let number = number.and_then(|number| show_own(world, uid).map(|()| number));
    end_if_refused(world, uid, &number);
    number.map(|number| InventoryOperationResult::InventoryToExchange { source, number })
}

/// Puts the item of the bag slot `source` into the offer of `uid`; its number.
/// What is worn cannot be offered.
fn offer_item(world: &mut World, uid: u32, source: u8) -> Result<u8, u16> {
    if source < BAG_START {
        return Err(NO_SUCH_SLOT);
    }
    let mut bag = world.player(uid).ok_or(NO_TRADE)?.character.bag.iter();
    let item = *bag.find(|held| held.slot == source).ok_or(NOTHING_THERE)?;
    if !world.refdata().can_trade(item.ref_id) {
        return Err(NOT_TRADABLE);
    }
    if world.is_out(&item) {
        return Err(ITS_PET_IS_OUT);
    }
    if spirit::time_left(&item) > 0 {
        return Err(AWAKE);
    }
    let (_, partner) = sides(world, uid)?;
    let partner = world.player(partner.uid).ok_or(NO_TRADE)?;
    let room = partner.character.free_slots().count();
    sides_mut(world, uid)?.0.put(item, room)
}

/// 0x7034 op 5: the item leaves the offer, which its owner is told as a whole.
fn take_back(world: &mut World, uid: u32, request: ExchangeTakeBackRequest) -> Operation {
    let number = request.number;
    let taken = sides_mut(world, uid).and_then(|(side, _)| side.take_back(number));
    let taken = taken.and_then(|()| show_own(world, uid));
    end_if_refused(world, uid, &taken);
    taken.map(|()| InventoryOperationResult::ExchangeToInventory { number })
}

/// 0x7034 op 13: the gold of the offer, in place of what it was. No gold is
/// refused.
fn offer_gold(world: &mut World, uid: u32, request: ExchangeGoldRequest) -> Operation {
    let amount = (request.amount as i64).clamp(0, MOST_GOLD) as u64;
    if amount == 0 {
        return Err(NO_GOLD);
    }
    let held = world.player(uid).map_or(0, |player| player.character.gold);
    let offered = sides_mut(world, uid).and_then(|(side, _)| side.offer_gold(amount, held));
    end_if_refused(world, uid, &offered);
    offered.map(|()| InventoryOperationResult::InventoryGoldToExchange { amount })
}

/// 0x7082: the offer is locked, and now the partner sees it.
fn lock(world: &mut World, session: SessionId, _: ExchangeConfirmRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let locked = sides_mut(world, uid).and_then(|(side, partner)| side.lock(partner));
    let locked = locked.and_then(|()| show_own(world, uid));
    let locked = locked.and_then(|()| show_partner(world, uid));
    let (result, error_code) = outcome(locked);
    let answer = ExchangeConfirmResponse { result, error_code };
    world.send(session, Packet::ExchangeConfirmResponse(answer));
    end_if_refused(world, uid, &locked);
    Ok(())
}

/// 0x7083: the character agrees, and with the second yes the offers change
/// hands. The partner is not told of the first.
fn agree(world: &mut World, session: SessionId, _: ExchangeApproveRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let both = sides_mut(world, uid).and_then(|(side, partner)| side.agree(partner));
    let traders = both.and_then(|both| match both {
        true => complete(world, uid).map(Some),
        false => Ok(None),
    });
    let (result, error_code) = outcome(traders.map(|_| ()));
    let answer = ExchangeApproveResponse { result, error_code };
    world.send(session, Packet::ExchangeApproveResponse(answer));
    if let Ok(Some(traders)) = traders {
        tell_both(world, traders, Packet::ExchangeCompleted(ExchangeCompleted));
    }
    end_if_refused(world, uid, &traders);
    Ok(())
}

/// The offers of the trade of `uid` change hands and the trade is over, or
/// nothing happens; the traders.
fn complete(world: &mut World, uid: u32) -> Result<[u32; 2], u16> {
    let (side, partner) = sides(world, uid)?;
    let traders = [side, partner].map(|side| (side.uid, side.offer().clone()));
    hand_over(world, TRADE, &traders)?;
    world.state_mut::<Trades>().close(uid);
    Ok(traders.map(|(uid, _)| uid))
}

/// 0x7084: the character leaves the trade, open or only asked for.
fn leave(world: &mut World, session: SessionId, _: ExchangeExitRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let left = end(world, uid, CALLED_OFF).then_some(()).ok_or(NO_TRADE);
    let (result, error_code) = outcome(left);
    let answer = ExchangeExitResponse { result, error_code };
    world.send(session, Packet::ExchangeExitResponse(answer));
    Ok(())
}

/// The result and the code of an answer to 0x7082, 0x7083 and 0x7084.
fn outcome(done: Result<(), u16>) -> (u8, Option<u16>) {
    match done {
        Ok(()) => (1, None),
        Err(code) => (2, Some(code)),
    }
}

/// Ends the trade of `uid` if `done` is a refusal that does. After a lock both
/// traders heard of it behind the refusal [V capture, peer vSRO]; that they do
/// ahead of it when an offer changes is [U].
fn end_if_refused<T>(world: &mut World, uid: u32, done: &Result<T, u16>) {
    if let Some(code) = done.as_ref().err().filter(|code| ENDING.contains(code)) {
        end(world, uid, *code);
    }
}

/// The character `uid` as a trader, and its partner.
fn sides(world: &World, uid: u32) -> Result<(&Side, &Side), u16> {
    world.state::<Trades>().of(uid).ok_or(missing(world, uid))
}

fn sides_mut(world: &mut World, uid: u32) -> Result<(&mut Side, &mut Side), u16> {
    let missing = missing(world, uid);
    world.state_mut::<Trades>().of_mut(uid).ok_or(missing)
}

/// Why `uid` has no window: a trade it asks or is asked for is not that far.
fn missing(world: &World, uid: u32) -> u16 {
    asked(world, uid).map_or(NO_TRADE, |_| WRONG_STEP)
}

/// 0x308C to the character `uid`: its own offer. One that cannot be written,
/// and so not be seen, cannot be traded.
fn show_own(world: &mut World, uid: u32) -> Result<(), u16> {
    let (side, _) = sides(world, uid)?;
    let classes = world.refdata().items();
    let own = listed(world, side)
        .and_then(|items| ExchangeItemsUpdate::for_owner(uid, &items, classes))
        .ok_or(DEAL_IMPOSSIBLE)?;
    tell(world, uid, Packet::ExchangeItemsUpdate(own));
    Ok(())
}

/// The offer of `uid` to its partner: the items (0x308C), the gold (0x3089)
/// and that it is locked (0x3086).
fn show_partner(world: &mut World, uid: u32) -> Result<(), u16> {
    let (side, partner) = sides(world, uid)?;
    let (partner, gold) = (partner.uid, side.offer().gold);
    let classes = world.refdata().items();
    let offered = listed(world, side)
        .and_then(|items| ExchangeItemsUpdate::for_partner(uid, &items, classes))
        .ok_or(DEAL_IMPOSSIBLE)?;
    for packet in [
        Packet::ExchangeItemsUpdate(offered),
        Packet::ExchangeGoldUpdate(ExchangeGoldUpdate::Gold(gold)),
        Packet::ExchangePlayerConfirmed(ExchangePlayerConfirmed),
    ] {
        tell(world, partner, packet);
    }
    Ok(())
}

/// The items of an offer as the wire lists them, all or none.
fn listed(world: &World, side: &Side) -> Option<Vec<StagedItem>> {
    let numbered = (0..).zip(&side.offer().items);
    let listed = numbered.map(|(number, item)| {
        Some(StagedItem {
            bag_slot: item.slot,
            item: held_item(
                &Item {
                    slot: number,
                    ..*item
                },
                world,
            )?,
        })
    });
    listed.collect()
}
