//! What an item does for a COS: a potion gives a growth pet or a horse HP back, a pill
//! takes its states off it, and grass of life wakes a dead pet, which its own item can call
//! again then. All of this is the original's [F OpenVSRO, e404152d5].

use packets::agent::pet::CosKind;
use sro_textdata::itemdata::Waiting;

use super::hunger::WEAK;
use super::pets::{stored_mut, tell_state, Pets};
use super::rent::{in_bag, summoner};
use super::{beside, first_of};
use crate::features::combat::api as combat;
use crate::registrar::Registrar;
use crate::waits;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.item_on((3, 3, 1, 4), may_heal, heal);
    r.item_on((3, 3, 1, 6), may_wake, wake);
    r.item_on((3, 3, 2, 7), may_cure, cure);
}

/// The potions for a COS.
const POTION: Waiting = Waiting::Kind((3, 3, 1, 4));

// Why an item does nothing for a COS (0xB04C).
const GIVES_NO_HP: u16 = 2;
const NOT_THIS_PET: u16 = 3;
const NOT_ITS_OWN: u16 = 0x1871;
const NOT_IN_BAG: u16 = 0x1806;

/// Whether the character `uid` can give the COS `target` the potion `ref_id` now.
fn may_heal(world: &World, uid: u32, ref_id: u32, target: u32) -> Result<(), u16> {
    waits::may_use(world, uid, POTION)?;
    let on_foot = beside(world, uid, target);
    let ridden = world.mount(uid).is_some_and(|mount| mount.uid == target);
    first_of([
        (combat::potion_hp(world, uid, ref_id) == 0, GIVES_NO_HP),
        (on_foot.is_none() && !ridden, NOT_ITS_OWN),
        (
            on_foot.is_some_and(|cos| cos.kind == CosKind::GrabPet),
            NOT_THIS_PET,
        ),
    ])
}

/// The potion `ref_id` works at once, and as well as it would on the owner `uid`, who can give
/// the next after 1.1 s.
fn heal(world: &mut World, uid: u32, ref_id: u32, target: u32) {
    waits::begin(world, uid, POTION, 1_100);
    let healed = combat::potion_hp(world, uid, ref_id);
    if let Some(pet) = world.companion_mut(target) {
        pet.hp = pet.data.max_hp.min(pet.hp + healed);
    } else {
        let mount = world.mount(uid).expect("it was asked for");
        let row = world.refdata().mount(mount.ref_id);
        let max = row.expect("a mount has its row").max_hp;
        world.mount_mut(uid).expect("just seen").hp = max.min(mount.hp + healed);
    }
    combat::tell_hp(world, target, combat::SOURCE_POTION);
}

/// Whether the character `uid` can give the COS `target` a pill. It need not wait for the
/// next.
fn may_cure(world: &World, uid: u32, _: u32, target: u32) -> Result<(), u16> {
    let on_foot = beside(world, uid, target).is_some_and(|cos| cos.kind != CosKind::GrabPet);
    let ridden = world.mount(uid).is_some_and(|mount| mount.uid == target);
    first_of([(!on_foot && !ridden, NOT_THIS_PET)])
}

fn cure(world: &mut World, _: u32, ref_id: u32, target: u32) {
    combat::cure(world, target, ref_id);
}

/// Whether the item in `slot` of the character `uid` has called a pet that is dead now.
fn may_wake(world: &World, uid: u32, _: u32, slot: u32) -> Result<(), u16> {
    let pet = summoner(world, uid, slot);
    let pet = pet.and_then(|item| world.state::<Pets>().0.get(item.serial));
    first_of([
        (!in_bag(world, uid, slot), NOT_IN_BAG),
        (pet.is_none_or(|pet| pet.hp > 0), NOT_THIS_PET),
    ])
}

/// The pet of the item in `slot` has all its HP again, is no longer weak from hunger, and
/// is called as before.
fn wake(world: &mut World, uid: u32, _: u32, slot: u32) {
    let item = summoner(world, uid, slot).expect("it was asked for");
    let pet = stored_mut(world, item.serial).ref_id;
    let (_, data) = world.refdata().companion(pet).expect("it was called");
    let pet = stored_mut(world, item.serial);
    pet.hp = data.max_hp;
    pet.hgp = pet.hgp.max(WEAK);
    let state = pet.state();
    tell_state(world, uid, item.slot, state);
}
