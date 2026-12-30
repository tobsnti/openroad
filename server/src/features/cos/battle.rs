//! A growth pet fights whom its owner sends it at (0x70C5), a monster or a foe, or who
//! struck it (`features/combat/blow.rs`), until that is dead. Only then it follows its owner
//! again, however far that one is by then [F OpenVSRO, e404152d5]. A transport that has an
//! attack fights who struck it too, but only at its owner's side.
//!
//! It does so as a monster does, but it fights for its owner: what it deals counts for
//! that one, and so does the kill. The monster turns on the pet itself.

use packets::agent::ingame::BARS_SOURCE_REGEN;
use packets::agent::pet::{CosKind, PetActionResponse, PET_ACTION_ATTACK};
use packets::Packet;

use super::follow::{away, run, LOOK_STEPS, TOO_FAR};
use super::{captive, growth, mercenary, own, pets, transport};
use crate::companion::Task;
use crate::features::buff::api as buff;
use crate::features::combat::api as combat;
use crate::registrar::Registrar;
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::walk::{in_world, on_one_floor, short_of, span};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.timer(Stage::World, fall);
    r.timer(Stage::Timers, recover);
    r.timer(Stage::Ai, step);
}

/// Why a pet does not attack (0xB0C5): it has only just come up, and nobody can strike it
/// yet either. The original's client has no words for this code [F OpenVSRO, e404152d5].
const TOO_NEW: u16 = 0x3009;

/// The character `uid` sends its pet `pet` at `target`, which it may attack itself. If it
/// may not, it is told why. The original's server sends [`TOO_NEW`] before that, which its
/// client is silent about [F OpenVSRO, e404152d5].
pub(super) fn send(world: &mut World, uid: u32, pet: u32, target: u32) {
    let fights = own(world, uid, pet).filter(|pet| pet.kind == CosKind::GrowthPet);
    let Some(companion) = fights.filter(|_| combat::stands(world, uid, target).is_some()) else {
        return;
    };
    let is_new = companion.spared_until > world.steps();
    let too_new = is_new.then_some(TOO_NEW);
    if let Some(code) = too_new.or_else(|| combat::barred(world, uid, Some(target))) {
        let refused = PetActionResponse {
            result: 2,
            action: PET_ACTION_ATTACK,
            error_code: Some(code),
            unique_id: pet,
            item_gid: None,
        };
        return pets::tell(world, uid, Packet::PetActionResponse(refused));
    }
    world.companion_mut(pet).expect("just seen").task = Task::Fights(target);
    buff::acts(world, uid);
}

/// Who lost its last HP dies, and a body that lay there long enough goes.
fn fall(world: &mut World) {
    let now = world.steps();
    let dead = world.companions().filter(|(_, pet)| pet.hp == 0);
    let dead = dead.map(|(uid, pet)| (uid, pet.task, pet.kind));
    for (uid, task, kind) in dead.collect::<Vec<_>>() {
        match task {
            Task::Lies(until) if until <= now => pets::vanish(world, uid),
            Task::Lies(_) => {}
            _ if kind == CosKind::Transport => transport::dies(world, uid),
            _ if kind == CosKind::Fellow => mercenary::dies(world, uid),
            _ if kind.is_of_a_quest() => captive::dies(world, uid),
            _ => {
                growth::lose(world, uid);
                pets::dies(world, uid);
            }
        }
    }
}

/// Every 4 s a pet that stands regains 1.6 % of its HP, as a horse does [F OpenVSRO,
/// e404152d5].
fn recover(world: &mut World) {
    const EVERY: u64 = 4 * STEPS_PER_SECOND;
    let now = world.steps();
    let hurt = world.companions().filter(|(uid, pet)| {
        let stands = pet.walk.is_none() && fires(now + u64::from(*uid), EVERY);
        stands && (1..pet.data.max_hp).contains(&pet.hp)
    });
    for uid in hurt.map(|(uid, _)| uid).collect::<Vec<_>>() {
        let pet = world.companion_mut(uid).expect("just listed");
        let max = pet.data.max_hp;
        pet.hp = max.min(pet.hp + max * 16 / 1000);
        combat::tell_hp(world, uid, BARS_SOURCE_REGEN);
    }
}

/// Ten times a second a pet that fights and is not at a blow decides what is next.
fn step(world: &mut World) {
    let now = world.steps();
    if !fires(now, LOOK_STEPS) {
        return;
    }
    let fighting = world.companions().filter_map(|(uid, pet)| match pet.task {
        Task::Fights(target) if pet.rests_until <= now => Some((uid, target)),
        _ => None,
    });
    let able = fighting.filter(|(uid, _)| !combat::held(world, *uid));
    for (uid, target) in able.collect::<Vec<_>>() {
        decide(world, uid, target);
    }
}

/// The pet `uid` strikes `target` if it is in reach, or runs there, straight. It lets go
/// of one that is dead or gone, on another floor or safe from its owner, and a transport of
/// any once its owner is too far away.
fn decide(world: &mut World, uid: u32, target: u32) {
    /// It stops at this part of its reach, as monsters do.
    const CLOSE: f32 = 0.8;

    let pet = world.companion(uid).expect("it was just looked at");
    let left = pet.kind == CosKind::Transport && away(world, pet) > TOO_FAR;
    let safe = combat::barred(world, pet.owner, Some(target)).is_some();
    let stands = combat::stands(world, uid, target).filter(|_| !left && !safe);
    let Some((there, walks)) = stands.filter(|(at, _)| on_one_floor(pet.position, *at)) else {
        world.companion_mut(uid).expect("just seen").task = Task::Follows;
        return world.halt_companion(uid);
    };
    let radii = pet.data.radius + combat::radius(world, target);
    let (here, there) = (in_world(pet.position), in_world(there));
    let (gap, speed) = (span(here, there), pet.data.run_speed);
    let moving = pet.walk.is_some();
    let Some(skill) = combat::choose(world, uid, gap - radii) else {
        return world.halt_companion(uid);
    };
    let reach = skill.reach + radii;
    // On its way it goes on up to there, unless the target walks.
    if gap.trunc() > reach || moving && !walks && gap > CLOSE * reach {
        return run(world, uid, short_of(here, there, CLOSE * reach), speed);
    }
    world.halt_companion(uid);
    combat::strike(world, uid, target, skill);
    let until = world.steps() + combat::pause(world, &skill, combat::pace(world, uid));
    world.companion_mut(uid).expect("just seen").rests_until = until;
}
