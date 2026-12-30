//! What monsters do of themselves: their calm steps, their fights, their
//! bodies and their nests. What a monster is and how a client is shown it is
//! the core's ([`crate::monster`]).
//!
//! This is a feature and not the core's: a monster that fights deals damage
//! and kills, and that is `features/combat`, which the core may not name (ADR
//! 0016).

mod crowd;
mod fight;
mod life;
mod raid;
mod recovery;
mod special;
#[cfg(test)]
mod tests;
mod unique;
mod wander;

use std::f32::consts::TAU;

use packets::agent::ingame::{
    EntitySpeedUpdate, EntityStateUpdate, MOTION_STATE_RUN, MOTION_STATE_WALK, STATE_KIND_MOTION,
};
use packets::Packet;

use crate::registrar::Registrar;
use crate::sight::{self, Region, Square};
use crate::tick::{Stage, AI_STEPS, STEPS_PER_SECOND};
use crate::walk::{in_world, span, Point, AT_A_WALL};
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Awake>();
    r.foe_of(fight::foe);
    r.timer(Stage::Ai, think);
    fight::register(r);
    life::register(r);
    raid::register(r);
    recovery::register(r);
    special::register(r);
    unique::register(r);
}

/// How far a monster goes aside when there is a wall in its way.
const ASIDE: f32 = 20.0;

/// How many regions from a character a monster is awake. In the original all
/// are [F OpenVSRO, e404152d5]. One strays up to 1,500 units from its place, and
/// one that falls asleep out there does not come back: with two squares instead,
/// half of the monsters around a character that stood still were gone after an
/// hour.
const NEAR: u16 = 2;

/// Who is awake, as of the last [`AI_STEPS`].
#[derive(Default)]
struct Awake {
    /// The monsters near a character, and what else stands among them, which
    /// decides nothing.
    monsters: Vec<u32>,
    /// The characters in the game and their pets, each after its square and in the
    /// order of these ([`characters_in`]).
    characters: Vec<(Square, u32)>,
}

/// The AI timer (A10): each awake monster decides once in [`AI_STEPS`]. They
/// take turns, a ninth of them at each step, so that no step waits for all.
fn think(world: &mut World) {
    let every = AI_STEPS as usize;
    let turn = world.steps() as usize % every;
    if turn == 0 {
        *world.state_mut::<Awake>() = awake(world);
    }
    let awake = world.state_mut::<Awake>();
    let characters = std::mem::take(&mut awake.characters);
    let monsters = awake.monsters.iter();
    let deciding: Vec<u32> = monsters.skip(turn).step_by(every).copied().collect();
    let now = world.steps();
    for uid in deciding {
        let monster = world.monster(uid).filter(|m| now >= m.still_until);
        let Some(monster) = monster else {
            continue;
        };
        if fight::fights(world, uid) {
            fight::decide(world, uid);
        } else if let Some(foe) = fight::sees(world, uid, monster, &characters) {
            fight::open(world, uid, foe);
        } else if !wander::idles(monster, now) {
            wander::decide(world, uid);
        }
    }
    world.state_mut::<Awake>().characters = characters;
}

/// The monsters at most [`NEAR`] regions from a character in the game. The
/// others sleep and cost nothing: the AI's cost follows the characters, not
/// the monsters of the user's data.
fn awake(world: &World) -> Awake {
    let players = world.players();
    let at = players.map(|(uid, player)| (sight::square(player.character.position), uid));
    let mut characters: Vec<(Square, u32)> = at.collect();
    characters.sort_unstable();
    let regions = characters.chunk_by(|a, b| a.0.region == b.0.region);
    let regions = regions.map(|here| here[0].0.region);
    let mut near: Vec<Region> = regions.flat_map(|at| sight::within(at, NEAR)).collect();
    near.sort_unstable();
    near.dedup();
    let near = near.into_iter();
    let monsters = near.flat_map(|region| world.placed_in_region(region));
    let monsters = monsters.copied().collect();
    let pets = world.companions();
    let pets = pets.filter(|(uid, _)| !world.is_mercenary(*uid));
    characters.extend(pets.map(|(uid, pet)| (sight::square(pet.position), uid)));
    characters.sort_unstable();
    Awake {
        monsters,
        characters,
    }
}

/// Those of `characters` ([`Awake`]) that are in `square`.
fn characters_in(characters: &[(Square, u32)], square: Square) -> impl Iterator<Item = u32> + '_ {
    let from = characters.partition_point(|(at, _)| *at < square);
    let here = characters[from..]
        .iter()
        .take_while(move |(at, _)| *at == square);
    here.map(|(_, uid)| *uid)
}

/// Where monster `uid` goes to get to `to`: straight there, or if there is a wall
/// in the way, through the rooms of its dungeon to `goal`, a place near `to`.
/// Without such a way it goes [`ASIDE`] units in the first direction that is free
/// for so long. It turns by 10 degrees each time, one monster left and the next one
/// right, so that a pack parts at a wall.
///
/// The original has the same 36 directions, but when it is bound for a greater z
/// it begins with the way back, and so hardly gets around anything
/// [F OpenVSRO, e404152d5]. Here it begins ahead.
fn detour(world: &World, uid: u32, to: Point, goal: Point) -> Point {
    let Some(monster) = world.monster(uid) else {
        return to;
    };
    let (ground, at) = (&world.refdata().ground, monster.position);
    if ground.way(at, to).is_ok() {
        return to;
    }
    if let Some(next) = ground.through_rooms(at, goal) {
        return next;
    }
    let here = in_world(at);
    let ahead = (to.z - here.z).atan2(to.x - here.x);
    let turn = if uid.is_multiple_of(2) { TAU } else { -TAU } / 36.0;
    let mut asides = (1..36u8).map(|turns| {
        let (sin, cos) = (ahead + f32::from(turns) * turn).sin_cos();
        Point {
            x: here.x + ASIDE * cos,
            y: here.y,
            z: here.z + ASIDE * sin,
        }
    });
    let free = asides.find(|aside| ground.way(at, *aside).is_ok());
    free.unwrap_or(to)
}

/// Monster `uid` sets out for `to`, running or walking, if its row has a speed
/// for it. A wall in the way stops it; it does not set out if it stands at one.
/// When running or walking is not how it went last, who sees it is told its
/// speeds (0x30D0) and then its gait (0x30BF) (240 runs) [V capture, peer vSRO].
/// Returns how many steps the way takes, 0 if it does not go.
fn set_out(world: &mut World, uid: u32, to: Point, running: bool) -> u64 {
    let Some(monster) = world.monster(uid) else {
        return 0;
    };
    let from = in_world(monster.position);
    let (ends, wall) = match world.refdata().ground.way(monster.position, to) {
        Ok(height) => (Point { y: height, ..to }, false),
        Err(stop) => (stop, true),
    };
    let way = span(from, ends);
    if wall && way < AT_A_WALL {
        return 0;
    }
    let monster = world.monster_mut(uid).expect("it was just there");
    let (walk_speed, run_speed) = monster.speeds();
    let (speed, gait) = if running {
        (run_speed, MOTION_STATE_RUN)
    } else {
        (walk_speed, MOTION_STATE_WALK)
    };
    if speed <= 0.0 {
        return 0;
    }
    if monster.running != running {
        monster.running = running;
        let speeds = EntitySpeedUpdate {
            unique_id: uid,
            walk_speed,
            run_speed,
        };
        let gait = EntityStateUpdate {
            unique_id: uid,
            kind: STATE_KIND_MOTION,
            value: gait,
            unk_u8_00: None,
        };
        let observers = world.observers(uid);
        world.broadcast(&observers, Packet::EntitySpeedUpdate(speeds));
        world.broadcast(&observers, Packet::EntityStateUpdate(gait));
    }
    // Who sees it is told the whole way; that a wall ends it, once it is there.
    world.walk_monster(uid, Point { y: ends.y, ..to }, speed);
    let monster = world.monster_mut(uid);
    if let Some(walk) = monster.and_then(|m| m.walk.as_mut()) {
        walk.to = ends;
    }
    (way / speed * STEPS_PER_SECOND as f32).ceil() as u64
}
