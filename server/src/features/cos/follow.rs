//! A pet runs after its owner, on its own or because that one calls it back (0x70C5).
//!
//! Idea: nothing is kept of the way after an owner. Ten times a second a pet that is not
//! about something else is looked at anew, and if it is too far away it sets out for its
//! owner, unless the way it is on leads there already. So it follows around corners, and
//! clients are told of a way only when it is a new one.

use std::mem;

use super::beside;
use super::fetch::BUSY;
use crate::companion::{Companion, Task};
use crate::features::combat::api as combat;
use crate::features::movement::api::{gait, in_reach, Motion};
use crate::registrar::Registrar;
use crate::tick::{fires, Stage};
use crate::walk::{distance, heading, in_world, short_of, span, Point};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.timer(Stage::Ai, look);
}

// The numbers are the original's [F OpenVSRO, e404152d5].

/// How many steps there are between two looks: 100 ms.
pub(super) const LOOK_STEPS: u64 = 3;
/// A pet sets out for an owner that is further away than this.
pub(super) const TOO_FAR: f32 = 66.0;
/// One that is called comes from beyond this.
const AT_ITS_SIDE: f32 = 60.0;
/// One that is this far behind makes haste.
const LEFT_BEHIND: f32 = 80.0;

/// The pets that are too far from their owners set out for them.
fn look(world: &mut World) {
    let now = world.steps();
    if !fires(now, LOOK_STEPS) {
        return;
    }
    let all = world.companions();
    let idle = all.filter(|(_, pet)| pet.task == Task::Follows && pet.rests_until <= now);
    let able = idle.filter(|(uid, _)| !combat::held(world, *uid));
    let far = able.filter(|(_, pet)| away(world, pet) > TOO_FAR);
    for pet in far.map(|(pet, _)| pet).collect::<Vec<_>>() {
        come(world, pet);
    }
}

/// The character `uid` calls its pet `pet` back from where it sent it, or from its
/// fight.
pub(super) fn call_back(world: &mut World, uid: u32, pet: u32) {
    let Some(companion) = beside(world, uid, pet) else {
        return;
    };
    let goes = away(world, companion) > AT_ITS_SIDE && !combat::held(world, pet);
    let companion = world.companion_mut(pet).expect("just seen");
    if let Task::Fetches(item) = mem::take(&mut companion.task) {
        world.tell_fetched(pet, item, Err(BUSY));
    }
    if goes {
        come(world, pet);
    }
}

/// How far `pet` is from its owner.
pub(super) fn away(world: &World, pet: &Companion) -> f32 {
    let owner = world.player(pet.owner).expect("a pet has an owner");
    distance(pet.position, owner.character.position)
}

/// The pet `uid` runs to the side of its owner, and as far beyond as that one still
/// goes, if this is the shorter way. It is as fast as its owner, and faster if it was
/// left behind. One that is two regions off, or not in the same dungeon, is with it at
/// once.
fn come(world: &mut World, uid: u32) {
    /// How many radii of its body it stays off its owner.
    const SIDE: f32 = 2.4;
    /// How much faster it runs that was left behind.
    const HASTE: f32 = 1.25;

    let pet = world.companion_mut(uid).expect("it was just looked at");
    pet.task = Task::Follows;
    let pet = world.companion(uid).expect("just seen");
    let owner = world.player(pet.owner).expect("a pet has an owner");
    let at = owner.character.position;
    if !in_reach(pet.position.region, at.region) {
        return world.bring_companion(uid, at);
    }
    let left_behind = away(world, pet) >= LEFT_BEHIND;
    let runs = gait(world, pet.owner) == Motion::Runs;
    let speed = match (left_behind, runs) {
        // Its owner has to wait for a captive [F OpenVSRO, e404152d5: CTactics, action 10].
        _ if pet.kind.is_of_a_quest() => pet.data.run_speed,
        (true, true) => owner.run_speed * HASTE,
        (false, false) => owner.walk_speed,
        _ => owner.run_speed,
    };
    let (here, there) = (in_world(pet.position), in_world(at));
    let side = SIDE * pet.data.radius;
    let owners_way = owner.walk.map_or(0.0, |walk| span(there, walk.to));
    let beyond = match span(here, there) - side > owners_way {
        true => owners_way,
        false => 0.0,
    };
    run(world, uid, short_of(here, there, side - beyond), speed);
}

/// The pet `uid` runs to `goal` at `speed`, unless the way it is on leads there already.
pub(super) fn run(world: &mut World, uid: u32, goal: Point, speed: f32) {
    /// How much of a way is left when the pet takes a new one, and by how much of a
    /// full circle ([`heading`]) one may be wrong: 5 degrees.
    const LEFT: f32 = 30.0;
    const STRAIGHT: u16 = 910;

    let pet = world.companion(uid).expect("whoever has one run has it");
    let here = in_world(pet.position);
    let off = heading(here, goal).wrapping_sub(pet.position.heading) as i16;
    let leads_there = off.unsigned_abs() < STRAIGHT;
    let is_on_it = |to| span(to, goal) < 1.0 || leads_there && span(here, to) > LEFT;
    if pet.speed != speed || !pet.walk.is_some_and(|walk| is_on_it(walk.goal)) {
        world.send_companion(uid, goal, speed);
    }
}
