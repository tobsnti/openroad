//! Selling at an NPC's store (0x7034 op 9) and buying back what was sold there
//! (0x7168) [F OpenVSRO, e404152d5]. The one sale of the vSRO server on record
//! tells the new gold (0x304E) before its answer, and gives the item number 1
//! in the list of what can be bought back [V capture, peer vSRO].
//!
//! A price is the SellPrice of the user's itemdata, which the client shows as
//! well. The vSRO server's database has twice as much for Chinese equipment:
//! that sale brought 525, and the itemdata says 262.

use std::collections::BTreeMap;

use packets::agent::inventory::{
    InventoryOperationResponse, InventoryOperationResult, StoreBuyBackRequest,
    StoreBuyBackResponse, StoreSellRequest,
};
use packets::Packet;

use super::shop::{tell_gold, NOT_ENOUGH_GOLD, STORE_OPTION};
use super::talk::counter;
use crate::features::inventory::api::{
    operation, NOTHING_THERE, NO_AMOUNT, NO_ROOM, NO_SUCH_SLOT, TOO_MANY,
};
use crate::registrar::{Phases, Registrar};
use crate::store::{Item, BAG_START};
use crate::world::{Player, Reason, SessionId, World};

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
    let c = &player(world, uid).character;
    if quantity == 0 {
        return Err(NO_AMOUNT);
    }
    if slot < BAG_START {
        return Err(STILL_WORN);
    }
    if slot >= c.inventory_size {
        return Err(NO_SUCH_SLOT);
    }
    counter(world, uid, npc, STORE_OPTION)?;
    let held = c.bag.iter().find(|item| item.slot == slot).copied();
    let held = held.ok_or(NOTHING_THERE)?;
    let refdata = world.refdata();
    let row = i32::try_from(held.ref_id).ok();
    let row = row.and_then(|id| refdata.items().get(&id));
    let price = row.and_then(|row| row.sell_price()).ok_or(NOT_FOR_SALE)?;
    if u32::from(quantity) > refdata.max_stack(held.ref_id) {
        return Err(MORE_THAN_A_STACK);
    }
    if quantity > held.count {
        return Err(TOO_MANY);
    }
    let paid = price * u64::from(quantity);
    let c = &mut world.player_mut(uid).expect("found above").character;
    c.bag.retain_mut(|item| {
        if item.slot == slot {
            item.count -= quantity;
        }
        item.count > 0
    });
    c.gold += paid;
    let id = c.id;
    let sold = world.state_mut::<Sold>().0.entry(id).or_default();
    if sold.len() == KEPT {
        sold.remove(0);
    }
    let item = Item {
        count: quantity,
        ..held
    };
    sold.push((item, paid));
    let number = sold.len() as u8;
    tell_gold(world, uid);
    Ok(InventoryOperationResult::sell(slot, quantity, npc, number))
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
    let c = &player(world, uid).character;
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
    tell_gold(world, uid);
    Ok(InventoryOperationResult::BuyBack {
        slot,
        slot_buyback: request.index,
        quantity: item.count,
    })
}

fn player(world: &World, uid: u32) -> &Player {
    let player = world.player(uid);
    player.expect("a character in the game has a player")
}
