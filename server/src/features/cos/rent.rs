//! The rent of a pet. It runs from the first time its item calls it, whether the pet is
//! out or not. When it is over the pet goes, and keeps what it carries. An item in the
//! bag makes it longer.

use packets::agent::inventory::InventoryItemUpdate;
use packets::agent::pet::CosKind;
use packets::Packet;

use super::pets::{go_back, stored_mut, tell, Pet, Pets};
use crate::clock::unix_now;
use crate::registrar::Registrar;
use crate::store::{Item, BAG_START};
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.item_on((3, 3, 13, 12), may_extend, extend);
    r.timer(Stage::Timers, tend);
}

/// How often it is looked whose rent is over [F OpenVSRO, e404152d5].
const LOOKS: u64 = 30 * STEPS_PER_SECOND;

impl Pet {
    /// How many seconds it is rented for yet.
    pub(super) fn rent_left(&self) -> Option<u32> {
        let left = self.ends?.saturating_sub(unix_now());
        Some(u32::try_from(left).unwrap_or(u32::MAX))
    }

    pub(super) fn rent_is_over(&self) -> bool {
        self.rent_left() == Some(0)
    }
}

/// For how many seconds the item `ref_id` rents a pet: it has the minutes in `Param1`.
pub(super) fn seconds(world: &World, ref_id: u32) -> Option<u64> {
    let minutes = world.refdata().item(ref_id)?.param(1)?;
    Some(u64::try_from(minutes).unwrap_or(0) * 60)
}

fn tend(world: &mut World) {
    if !fires(world.steps(), LOOKS) {
        return;
    }
    let pets = &world.state::<Pets>().0;
    let is_over = |summoner| pets.get(summoner).is_some_and(Pet::rent_is_over);
    let over: Vec<(u32, u32)> = world
        .companions()
        .filter(|(_, companion)| is_over(companion.summoner))
        .map(|(pet, companion)| (companion.owner, pet))
        .collect();
    for (owner, pet) in over {
        go_back(world, owner, pet);
    }
}

// Why the rent does not get longer (0xB04C) [F OpenVSRO, e404152d5].
const NOT_IN_BAG: u16 = 3;
const NO_GRAB_PET: u16 = 0x18B8;

/// Whether the item in `slot` has called a grab pet that is rented.
fn may_extend(world: &World, uid: u32, _: u32, slot: u32) -> Result<(), u16> {
    if !in_bag(world, uid, slot) {
        return Err(NOT_IN_BAG);
    }
    let pet = summoner(world, uid, slot);
    let pet = pet.and_then(|item| world.state::<Pets>().0.get(item.serial));
    let pet = pet.filter(|pet| pet.ends.is_some()).ok_or(NO_GRAB_PET)?;
    match world.refdata().companion(pet.ref_id) {
        Some((CosKind::GrabPet, _)) => Ok(()),
        _ => Err(NO_GRAB_PET),
    }
}

/// The item `ref_id` makes the rent of the pet of the item in `slot` longer. One that is
/// over runs from now on.
fn extend(world: &mut World, uid: u32, ref_id: u32, slot: u32) {
    let more = seconds(world, ref_id).unwrap_or(0);
    let summoner = summoner(world, uid, slot).expect("it was asked for");
    let pet = stored_mut(world, summoner.serial);
    pet.ends = pet.ends.map(|ends| ends.max(unix_now()) + more);
    let update = InventoryItemUpdate {
        slot: summoner.slot,
        mask: InventoryItemUpdate::COS_STATE | InventoryItemUpdate::DURATION,
        cos_state: Some(pet.state()),
        duration_seconds: pet.rent_left(),
        ..Default::default()
    };
    tell(world, uid, Packet::InventoryItemUpdate(update));
}

/// Whether the bag of the character `uid` has a slot `slot`.
pub(super) fn in_bag(world: &World, uid: u32, slot: u32) -> bool {
    let player = world.player(uid).expect("who uses an item is a player");
    (BAG_START.into()..player.character.inventory_size.into()).contains(&slot)
}

/// What lies in `slot` of the bag of the character `uid`.
pub(super) fn summoner(world: &World, uid: u32, slot: u32) -> Option<Item> {
    let mut bag = world.player(uid)?.character.bag.iter();
    bag.find(|item| u32::from(item.slot) == slot).copied()
}
