//! A growth pet gets hungry while it is out: it takes 8 h 20 min from full to nothing, and
//! then it dies. With less than 30 % it is weak. Food fills it, and so does a new level
//! [F OpenVSRO, e404152d5].

use packets::agent::pet::{CosKind, PetUpdatePayload, COS_HGP_FULL, PET_UPDATE_HUNGRY};

use super::own;
use super::pets::{keep, tell, updated};
use crate::companion::Companion;
use crate::refdata::MonsterRef;
use crate::registrar::Registrar;
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.timer(Stage::Timers, step);
    r.item_on((3, 3, 1, 9), may_feed, feed);
}

/// With less than this it is weak.
pub(super) const WEAK: u16 = COS_HGP_FULL / 10 * 3;

/// The values `data` of a growth pet as it is with `hgp`: a weak one hits, dodges and
/// withstands half as well.
pub(super) fn fit(data: MonsterRef, hgp: u16) -> MonsterRef {
    if hgp >= WEAK {
        return data;
    }
    MonsterRef {
        hit: data.hit / 2.0,
        parry: data.parry / 2.0,
        defense: data.defense / 2.0,
        mag_defense: data.mag_defense / 2.0,
        ..data
    }
}

/// Every 3 s a growth pet loses 1 of its 10,000. Its owner is told when it falls below a
/// tenth of them.
fn step(world: &mut World) {
    const EVERY: u64 = 3 * STEPS_PER_SECOND;
    const TENTH: u16 = COS_HGP_FULL / 10;
    if !fires(world.steps(), EVERY) {
        return;
    }
    let is_hungry = |pet: &Companion| pet.kind == CosKind::GrowthPet && pet.hp > 0;
    let hungry = world.companions().filter(|(_, pet)| is_hungry(pet));
    for uid in hungry.map(|(uid, _)| uid).collect::<Vec<_>>() {
        let pet = world.companion_mut(uid).expect("just listed");
        pet.hgp = pet.hgp.saturating_sub(1);
        let left = pet.hgp;
        if left == 0 {
            (pet.hp, pet.hurt_by) = (0, 0);
        } else if left % TENTH == TENTH - 1 {
            set(world, uid, left);
        }
    }
}

/// The growth pet `uid` has `hgp` now, and its owner knows it (0x30C9).
fn set(world: &mut World, uid: u32, hgp: u16) {
    let ref_id = world.companion(uid).expect("it is out").ref_id;
    let (_, data) = world.refdata().companion(ref_id).expect("it came up");
    let pet = world.companion_mut(uid).expect("just seen");
    (pet.hgp, pet.data) = (hgp, fit(data, hgp));
    let owner = pet.owner;
    keep(world, uid);
    let hungry = PetUpdatePayload::Hunger { hgp };
    tell(world, owner, updated(uid, PET_UPDATE_HUNGRY, hungry));
}

// Why a pet does not eat (0xB04C) [F OpenVSRO, e404152d5].
const NOT_THIS_PET: u16 = 3;
const IS_FULL: u16 = 0x18B3;

/// Whether the character `uid` can feed the COS `target`.
fn may_feed(world: &World, uid: u32, _: u32, target: u32) -> Result<(), u16> {
    const FULL_ENOUGH: u16 = COS_HGP_FULL / 100 * 99;
    let pet = own(world, uid, target).filter(|pet| pet.kind == CosKind::GrowthPet);
    match pet.ok_or(NOT_THIS_PET)?.hgp {
        FULL_ENOUGH.. => Err(IS_FULL),
        _ => Ok(()),
    }
}

/// The food `ref_id` has in `Param1` how many percent it fills.
fn feed(world: &mut World, _: u32, ref_id: u32, target: u32) {
    let percent = world.refdata().item(ref_id).and_then(|row| row.param(1));
    let percent = percent.map_or(0, |percent| percent.clamp(0, 100) as u16);
    let had = world.companion(target).expect("it was asked for").hgp;
    let fills = percent * (COS_HGP_FULL / 100);
    set(world, target, COS_HGP_FULL.min(had + fills));
}
