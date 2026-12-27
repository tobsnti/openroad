//! Moving an item of the inventory (0x7034 op 0) [F OpenVSRO, e404152d5].

use std::ops::Range;

use packets::agent::inventory::{ChainedMove, InventoryMoveRequest, InventoryOperationResult};
use packets::SubKind;

use super::operation::{
    answer, lasting_operation, NOTHING_THERE, NOT_POSSIBLE, NO_AMOUNT, NO_ROOM, NO_SUCH_SLOT,
    TOO_MANY,
};
use super::wearing::{self, Exchange};
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::{Item, BAG_START};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    lasting_operation(r, relocate);
}

/// Moves an item to another slot of the bag, or puts it on or takes it off
/// ([`wearing`]): the slots before the bag are worn. `None` when a module has the
/// worn slot and ends the move itself ([`Registrar::worn_slot`]).
fn relocate(
    world: &mut World,
    uid: u32,
    request: InventoryMoveRequest,
) -> Result<Option<InventoryOperationResult>, u16> {
    let InventoryMoveRequest {
        source,
        target,
        amount,
    } = request;
    match (source < BAG_START, target < BAG_START) {
        (false, false) => {}
        (true, true) => return Err(NOT_POSSIBLE),
        _ => {
            if let Some(change) = world.worn_slot(source.min(target)) {
                return change(world, uid, request).map(|()| None);
            }
            let exchanges = wearing::change(world, uid, source, target)?;
            return Ok(Some(moved(&exchanges, amount)));
        }
    }
    let player = world.player(uid);
    let character = &player
        .expect("a character in the game has a player")
        .character;
    if source == target || source.max(target) >= character.inventory_size {
        return Err(NO_SUCH_SLOT);
    }
    let held = in_slot(&character.bag, source).ok_or(NOTHING_THERE)?;
    let most = most_in_slot(world.refdata(), &held);
    let bag = &mut world.player_mut(uid).expect("found above").character.bag;
    let amount = shift(bag, source, target, amount, most)?;
    Ok(Some(InventoryOperationResult::Move {
        source,
        target,
        amount,
        chained: Vec::new(),
    }))
}

/// What the client is told of `exchanges`, the one it asked for first.
fn moved(exchanges: &[Exchange], amount: u16) -> InventoryOperationResult {
    let (asked, others) = exchanges.split_first().expect("the one asked for");
    let chained = others.iter().map(|other| ChainedMove {
        op: InventoryMoveRequest::KIND,
        source: other.from,
        target: other.to,
        amount: 0,
    });
    InventoryOperationResult::Move {
        source: asked.from,
        target: asked.to,
        amount,
        chained: chained.collect(),
    }
}

/// Ends the move of the character `uid` into or out of a worn slot that is a
/// module's ([`Registrar::worn_slot`]), or refuses it with a code, and answers the
/// client.
pub(crate) fn finish_move(world: &mut World, uid: u32, request: Result<InventoryMoveRequest, u16>) {
    let done = request.and_then(|request| {
        let exchange = wearing::exchange(world, uid, &request)?;
        wearing::carry_out(world, uid, &[exchange]);
        Ok(moved(&[exchange], request.amount))
    });
    if let Some(session) = world.session_of(uid) {
        world.send(session, answer(done));
    }
}

/// Moves `amount` of what lies in `source` to `target` in a container that is not
/// the character's own bag and has `size` slots, and returns how many went. As
/// [`shift`], but no stack is split there [F OpenVSRO, e404152d5].
pub(crate) fn rearrange(
    refdata: &RefData,
    items: &mut Vec<Item>,
    size: u8,
    (source, target): (u8, u8),
    amount: u16,
) -> Result<u16, u16> {
    if source == target || source.max(target) >= size {
        return Err(NO_SUCH_SLOT);
    }
    let held = in_slot(items, source).ok_or(NOTHING_THERE)?;
    if in_slot(items, target).is_none() && (1..held.count).contains(&amount) {
        return Err(NOT_POSSIBLE);
    }
    shift(items, source, target, amount, most_in_slot(refdata, &held))
}

/// Where an item lands that comes from another container: in the slot `asked`
/// for, or in the first free one of `slots` when something lies there. A slot
/// that is not one of them is refused with `outside`.
pub(crate) fn landing(
    items: &[Item],
    mut slots: Range<u8>,
    asked: u8,
    outside: u16,
) -> Result<u8, u16> {
    if !slots.contains(&asked) {
        return Err(outside);
    }
    let is_free = |slot: &u8| in_slot(items, *slot).is_none();
    let first_free = slots.find(is_free);
    let slot = Some(asked).filter(is_free).or(first_free);
    slot.ok_or(NO_ROOM)
}

/// `found` comes among `items`: onto the first stack of the same item that takes
/// all of it, of which one slot holds `most`, else into the first free one of
/// `slots`. It is never divided [F OpenVSRO, e404152d5]. Returns it as it lies there
/// now, a stack with its new count.
pub(crate) fn add(
    items: &mut Vec<Item>,
    slots: Range<u8>,
    most: u32,
    found: Item,
) -> Result<Item, u16> {
    let takes_it = |held: &&mut Item| {
        held.ref_id == found.ref_id && u32::from(held.count) + u32::from(found.count) <= most
    };
    let stacks = items.iter_mut().filter(takes_it);
    if let Some(stack) = stacks.min_by_key(|held| held.slot) {
        stack.count += found.count;
        return Ok(*stack);
    }
    let first = slots.start;
    let slot = landing(items, slots, first, NO_ROOM)?;
    let item = Item { slot, ..found };
    items.push(item);
    Ok(item)
}

pub(crate) fn in_slot(items: &[Item], slot: u8) -> Option<Item> {
    items.iter().find(|item| item.slot == slot).copied()
}

/// How many of `item` one slot holds.
fn most_in_slot(refdata: &RefData, item: &Item) -> u16 {
    u16::try_from(refdata.max_stack(item.ref_id)).unwrap_or(u16::MAX)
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
            let part = items[from].split(target, amount);
            items.push(part);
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
