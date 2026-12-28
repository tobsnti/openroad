//! What a visitor of a stall does: it enters (0x70B3), buys (0x70B4) and leaves
//! (0x70B5) [F OpenVSRO, 3fd41c714].

use packets::agent::stall::{
    StallBuyRequest, StallBuyResponse, StallEntityAction, StallLeaveRequest, StallLeaveResponse,
    StallSnapshot, StallTalkRequest, StallTalkResponse,
};
use packets::Packet;

use super::state::{Stalls, Ware};
use super::{is_busy, listing, rows, tell_everyone_at, BUSY, SHOWN};
use crate::features::combat::api::break_off;
use crate::features::inventory::api::{hand_over, Deed, Offer};
use crate::registrar::{Phases, Registrar};
use crate::walk::distance;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(enter, Phases::GAME);
    r.handle(buy, Phases::GAME);
    r.handle(leave, Phases::GAME);
}

/// How far from its owner a stall is entered. Nobody looks at the distance
/// again after that.
const REACH: f32 = 100.0;

/// A sale in the item log [F OpenVSRO, 3fd41c714]. The original has one number
/// for gold, and writes it only above 100,000.
const SALE: Deed = Deed {
    item: (0x4B, 0x4D),
    gold: (0x50, 0x50),
};

// The codes of `{2, code}`; most are named after the client's text keys for
// them.
/// The uid is not one the client was shown.
const UNKNOWN_TARGET: u16 = 0;
/// The buy did not go through.
const NOT_BOUGHT: u16 = 2;
/// The uid is not a player's.
const INVALID_TARGET: u16 = 3;
const TOO_FAR: u16 = 4;
const NOT_A_VISITOR: u16 = 0x3C0F;
const NOT_ENOUGH_GOLD: u16 = 0x3C11;
const INVENTORY_FULL: u16 = 0x3C12;
/// The character has no stall, or a full one. The client has a text for a full
/// one (0x3C18), which the original's server never sends.
const NO_STALL_FOR_ME: u16 = 0x3C2A;
const NOT_ON_SALE: u16 = 0x3C2E;

/// 0x70B3: whoever is at the stall is told who comes, and the visitor gets all
/// of it: the owner's note, what is for sale, and who else is there.
fn enter(world: &mut World, session: SessionId, request: StallTalkRequest) -> Result<(), Reason> {
    let (uid, owner) = (world.uid(session)?, request.unique_id);
    let answer = match may_enter(world, session, uid, owner) {
        Err(code) => StallTalkResponse::Failure {
            result: 2,
            error_code: Some(code),
        },
        Ok(()) => {
            break_off(world, uid);
            let coming = StallEntityAction::Enter { unique_id: uid };
            tell_everyone_at(world, owner, Packet::StallEntityAction(coming));
            let shown = shown(world, owner);
            let stall = world.state_mut::<Stalls>().of_mut(owner);
            stall.expect("it may be entered").enter(uid);
            shown
        }
    };
    world.send(session, Packet::StallTalkResponse(answer));
    Ok(())
}

/// Whether the character `uid` may enter the stall of `owner`, or why not.
fn may_enter(world: &World, session: SessionId, uid: u32, owner: u32) -> Result<(), u16> {
    if is_busy(world, uid) {
        return Err(BUSY);
    }
    if !world.knows(session, owner) {
        return Err(UNKNOWN_TARGET);
    }
    let (Some(me), Some(other)) = (world.player(uid), world.player(owner)) else {
        return Err(INVALID_TARGET);
    };
    if distance(me.character.position, other.character.position) > REACH {
        return Err(TOO_FAR);
    }
    match world.state::<Stalls>().of(owner) {
        Some(stall) if !stall.is_full() => Ok(()),
        _ => Err(NO_STALL_FOR_ME),
    }
}

/// The stall of `owner` as 0xB0B3 shows it to a visitor who is about to enter.
/// Its title is not in it: the client has that from the owner's spawn.
fn shown(world: &World, owner: u32) -> StallTalkResponse {
    let stall = world.state::<Stalls>().of(owner);
    let stall = stall.expect("it may be entered");
    let snapshot = StallSnapshot {
        rows: rows(stall, world),
        viewers: stall.visitors().to_vec(),
    };
    StallTalkResponse::Success {
        unique_id: owner,
        message: stall.note().to_owned(),
        is_open: stall.is_on_sale(),
        flea_market_mode: stall.mode(),
        raw_tail: snapshot.write(world.refdata().items()).expect(SHOWN),
    }
}

/// 0x70B5.
fn leave(world: &mut World, session: SessionId, _: StallLeaveRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let left = go(world, uid);
    let answer = StallLeaveResponse {
        result: if left { 1 } else { 2 },
        error_code: (!left).then_some(NOT_A_VISITOR),
    };
    world.send(session, Packet::StallLeaveResponse(answer));
    Ok(())
}

/// The character `uid` leaves the stall it is at, if it is at one, and those who
/// stay are told. Whether it was at one.
pub(super) fn go(world: &mut World, uid: u32) -> bool {
    let stalls = world.state_mut::<Stalls>();
    let Some(owner) = stalls.visited_by(uid) else {
        return false;
    };
    let stall = stalls.of_mut(owner).expect("it is visited");
    stall.leave(uid);
    let left = StallEntityAction::Exit { unique_id: uid };
    tell_everyone_at(world, owner, Packet::StallEntityAction(left));
    true
}

/// 0x70B4. The order of the packets matters: the buyer's client copies the item
/// out of the stall into its bag when it gets 0xB0B4, and 0x30B7 takes the item
/// off the list [F OpenVSRO, e404152d5].
fn buy(world: &mut World, session: SessionId, request: StallBuyRequest) -> Result<(), Reason> {
    let (uid, slot) = (world.uid(session)?, request.stall_slot);
    let sold = sell(world, uid, slot);
    let answer = StallBuyResponse {
        result: if sold.is_ok() { 1 } else { 2 },
        stall_slot: sold.is_ok().then_some(slot),
        error_code: sold.err(),
    };
    world.send(session, Packet::StallBuyResponse(answer));
    if let Ok(owner) = sold {
        tell_sold(world, uid, (owner, slot), false);
    }
    Ok(())
}

/// Everyone at the stall of `owner` hears that the character `uid` bought what was in `slot`.
pub(super) fn tell_sold(world: &mut World, uid: u32, (owner, slot): (u32, u8), by_network: bool) {
    let buyer = world.player(uid);
    let bought = StallEntityAction::Buy {
        stall_slot: slot,
        buyer_name: buyer.map_or(String::new(), |b| b.character.name.clone()),
        by_network,
        raw_rows: listing(world, owner),
    };
    tell_everyone_at(world, owner, Packet::StallEntityAction(bought));
}

/// The character `uid` buys what is in `slot` of the stall it is at; whose it
/// was.
fn sell(world: &mut World, uid: u32, slot: u8) -> Result<u32, u16> {
    let stalls = world.state::<Stalls>();
    let owner = stalls.visited_by(uid).ok_or(NOT_A_VISITOR)?;
    let stall = stalls.of(owner).ok_or(NOT_A_VISITOR)?;
    if !stall.is_on_sale() {
        return Err(NOT_ON_SALE);
    }
    let ware = stall.ware(slot)?;
    let buyer = &world.player(uid).ok_or(NOT_BOUGHT)?.character;
    if buyer.gold < ware.price {
        return Err(NOT_ENOUGH_GOLD);
    }
    if buyer.free_slots().next().is_none() {
        return Err(INVENTORY_FULL);
    }
    pass(world, uid, (owner, slot), ware).map_err(|_| NOT_BOUGHT)?;
    Ok(owner)
}

/// The character `uid` has `ware`, which was in `slot` of the stall of `owner`, for its price. The
/// item lands in the first free slot of its bag, where its client puts it as well
/// [F OpenVSRO, e404152d5].
pub(super) fn pass(
    world: &mut World,
    uid: u32,
    (owner, slot): (u32, u8),
    ware: Ware,
) -> Result<(), u16> {
    let pays = Offer {
        gold: ware.price,
        ..Offer::default()
    };
    let gives = Offer {
        items: vec![ware.item],
        ..Offer::default()
    };
    hand_over(world, SALE, &[(uid, pays), (owner, gives)])?;
    let stall = world.state_mut::<Stalls>().of_mut(owner);
    stall.expect("it had the ware").sold(slot);
    Ok(())
}
