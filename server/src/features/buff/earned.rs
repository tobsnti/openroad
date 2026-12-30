//! The buffs that characters have as long as they earn them. Which they are and who earns
//! them, other modules say ([`Registrar::earned_buffs`]).

use super::cast::{announce, end, finish, on};
use crate::registrar::Registrar;
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.timer(Stage::Timers, step);
}

/// Once a second, each character alive in the game gets the buffs that it earns, and loses
/// those that it does not earn any more.
fn step(world: &mut World) {
    if !fires(world.steps(), STEPS_PER_SECOND) {
        return;
    }
    let alive = world.players().filter(|(_, player)| !player.dead);
    let alive: Vec<u32> = alive.map(|(uid, _)| uid).collect();
    for (skills, earned) in world.earned_buffs() {
        for uid in &alive {
            let earned = earned(world, *uid);
            for skill in skills {
                match (earned.contains(skill), has(world, *uid, *skill)) {
                    (true, false) => cast(world, *uid, *skill),
                    (false, true) => end(world, *uid, |b| b.buff.cast.skill == *skill),
                    _ => {}
                }
            }
        }
    }
}

fn has(world: &World, uid: u32, skill: u32) -> bool {
    on(world, uid).any(|b| b.buff.cast.skill == skill)
}

fn cast(world: &mut World, uid: u32, skill: u32) {
    if let Some(buff) = world.refdata().buff(skill) {
        let cast = announce(world, uid, &buff, None);
        finish(world, uid, &buff, cast, Some(uid));
    }
}
