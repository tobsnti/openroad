//! The item of the mall that gives a storage more slots (TypeIDs 3/3/13/17).
//!
//! There is one for the bag, too. It is always refused: the original lets a bag grow to
//! 99 slots, and here every character has 109 from the start [F OpenVSRO, e404152d5].

use packets::agent::inventory::{InventoryCapacityUpdate, CAPACITY_BAG_STORAGE};
use packets::Packet;

use crate::persist::Kept;
use crate::registrar::Registrar;
use crate::store::STORAGE_SIZE;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_storage_room.sql")];
    r.persist::<Room>("storage_room", steps);
    r.item_use((3, 3, 13, 17), may_add, add);
}

/// How many slots a storage grows to [F OpenVSRO, e404152d5].
const MOST: u8 = 210;

const NOT_THIS: u16 = 3;
/// It can't grow any more (`UIIT_STT_STORAGE_EXPANSION_USE_ERORR`).
const NO_MORE: u16 = 0x18FE;

/// How many slots the storages have more than at first, by the numbers of their accounts.
pub(super) struct Room(pub Kept<Added>);

#[derive(Clone)]
pub(super) struct Added(pub u8);

/// How many slots the storage of the character `uid` has.
pub(super) fn slots(world: &World, uid: u32) -> u8 {
    let account = world.jid(uid);
    let added = account.and_then(|account| world.state::<Room>().0.get(account));
    STORAGE_SIZE + added.map_or(0, |added| added.0)
}

/// How many slots the storage has once the item is used. Its Param1 is how many it adds, and
/// its Param2 to what: 0 is the bag, 1 the storage [V PK2].
fn slots_with(world: &World, uid: u32, ref_id: u32) -> Result<u8, u16> {
    let row = world.refdata().item(ref_id);
    match row.and_then(|row| Some((row.param(1)?, row.param(2)?))) {
        Some((added, 1)) => {
            let added = u8::try_from(added).map_err(|_| NO_MORE)?;
            let slots = slots(world, uid).checked_add(added);
            slots.filter(|slots| *slots <= MOST).ok_or(NO_MORE)
        }
        Some((_, 0)) => Err(NO_MORE),
        _ => Err(NOT_THIS),
    }
}

fn may_add(world: &World, uid: u32, ref_id: u32) -> Result<(), u16> {
    slots_with(world, uid, ref_id).map(drop)
}

fn add(world: &mut World, uid: u32, ref_id: u32) {
    let slots = slots_with(world, uid, ref_id);
    let (Ok(slots), Some(account)) = (slots, world.jid(uid)) else {
        return;
    };
    let added = Added(slots - STORAGE_SIZE);
    world.state_mut::<Room>().0.insert(account, added);
    if let Some(session) = world.session_of(uid) {
        let grown = InventoryCapacityUpdate {
            bag: CAPACITY_BAG_STORAGE,
            new_capacity: slots,
        };
        world.send(session, Packet::InventoryCapacityUpdate(grown));
    }
}
