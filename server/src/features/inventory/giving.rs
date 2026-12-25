//! Items that the server gives, such as the reward of a quest.

use packets::agent::inventory::InventoryOperationResult;

use super::operation::{answer, NO_ROOM};
use crate::held::held_item;
use crate::store::Item;
use crate::world::World;

/// The item log's number for an item that the server gives [F OpenVSRO, e404152d5].
const GIVEN: u8 = 40;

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
    let refdata = world.refdata();
    let record = held_item(&item, refdata);
    let told = record.and_then(|item| InventoryOperationResult::given(&item, refdata.items()));
    let told = told.expect("every item of the itemdata has a record");
    world.send(session, answer(Ok(told)));
    Ok(())
}
