//! How much of an item is worn down, and what that changes: a worn item that is
//! broken stays in its slot and counts for nothing [F OpenVSRO, e404152d5].
//!
//! Idea: an item keeps what is gone of its durability ([`Item::wear`]) and not
//! what is left, so a new item needs no itemdata. Only [`set_wear`] changes it,
//! as the values of the character who wears the item hang on it.

use packets::agent::inventory::InventoryItemDurabilityUpdate;
use packets::Packet;

use crate::refdata::RefData;
use crate::store::{Item, BAG_START};
use crate::values;
use crate::world::World;

/// What is left of the durability of `item`.
pub(crate) fn left(item: &Item, refdata: &RefData) -> u32 {
    let most = refdata.max_durability(item.ref_id);
    most.saturating_sub(item.wear)
}

/// Whether nothing is left. An item that never had a durability is not broken.
pub(crate) fn is_broken(item: &Item, refdata: &RefData) -> bool {
    item.wear > 0 && left(item, refdata) == 0
}

/// `wear` is gone of the item in `slot` of the character `uid`. Its client alone
/// is told what is left (0x3052), after the character's values (0x303D) if it
/// wears the item and that broke or is whole again [V capture, peer vSRO].
pub(crate) fn set_wear(world: &mut World, uid: u32, slot: u8, wear: u32) {
    let player = world.player_mut(uid).expect("whose item it is");
    let (session, c) = (player.session, &mut player.character);
    let mut items = c.equipment.iter_mut().chain(&mut c.bag);
    let item = items.find(|item| item.slot == slot).expect("it is there");
    let before = *item;
    item.wear = wear;
    let after = *item;
    let refdata = world.refdata();
    let told = InventoryItemDurabilityUpdate {
        slot,
        durability: left(&after, refdata),
    };
    if slot < BAG_START && is_broken(&before, refdata) != is_broken(&after, refdata) {
        values::tell(world, uid);
    }
    world.send(session, Packet::InventoryItemDurabilityUpdate(told));
}
