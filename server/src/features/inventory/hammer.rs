//! The repair hammer: used from the bag (0x704C), it makes whole again what its
//! user wears and carries, broken or not, and asks no gold for it
//! [F OpenVSRO, e404152d5].

use crate::durability::{repairable, set_wear};
use crate::registrar::Registrar;
use crate::store::Item;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.item_use((3, 3, 13, 7), may_use, used);
}

/// Nothing is worn down that can be repaired [F OpenVSRO, e404152d5].
const NOTHING_TO_REPAIR: u16 = 0x1888;

fn may_use(world: &World, uid: u32, _: u32) -> Result<(), u16> {
    if worn_down(world, uid).is_empty() {
        return Err(NOTHING_TO_REPAIR);
    }
    Ok(())
}

fn used(world: &mut World, uid: u32, _: u32) {
    for slot in worn_down(world, uid) {
        set_wear(world, uid, slot, 0);
    }
}

/// The slots of what `uid` has that is worn down and can be repaired.
fn worn_down(world: &World, uid: u32) -> Vec<u8> {
    let c = &world.player(uid).expect("a user is a player").character;
    let refdata = world.refdata();
    let to_repair = |item: &&Item| item.wear > 0 && repairable(item, refdata).is_some();
    let items = c.equipment.iter().chain(&c.bag).filter(to_repair);
    items.map(|item| item.slot).collect()
}
