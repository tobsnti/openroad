//! A growth pet gains EXP by what its owner kills. With a new level it is another model:
//! characterdata has a row for each level of each pet [F OpenVSRO, e404152d5].

use packets::agent::ingame::{CharacterDied, EntityLevelUp};
use packets::agent::pet::{
    CosKind, PetUpdatePayload, COS_HGP_FULL, PET_UPDATE_EXP, PET_UPDATE_MODEL_CHANGED,
};
use packets::Packet;

use super::pets::{keep, stored, stored_mut, tell, updated};
use super::potion;
use crate::boosts::Value;
use crate::features::progress::api as progress;
use crate::outfit::rivals;
use crate::registrar::{Death, Registrar};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.on_kill(|world, _, monster| learn(world, monster));
    r.on_death(robbed);
}

/// The monster `uid` died: the pet of each who has a share in it gains by it as well. The
/// percents that items add to the EXP of its owner count for it too, and those of its own
/// potion ([`potion`]) beside them [F OpenVSRO, e404152d5:
/// CGObjPC_COSManager::ShareExpWithGoldPet].
fn learn(world: &mut World, uid: u32) {
    let Some(monster) = world.monster(uid).map(|monster| monster.data) else {
        return;
    };
    for share in progress::shares(world, uid) {
        if let Some((pet, level)) = growing(world, share.uid) {
            let exp = progress::exp_of_pet(&monster, &share, level);
            let boosted = world.boosts(share.uid).on(Value::Exp, exp as f32) as u64;
            let more = u64::from(exp) * potion::percent(world, pet) / 100;
            gain(world, pet, uid, boosted + more);
        }
    }
}

/// The pet of who killed a foe of its job gains the EXP of a monster of the lower level of
/// the pet and the dead [F OpenVSRO, e404152d5].
fn robbed(world: &mut World, death: Death) {
    let Some((pet, level)) = growing(world, death.by) else {
        return;
    };
    if death.cause == CharacterDied::JOB {
        let exp = world.refdata().levels().mob_exp(level.min(death.level));
        gain(world, pet, death.uid, exp.unwrap_or(0).into());
    }
}

/// The growth pet that is with the character `uid` and lives, and its level.
fn growing(world: &World, uid: u32) -> Option<(u32, u8)> {
    let mut pets = world.companions_of(uid);
    let pet = pets.find(|(_, pet)| pet.kind == CosKind::GrowthPet && pet.hp > 0);
    pet.map(|(uid, pet)| (uid, pet.data.level))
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

/// The pet `uid` was struck dead and loses EXP, but never its level: to a monster that of
/// 100 monsters of its level and at most 1 % of what the level takes, to a foe of its
/// owner's job that of 20 and at most 0.2 %, and to one of free battle none
/// [F OpenVSRO, e404152d5].
pub(super) fn lose(world: &mut World, uid: u32) {
    let pet = world.companion(uid).expect("just seen");
    let (summoner, level) = (pet.summoner, pet.data.level);
    let (owner, by) = (pet.owner, world.master(pet.hurt_by));
    let character = |uid| world.player(uid).map(|player| &player.character);
    let is_robbed = |(a, b)| rivals(world.refdata(), a, b);
    let (part, monsters) = if world.monster(by).is_some() {
        (0.02_f32, 100)
    } else if character(owner).zip(character(by)).is_some_and(is_robbed) {
        (0.004_f32, 20)
    } else {
        return;
    };
    let levels = world.refdata().levels();
    let (Some(need), Some(mob_exp)) = (levels.max_exp(level), levels.mob_exp(level)) else {
        return;
    };
    let most = (need as f64 * f64::from(part)) as u64 / 2;
    let had = stored(world, summoner).exp;
    let loss = (monsters * u64::from(mob_exp)).max(1).min(most).min(had);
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
