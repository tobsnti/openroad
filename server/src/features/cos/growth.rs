//! A growth pet gains EXP by what its owner kills. With a new level it is another model:
//! characterdata has a row for each level of each pet [F OpenVSRO, e404152d5].

use packets::agent::ingame::EntityLevelUp;
use packets::agent::pet::{
    CosKind, PetUpdatePayload, COS_HGP_FULL, PET_UPDATE_EXP, PET_UPDATE_MODEL_CHANGED,
};
use packets::Packet;

use super::pets::{keep, stored, stored_mut, tell, updated};
use crate::features::progress::api as progress;
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.on_kill(|world, _, monster| learn(world, monster));
}

/// The monster `uid` died: the pet of each who has a share in it gains by it as well.
fn learn(world: &mut World, uid: u32) {
    let Some(monster) = world.monster(uid).map(|monster| monster.data) else {
        return;
    };
    for share in progress::shares(world, uid) {
        let grows = world
            .companions_of(share.uid)
            .find(|(_, pet)| pet.kind == CosKind::GrowthPet && pet.hp > 0)
            .map(|(uid, pet)| (uid, pet.data.level));
        if let Some((pet, level)) = grows {
            let exp = progress::exp_of_pet(&monster, &share, level);
            gain(world, pet, uid, exp.into());
        }
    }
}

/// The pet `uid` gains `exp` by `origin`. It does not get past the level of its owner,
/// who could not call it then: it stops 1 EXP before.
fn gain(world: &mut World, uid: u32, origin: u32, exp: u64) {
    let pet = world.companion(uid).expect("just seen");
    let (summoner, was) = (pet.summoner, pet.ref_id);
    let (mut level, mut model) = (pet.data.level, was);
    let owner = world.player(pet.owner).expect("a pet has an owner");
    let highest = owner.character.level;
    let (mut now, mut gained) = (stored(world, summoner).exp + exp, exp);
    let refdata = world.refdata();
    while let Some(need) = refdata.levels().max_exp(level) {
        if !(1..=now).contains(&need) {
            break;
        }
        let next = refdata.next_level(model).filter(|_| level < highest);
        let Some(next) = next else {
            gained = gained.saturating_sub(now + 1 - need);
            now = need - 1;
            break;
        };
        (level, model, now) = (level + 1, next, now - need);
    }
    stored_mut(world, summoner).exp = now;
    if model != was {
        grow(world, uid, model);
    }
    tell_change(world, uid, gained as i64, origin);
}

/// The pet `uid` is the model `ref_id` now, unhurt and full. Whoever sees it is told so
/// (0x30C9), and shown that it rose (0x3054). Its next way tells a new speed.
fn grow(world: &mut World, uid: u32, ref_id: u32) {
    let (_, data) = world.refdata().companion(ref_id).expect("it is a level");
    let pet = world.companion_mut(uid).expect("just seen");
    (pet.ref_id, pet.data) = (ref_id, data);
    (pet.hp, pet.hgp) = (data.max_hp, COS_HGP_FULL);
    let summoner = pet.summoner;
    stored_mut(world, summoner).ref_id = ref_id;
    keep(world, uid);
    let model = PetUpdatePayload::ModelChanged {
        new_ref_obj_id: ref_id,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, updated(uid, PET_UPDATE_MODEL_CHANGED, model));
    let rose = EntityLevelUp { unique_id: uid };
    world.broadcast(&observers, Packet::EntityLevelUp(rose));
}

/// The pet `uid` was struck dead and loses EXP: 100 times that of a monster of its level,
/// at most 1 % of what the level takes, and never the level. Nobody struck one that
/// starved.
pub(super) fn lose(world: &mut World, uid: u32) {
    let pet = world.companion(uid).expect("just seen");
    let (summoner, level) = (pet.summoner, pet.data.level);
    let levels = world.refdata().levels();
    let (Some(need), Some(mob_exp)) = (levels.max_exp(level), levels.mob_exp(level)) else {
        return;
    };
    if pet.hgp == 0 {
        return;
    }
    let most = (need as f64 * f64::from(0.02_f32)) as u64 / 2;
    let had = stored(world, summoner).exp;
    let loss = (100 * u64::from(mob_exp)).max(1).min(most).min(had);
    stored_mut(world, summoner).exp = had - loss;
    tell_change(world, uid, -(loss as i64), uid);
}

/// The owner of the pet `uid` is told what `source` did to its EXP (0x30C9).
fn tell_change(world: &mut World, uid: u32, delta: i64, source: u32) {
    if delta == 0 {
        return;
    }
    let change = PetUpdatePayload::Exp {
        delta,
        source_unique_id: source,
    };
    let owner = world.master(uid);
    tell(world, owner, updated(uid, PET_UPDATE_EXP, change));
}
