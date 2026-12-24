//! The steps of a calm monster around its place.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use packets::region::is_dungeon;

use crate::monster::rest;
use crate::registrar::Registrar;
use crate::sight;
use crate::store::Position;
use crate::tick::{fires, Stage, AI_STEPS};
use crate::walk::{in_world, Point};
use crate::world::{Phase, World};

pub(crate) fn register(r: &mut Registrar) {
    r.timer(Stage::Ai, think);
}

/// A calm monster's wander step in units, as the vSRO server moves them (1947
/// calm moves of monsters near their `npcpos.txt` row, the middle half; studio
/// note 2026-11-20-monster-wander-messung) [V capture, peer vSRO].
const STEP_LENGTH: RangeInclusive<f32> = 63.0..=111.0;

/// How far a monster strays from its row. The original keeps a nest's
/// monsters within a radius from its server data, which we do not have [U]. A
/// quarter of the captured calm moves end within 252 units of the nearest row
/// of their model (same note); one monster per row stays within that.
const HOME_RADIUS: f32 = 250.0;

/// The AI timer (A10): every monster within a region of what a character in
/// the game sees, standing and rested long enough, starts a wander step. A
/// monster strays at most [`HOME_RADIUS`] from its row, less than a region,
/// so one whose row is in sight walks back in after it walked out, instead of
/// standing just beyond. Monsters further away do not think, so the cost
/// follows the players, not the 12,000 monsters of the user's data; a monster
/// in a dungeon or without a walk speed stays where it is.
fn think(world: &mut World) {
    let now = world.steps();
    if !fires(now, AI_STEPS) {
        return;
    }
    let regions: BTreeSet<u16> = world
        .players()
        .filter(|(_, p)| matches!(world.phase(p.session), Some(Phase::Game { .. })))
        .flat_map(|(_, p)| sight::around(p.character.position.region))
        .flat_map(sight::around)
        .collect();
    let near: Vec<u32> = regions
        .into_iter()
        .flat_map(|region| world.placed_in(region).to_vec())
        .collect();
    for uid in near {
        let Some(monster) = world.monster(uid) else {
            continue;
        };
        let speed = world
            .refdata()
            .monster(monster.ref_id)
            .map_or(0.0, |d| d.walk_speed);
        let idle = monster.walk.is_none() && monster.rest_until <= now;
        if !idle || monster.hp == 0 || speed <= 0.0 || is_dungeon(monster.position.region) {
            continue;
        }
        let to = wander_step(monster.position, monster.home, world.chance());
        world.walk_monster(uid, to);
        let rest = rest(world.chance());
        if let Some(monster) = world.monster_mut(uid) {
            monster.rest_until = now + rest;
        }
    }
}

/// Where a monster standing `at` takes its next wander step, in world
/// coordinates: [`STEP_LENGTH`] in a random direction, or toward its `home`
/// when that step would leave [`HOME_RADIUS`].
fn wander_step(at: Position, home: Position, chance: &mut fastrand::Rng) -> Point {
    let (here, home) = (in_world(at), in_world(home));
    let length = STEP_LENGTH.start() + chance.f32() * (STEP_LENGTH.end() - STEP_LENGTH.start());
    let angle = chance.f32() * std::f32::consts::TAU;
    let mut to = Point {
        x: here.x + length * angle.cos(),
        y: here.y,
        z: here.z + length * angle.sin(),
    };
    if (to.x - home.x).hypot(to.z - home.z) > HOME_RADIUS {
        let (dx, dz) = (home.x - here.x, home.z - here.z);
        let back = dx.hypot(dz).min(length);
        let share = back / dx.hypot(dz).max(f32::EPSILON);
        to = Point {
            x: here.x + dx * share,
            y: here.y,
            z: here.z + dz * share,
        };
    }
    to
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every step drawn for a monster at the edge of its home radius, 245
    /// units east of its row, ends within 250 units of the row.
    #[test]
    fn a_wander_step_stays_within_the_home_radius() {
        let home = Position {
            region: 25000,
            x: 900.0,
            y: 0.0,
            z: 1400.0,
            heading: 0,
        };
        let edge = Position {
            x: home.x + 245.0,
            ..home
        };
        let row = in_world(home);
        let mut chance = fastrand::Rng::with_seed(19);
        for _ in 0..100 {
            let to = wander_step(edge, home, &mut chance);
            assert!((to.x - row.x).hypot(to.z - row.z) <= 250.0, "{to:?}");
        }
    }
}
