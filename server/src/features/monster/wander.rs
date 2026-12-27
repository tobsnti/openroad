//! What a calm monster does: it rests, walks a step, rests again, and runs home
//! when it got too far from its place.
//!
//! The rules are the original server's as OpenVSRO rebuilt them
//! [F OpenVSRO, e404152d5]. They fit the captures: half of 1947 calm moves of
//! monsters are longer than 86 units and 11 s after the last one (studio note
//! 2026-11-20-monster-wander-messung), and 136 of 145 runs home end between 0.34
//! and 0.67 home radii from the nest [V capture, peer vSRO]. Left out are the
//! arc in which the original runs home, and that it gives up after 50 s.

use std::f32::consts::TAU;
use std::ops::RangeInclusive;

use packets::region::is_dungeon;

use super::{detour, set_out};
use crate::monster::{rest, Monster};
use crate::tick::STEPS_PER_SECOND;
use crate::walk::{in_world, short_of, span, Point};
use crate::world::World;

/// How often in 100 a monster that has rested walks a step, instead of resting
/// again.
const WALKS: u8 = 75;

/// The length of a step in units.
const LENGTH: RangeInclusive<f32> = 46.0..=124.0;

/// How far a step turns from where the monster faces, to either side, in parts
/// of a full circle: 45 to 135 degrees.
const TURN: RangeInclusive<f32> = 0.125..=0.375;

/// How far ahead a step looks for a wall. If there is one, it goes the other
/// way.
const AHEAD: f32 = 30.0;

/// After this time the next rest begins, even if the step is not at its end:
/// the monster goes on to it.
const STEP_STEPS: RangeInclusive<u64> = 5 * STEPS_PER_SECOND..=6 * STEPS_PER_SECOND;

/// How far from its place a run home ends, in home radii.
const HOME: RangeInclusive<f32> = 1.0 / 3.0..=2.0 / 3.0;

/// Whether `monster`, which does not fight, goes on with what it does at its turn
/// at step `now`: until its rest is over, or until a step takes it out of its home
/// radius. One in a dungeon stays where it is.
pub(super) fn idles(monster: &Monster, now: u64) -> bool {
    let bound = monster.hp == 0 || is_dungeon(monster.position.region);
    let steps = monster.walk.is_some() && !monster.running;
    bound || monster.rest_until > now && !(steps && strays(monster))
}

/// Whether `monster` is out of its home radius.
fn strays(monster: &Monster) -> bool {
    let (here, home) = (in_world(monster.position), in_world(monster.home));
    span(here, home) > monster.tactics.home_radius
}

/// The turn of monster `uid`, which does not fight and does not go on with what
/// it does ([`idles`]). It runs home from out of its home radius; in it, it walks
/// a step or rests again. One without a speed stays where it is.
pub(super) fn decide(world: &mut World, uid: u32) {
    let now = world.steps();
    let Some(monster) = world.monster(uid) else {
        return;
    };
    let (here, home) = (in_world(monster.position), in_world(monster.home));
    let (at, radius) = (monster.position, monster.tactics.home_radius);
    let (mut lasts, mut arrives) = (0, true);
    if strays(monster) {
        let ends = radius * draw(HOME, world.chance());
        let to = short_of(here, home, ends);
        let next = detour(world, uid, to);
        (lasts, arrives) = (set_out(world, uid, next, true), next == to);
    } else if world.chance().u8(0..100) < WALKS {
        let to = step(here, at.heading, world.chance());
        let ahead = short_of(here, to, span(here, to) - AHEAD);
        let shut = world.refdata().ground.way(at, ahead).is_err();
        let to = if shut { opposite(here, to) } else { to };
        let most = world.chance().u64(STEP_STEPS);
        lasts = set_out(world, uid, to, false).min(most);
    }
    // From aside of a wall it runs on home at once.
    let rest = if arrives { rest(world.chance()) } else { 0 };
    if let Some(monster) = world.monster_mut(uid) {
        monster.rest_until = now + lasts + rest;
    }
}

/// As far from `here` as `to`, on the other side.
fn opposite(here: Point, to: Point) -> Point {
    Point {
        x: 2.0 * here.x - to.x,
        z: 2.0 * here.z - to.z,
        ..to
    }
}

/// Where a monster at `here` that faces `facing` walks next.
fn step(here: Point, facing: u16, chance: &mut fastrand::Rng) -> Point {
    let length = draw(LENGTH, chance);
    let turn = draw(TURN, chance) * if chance.bool() { 1.0 } else { -1.0 };
    let (sin, cos) = ((f32::from(facing) / 65_536.0 + turn) * TAU).sin_cos();
    Point {
        x: here.x + length * cos,
        y: here.y,
        z: here.z + length * sin,
    }
}

fn draw(range: RangeInclusive<f32>, chance: &mut fastrand::Rng) -> f32 {
    range.start() + chance.f32() * (range.end() - range.start())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::walk::heading;

    /// 1000 steps of a monster that faces along z: 46 to 124 units long, to its
    /// left and to its right, never ahead or back.
    #[test]
    fn a_step_goes_to_one_side() {
        let here = Point {
            x: 48_900.0,
            y: 0.0,
            z: 187_800.0,
        };
        let mut chance = fastrand::Rng::with_seed(19);
        let mut left = 0;
        for _ in 0..1000 {
            let to = step(here, 0x4000, &mut chance);
            let turn = i32::from(heading(here, to)) - 0x4000;
            let turn = if turn > 0x8000 { turn - 0x10000 } else { turn };
            assert!((0x1FF0..=0x6010).contains(&turn.abs()), "{turn:x}");
            assert!((45.9..124.1).contains(&span(here, to)), "{to:?}");
            left += i32::from(turn > 0);
        }
        assert!((400..600).contains(&left), "{left}");
    }
}
