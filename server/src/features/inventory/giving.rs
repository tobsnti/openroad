//! What a character gets into its bag, such as the reward of a quest.

use packets::agent::inventory::InventoryOperationResult;

use super::moving::add;
use super::operation::{answer, NO_ROOM};
use crate::held::held_item;
use crate::store::{Item, BAG_START};
use crate::world::{SessionId, World};

/// The item log's number for an item that the server gives [F OpenVSRO, e404152d5].
pub(crate) const GIVEN: u8 = 40;

/// `found` goes into the bag of the character `uid`, onto a stack there if it can
/// ([`add`]), and into the item log under the number `operation`. Returns it as it
/// lies there now.
pub(crate) fn stow(
    world: &mut World,
    uid: u32,
    mut found: Item,
    operation: u8,
) -> Result<Item, u16> {
    world.number(&mut found);
    let most = world.refdata().max_stack(found.ref_id);
    let player = world.player_mut(uid).expect("who gets an item is a player");
    let slots = BAG_START..player.character.inventory_size;
    let held = add(&mut player.character.bag, slots, most, found)?;
    world.log_item(operation, (uid, None), &mut found);
    world.items_changed(uid, found.ref_id, found.count.into());
    Ok(held)
}

/// The character `uid` gets `count` pieces of the item `ref_id`, which one slot
/// holds. They go into the first free slot of its bag, never onto a stack there
/// [F OpenVSRO, e404152d5]; without a free one it gets nothing.
pub(crate) fn give(world: &mut World, uid: u32, ref_id: u32, count: u16) -> Result<(), u16> {
    let player = world.player(uid).ok_or(NO_ROOM)?;
    let session = player.session;
    let slot = player.character.free_slots().next().ok_or(NO_ROOM)?;
    let mut item = Item::new(slot, ref_id, count);
    world.log_item(GIVEN, (uid, None), &mut item);
    let player = world.player_mut(uid).expect("found above");
    player.character.bag.push(item);
    world.items_changed(uid, ref_id, count.into());
    tell_given(world, session, &item);
    Ok(())
}

/// The client is told that the server gave its character `item`, as it lies in the bag
/// now.
pub(crate) fn tell_given(world: &mut World, session: SessionId, item: &Item) {
    let record = held_item(item, world);
    let items = world.refdata().items();
    let told = record.and_then(|item| InventoryOperationResult::given(&item, items));
    let told = told.expect("every item of the itemdata has a record");
    world.send(session, answer(Ok(told)));
}
