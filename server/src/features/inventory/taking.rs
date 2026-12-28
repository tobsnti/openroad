//! What a character gives out of its bag for something, such as the potions that take skill
//! levels back.

use packets::agent::inventory::{InventoryItemUpdate, InventoryOperationResult};
use packets::Packet;

use super::operation::answer;
use crate::store::Item;
use crate::world::{SessionId, World};

/// The item log's number for an item that the server takes [F OpenVSRO, e404152d5].
pub(crate) const TAKEN: u8 = 41;

/// How many pieces of the item `ref_id` are in the `bag`.
pub(crate) fn held(bag: &[Item], ref_id: u32) -> u32 {
    let its = bag.iter().filter(|item| item.ref_id == ref_id);
    its.map(|item| u32::from(item.count)).sum()
}

/// Takes `count` pieces of the item `ref_id` out of the bag of the character `uid`, which has as
/// many ([`held`]), from the lowest slot on. What is left of each stack it takes of, for
/// [`tell_left`].
pub(crate) fn take(world: &mut World, uid: u32, ref_id: u32, count: u32) -> Vec<Item> {
    let player = world.player_mut(uid).expect("whose bag it is");
    let bag = &mut player.character.bag;
    let mut stacks: Vec<_> = bag
        .iter_mut()
        .filter(|item| item.ref_id == ref_id)
        .collect();
    stacks.sort_unstable_by_key(|item| item.slot);
    let (mut due, mut taken, mut left) = (count, Vec::new(), Vec::new());
    for stack in stacks {
        let part = stack.count.min(u16::try_from(due).unwrap_or(u16::MAX));
        if part == 0 {
            break;
        }
        due -= u32::from(part);
        taken.push(Item {
            count: part,
            ..*stack
        });
        stack.count -= part;
        left.push(*stack);
    }
    bag.retain(|item| item.count > 0);
    for mut item in taken {
        world.log_item(TAKEN, (uid, None), &mut item);
        world.items_changed(uid, ref_id, -i32::from(item.count));
    }
    left
}

/// The client is told what is `left` of a stack: its new count, or that its slot is empty now,
/// and by its `reason` why.
pub(crate) fn tell_left(world: &mut World, session: SessionId, left: &Item, reason: u8) {
    let Item { slot, count, .. } = *left;
    let told = if count > 0 {
        Packet::InventoryItemUpdate(InventoryItemUpdate {
            slot,
            mask: InventoryItemUpdate::QUANTITY,
            quantity: Some(count),
            ..InventoryItemUpdate::default()
        })
    } else {
        answer(Ok(InventoryOperationResult::Removed { slot, kind: reason }))
    };
    world.send(session, told);
}
