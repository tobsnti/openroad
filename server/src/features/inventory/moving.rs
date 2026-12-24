//! Moving an item of the inventory (0x7034 op 0) [F OpenVSRO, e404152d5].

use packets::agent::inventory::{ChainedMove, InventoryMoveRequest, InventoryOperationResult};
use packets::SubKind;

use super::operation::{operation, NOTHING_THERE, NO_SUCH_SLOT};
use super::wearing;
use crate::registrar::Registrar;
use crate::store::{Item, BAG_START};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    operation(r, relocate);
}

/// Nothing goes from one worn slot to another.
const NOT_POSSIBLE: u16 = 5;
/// More than the stack holds.
const TOO_MANY: u16 = 0x1814;
const NO_AMOUNT: u16 = 0x1829;

/// Moves an item to another slot of the bag, or puts it on or takes it off
/// ([`wearing`]): the slots before the bag are worn.
fn relocate(
    world: &mut World,
    uid: u32,
    request: InventoryMoveRequest,
) -> Result<InventoryOperationResult, u16> {
    let InventoryMoveRequest {
        source,
        target,
        amount,
    } = request;
    match (source < BAG_START, target < BAG_START) {
        (false, false) => {}
        (true, true) => return Err(NOT_POSSIBLE),
        _ => {
            let exchanges = wearing::change(world, uid, source, target)?;
            let (asked, others) = exchanges.split_first().expect("the one asked for");
            let chained = others.iter().map(|other| ChainedMove {
                op: InventoryMoveRequest::KIND,
                source: other.from,
                target: other.to,
                amount: 0,
            });
            return Ok(InventoryOperationResult::Move {
                source: asked.from,
                target: asked.to,
                amount,
                chained: chained.collect(),
            });
        }
    }
    let player = world.player(uid);
    let character = &player
        .expect("a character in the game has a player")
        .character;
    if source == target || source.max(target) >= character.inventory_size {
        return Err(NO_SUCH_SLOT);
    }
    let held = character.bag.iter().find(|item| item.slot == source);
    let ref_id = held.ok_or(NOTHING_THERE)?.ref_id;
    let most = world.refdata().max_stack(ref_id);
    let most = u16::try_from(most).unwrap_or(u16::MAX);
    let bag = &mut world.player_mut(uid).expect("found above").character.bag;
    let amount = shift(bag, source, target, amount, most)?;
    Ok(InventoryOperationResult::Move {
        source,
        target,
        amount,
        chained: Vec::new(),
    })
}

/// Moves `amount` of what lies in `source` to `target`, of which one slot holds
/// `most`, and returns how many went. An empty slot takes a part of a stack,
/// too. A stack of the same item takes what it has room for, whatever the
/// amount. Anything else in `target` changes places with it, and an item that
/// does not stack always goes whole.
fn shift(
    items: &mut Vec<Item>,
    source: u8,
    target: u8,
    amount: u16,
    most: u16,
) -> Result<u16, u16> {
    let at = |slot| items.iter().position(|item| item.slot == slot);
    let (from, to) = (at(source).ok_or(NOTHING_THERE)?, at(target));
    if amount == 0 {
        return Err(NO_AMOUNT);
    }
    let held = items[from];
    let Some(to) = to else {
        if most > 1 && amount > held.count {
            return Err(TOO_MANY);
        }
        if most > 1 && amount < held.count {
            items[from].count -= amount;
            items.push(Item {
                slot: target,
                count: amount,
                ..held
            });
        } else {
            items[from].slot = target;
        }
        return Ok(amount);
    };
    let room = most.saturating_sub(items[to].count);
    if items[to].ref_id != held.ref_id || room == 0 {
        (items[from].slot, items[to].slot) = (target, source);
        return Ok(amount);
    }
    let moved = held.count.min(room);
    items[to].count += moved;
    items[from].count -= moved;
    if items[from].count == 0 {
        items.remove(from);
    }
    Ok(moved)
}
