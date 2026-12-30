//! Selling at an NPC's store (0x7034 op 9) and buying back what was sold there
//! (0x7168) [F OpenVSRO, e404152d5]. The one sale of the vSRO server on record
//! tells the new gold (0x304E) before its answer, and gives the item number 1
//! in the list of what can be bought back [V capture, peer vSRO].
//!
//! What a store pays is up to [`price`], and a trader for goods to [`market`]. The
//! sale out of the bag of a transport pet ([`trade`]) comes down to the same.

use std::collections::BTreeMap;

use packets::agent::inventory::{
    InventoryOperationResponse, InventoryOperationResult, StoreBuyBackRequest,
    StoreBuyBackResponse, StoreSellRequest, BUYBACK_SLOT_NONE,
};
use packets::Packet;

use super::shop::STORE_OPTION;
use super::{character, market, price, trade};
use crate::features::inventory::api::{
    in_slot, operation, tell_gold, NOTHING_THERE, NOT_ENOUGH_GOLD, NO_AMOUNT, NO_ROOM,
    NO_SUCH_SLOT, TOO_MANY,
};
use crate::registrar::{Phases, Registrar};
use crate::store::{Item, BAG_START};
use crate::talk::counter;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Sold>();
    operation(r, sell);
    r.handle(buy_back, Phases::GAME);
    r.on_leave(|world, uid| {
        let gone_for_good = world.session_of(uid).is_none();
        let id = world.player(uid).map(|player| player.character.id);
        if let Some(id) = id.filter(|_| gone_for_good) {
            world.state_mut::<Sold>().0.remove(&id);
        }
    });
}

const MORE_THAN_A_STACK: u16 = 0x1815;
/// CanSell is 0.
const NOT_FOR_SALE: u16 = 0x183B;
const ITS_PET_IS_OUT: u16 = 0x18B7;
const STILL_WORN: u16 = 0x183F;
const NOT_IN_THE_LIST: u16 = 0x18D3;

/// What each character sold and what it was paid, the oldest first, by the
/// character's id in the store: the list outlasts a teleport, and not the
/// session.
#[derive(Default)]
struct Sold(BTreeMap<u32, Vec<(Item, u64)>>);

/// How many of them can be bought back.
const KEPT: usize = 5;

/// Sells `quantity` of what lies in `slot`. The refusals come in the original's
/// order.
fn sell(
    world: &mut World,
    uid: u32,
    request: StoreSellRequest,
) -> Result<InventoryOperationResult, u16> {
    let StoreSellRequest {
        slot,
        quantity,
        npc_unique_id: npc,
    } = request;
    let c = character(world, uid);
    if quantity == 0 {
        return Err(NO_AMOUNT);
    }
    if slot < BAG_START {
        return Err(STILL_WORN);
    }
    if slot >= c.inventory_size {
        return Err(NO_SUCH_SLOT);
    }
    let store = counter(world, uid, npc, STORE_OPTION)?;
    let held = in_slot(&c.bag, slot).ok_or(NOTHING_THERE)?;
    let price = offer(world, uid, store, &held, quantity)?;
    market::stock_up(world, npc, held.ref_id, quantity);
    let paid = pay(world, uid, store, held.ref_id, quantity, price);
    let c = &mut world.player_mut(uid).expect("found above").character;
    let item = take(&mut c.bag, slot, quantity);
    let number = keep(world, uid, item, paid);
    world.items_changed(uid, item.ref_id, -i32::from(quantity));
    Ok(InventoryOperationResult::sell(slot, quantity, npc, number))
}

/// What the model `store` pays the character `uid` for `quantity` of `held` before the tax, or
/// the code of the refusal.
pub(super) fn offer(
    world: &World,
    uid: u32,
    store: u32,
    held: &Item,
    quantity: u16,
) -> Result<u64, u16> {
    if world.is_out(held) {
        return Err(ITS_PET_IS_OUT);
    }
    trade::takes(world, uid, store, held)?;
    let refdata = world.refdata();
    let usual = price::paid(refdata, held.ref_id).ok_or(NOT_FOR_SALE)?;
    if u32::from(quantity) > refdata.max_stack(held.ref_id) {
        return Err(MORE_THAN_A_STACK);
    }
    if quantity > held.count {
        return Err(TOO_MANY);
    }
    let paid = market::paid(world, store, held.ref_id, quantity);
    Ok(paid.unwrap_or(usual * u64::from(quantity)))
}

/// Takes `quantity` of what lies in `slot`, where there is as much, out of `items`.
pub(super) fn take(items: &mut Vec<Item>, slot: u8, quantity: u16) -> Item {
    let at = items.iter().position(|item| item.slot == slot);
    let at = at.expect("somebody buys what lies there");
    match quantity < items[at].count {
        true => items[at].split(slot, quantity),
        false => items.remove(at),
    }
}

/// The character `uid` gets the gold for `quantity` of the item `ref_id`, which it still has, at
/// the model `store`: their `price` without the tax. A party shares what trade goods bring.
pub(super) fn pay(
    world: &mut World,
    uid: u32,
    store: u32,
    ref_id: u32,
    quantity: u16,
    price: u64,
) -> u64 {
    let tax = world.tax(store, uid, price);
    world.take_tax(store, tax);
    let paid = price.saturating_sub_signed(tax);
    let Some(profit) = trade::profit(world.refdata(), ref_id, quantity, price) else {
        receive(world, uid, paid);
        return paid;
    };
    let (profit, shares) = trade::shared(world, uid, profit, paid);
    for (uid, gold) in shares {
        receive(world, uid, gold);
    }
    world.traded(uid, paid, profit);
    paid
}

fn receive(world: &mut World, uid: u32, gold: u64) {
    let player = world.player_mut(uid).expect("who is paid is in the game");
    player.character.gold += gold;
    tell_gold(world, uid, 0);
}

/// The character `uid` can buy `item` back for what was `paid` from now on, if the item is not
/// sold for good. Its number in the list of what the character can.
pub(super) fn keep(world: &mut World, uid: u32, item: Item, paid: u64) -> u8 {
    let id = character(world, uid).id;
    let row = world.refdata().item(item.ref_id);
    if !row.is_some_and(|row| row.can_be_bought_back()) {
        return BUYBACK_SLOT_NONE;
    }
    let sold = world.state_mut::<Sold>().0.entry(id).or_default();
    if sold.len() == KEPT {
        sold.remove(0);
    }
    sold.push((item, paid));
    sold.len() as u8
}

/// 0x7168. What went through is answered with op 34 of 0xB034, and a refusal
/// with 0xB168.
fn buy_back(
    world: &mut World,
    session: SessionId,
    request: StoreBuyBackRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = match bring_back(world, uid, request) {
        Ok(done) => Packet::InventoryOperationResponse(InventoryOperationResponse {
            result: 1,
            operation: Some(done),
            error: None,
        }),
        Err(code) => Packet::StoreBuyBackResponse(StoreBuyBackResponse {
            result: 2,
            error: Some(code),
        }),
    };
    world.send(session, answer);
    Ok(())
}

/// The item sold comes back as it was, to the first free slot, for what was
/// paid for it.
fn bring_back(
    world: &mut World,
    uid: u32,
    request: StoreBuyBackRequest,
) -> Result<InventoryOperationResult, u16> {
    counter(world, uid, request.npc_unique_id, STORE_OPTION)?;
    let c = character(world, uid);
    let sold = world.state::<Sold>().0.get(&c.id);
    let index = usize::from(request.index);
    let (item, price) = *sold
        .and_then(|sold| sold.get(index))
        .ok_or(NOT_IN_THE_LIST)?;
    if price > c.gold {
        return Err(NOT_ENOUGH_GOLD);
    }
    let slot = c.free_slots().next().ok_or(NO_ROOM)?;
    let id = c.id;
    if let Some(sold) = world.state_mut::<Sold>().0.get_mut(&id) {
        sold.remove(index);
    }
    let c = &mut world.player_mut(uid).expect("found above").character;
    c.gold -= price;
    c.bag.push(Item { slot, ..item });
    tell_gold(world, uid, 0);
    world.items_changed(uid, item.ref_id, item.count.into());
    Ok(InventoryOperationResult::BuyBack {
        slot,
        slot_buyback: request.index,
        quantity: item.count,
    })
}
