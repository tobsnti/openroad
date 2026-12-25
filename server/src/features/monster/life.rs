//! The end of a monster and the next one of its nest.
//!
//! A nest starts with one monster and brings up another whenever its delay is
//! over, one at a time, until it is full. A dead one keeps its place until its
//! body is gone; the delay of a full nest begins only then. Nests of a limited
//! hive share its places: which of them the next monster comes from is drawn
//! each time, so a unique monster comes back somewhere else. All of this is
//! [F OpenVSRO, e404152d5]; 14 of 17 returns in the captures fit it.

use std::collections::{BTreeMap, HashMap};
use std::f32::consts::TAU;

use fastrand::Rng;
use packets::region::is_dungeon;

use crate::nest::Nest;
use crate::registrar::Registrar;
use crate::sight;
use crate::store::Position;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::walk::{in_region, in_world, Point};
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Nests>();
    r.on_start(settle);
    r.on_kill(|world, _, uid| fell(world, uid));
    r.timer(Stage::World, tend);
}

/// What the nests have and wait for. A nest is known by its index in
/// [`crate::refdata::RefData::nests`].
#[derive(Default)]
struct Nests {
    /// How many monsters each has, the bodies among them.
    having: Vec<u32>,
    /// Those whose next monster is due, by the step.
    due: BTreeMap<u64, Vec<usize>>,
    /// The nests of each limited hive.
    hives: HashMap<u32, Vec<usize>>,
    /// The bodies to take away, by the step.
    bodies: BTreeMap<u64, Vec<u32>>,
}

/// A dead monster's body lies 5 s, then it is taken away (0x3016), as on the
/// vSRO server (4.89 to 5.67 s after the killing swing, median 5.008, for 173
/// of 173 kills) [V capture, peer vSRO].
const BODY_STEPS: u64 = 150;

/// The rarity of a unique monster.
const UNIQUE: u8 = 3;

/// The world starts: each nest of monsters gets its first one, but of a limited
/// hive's only as many as it may have, drawn by lot. The original fills those
/// in the order of its table; the lot is what it does at every later one.
fn settle(world: &mut World) {
    let nests = world.refdata().nests.clone();
    world.state_mut::<Nests>().having = vec![0; nests.len()];
    let mut hives = BTreeMap::<u32, (u32, Vec<usize>)>::new();
    for (at, nest) in nests.iter().enumerate() {
        if world.refdata().monster(nest.ref_id).is_none() {
            continue;
        }
        match nest.hive {
            Some((hive, most)) => hives.entry(hive).or_insert((most, vec![])).1.push(at),
            None => hatch(world, at),
        }
    }
    for (hive, (most, mut of)) in hives {
        world.chance().shuffle(&mut of);
        let room: u32 = of.iter().map(|at| nests[*at].count).sum();
        let first = of.len().min(most as usize);
        for at in &of[..first] {
            hatch(world, *at);
        }
        world.state_mut::<Nests>().hives.insert(hive, of);
        for _ in first..most.min(room) as usize {
            draw(world, hive);
        }
    }
}

/// Monster `uid` died this step: its body lies for a while.
fn fell(world: &mut World, uid: u32) {
    let gone = world.steps() + BODY_STEPS;
    let bodies = &mut world.state_mut::<Nests>().bodies;
    bodies.entry(gone).or_default().push(uid);
}

/// Each step: the bodies whose time is up are taken away from the clients that
/// know them, and the nests whose delay is over bring up a monster.
fn tend(world: &mut World) {
    let now = world.steps();
    let nests = world.state_mut::<Nests>();
    let bodies = nests.bodies.remove(&now).unwrap_or_default();
    let due = nests.due.remove(&now).unwrap_or_default();
    for uid in bodies {
        for session in world.observers(uid) {
            world.hide(session, uid);
        }
        let nest = world.monster(uid).and_then(|m| m.nest);
        world.remove_monster(uid);
        if let Some(at) = nest {
            vacate(world, at);
        }
    }
    for at in due {
        hatch(world, at);
    }
}

/// Nest `at` has a place again.
fn vacate(world: &mut World, at: usize) {
    let nest = world.refdata().nests[at];
    let having = &mut world.state_mut::<Nests>().having[at];
    *having -= 1;
    let was_full = *having + 1 == nest.count;
    match nest.hive {
        Some((hive, _)) => draw(world, hive),
        None if was_full => wait(world, at),
        // Its delay runs already.
        None => {}
    }
}

/// The delay of nest `at` is over, or it is the first time: a monster comes up.
fn hatch(world: &mut World, at: usize) {
    let nest = world.refdata().nests[at];
    let having = &mut world.state_mut::<Nests>().having[at];
    if *having < nest.count {
        *having += 1;
        let more = *having < nest.count;
        let row = world.refdata().monster(nest.ref_id);
        let unique = row.is_some_and(|row| row.rarity == UNIQUE);
        let up = place(&nest, unique, world.chance());
        let uid = world.place_monster(nest.ref_id, up);
        let uid = uid.expect("only a nest of monsters waits");
        let monster = world.monster_mut(uid).expect("it was just placed");
        (monster.home, monster.nest) = (nest.position, Some(at));
        sight::monster_returned(world, uid);
        if more && nest.hive.is_none() {
            wait(world, at);
        }
    } else if let Some((hive, _)) = nest.hive {
        // Another of the hive's places filled it since the lot fell on it.
        draw(world, hive);
    }
}

/// A place of `hive` goes to one of its nests that has room, by lot.
fn draw(world: &mut World, hive: u32) {
    let nests = &world.refdata().nests;
    let state = world.state::<Nests>();
    let roomy = |at: &usize| state.having[*at] < nests[*at].count;
    let of = state.hives[&hive].iter().copied();
    let of: Vec<usize> = of.filter(roomy).collect();
    if let Some(at) = world.chance().choice(of) {
        wait(world, at);
    }
}

/// The next monster of nest `at` is due after a time drawn from its delay and
/// up to a second more, for the original looks once a second.
fn wait(world: &mut World, at: usize) {
    let (least, most) = world.refdata().nests[at].delay;
    let (least, most) = (u64::from(least), u64::from(most) + 1);
    let steps = least * STEPS_PER_SECOND..most * STEPS_PER_SECOND;
    let due = world.steps() + 1 + world.chance().u64(steps);
    let nests = world.state_mut::<Nests>();
    nests.due.entry(due).or_default().push(at);
}

/// Where a monster of `nest` comes up: in any direction, at 70 % in the outer
/// third of the nest's spread, at 20 % in the middle one and at 10 % in the
/// inner one. It faces anywhere, but a unique one as its nest does. The
/// original does not let one come up behind a wall; this server knows none.
fn place(nest: &Nest, unique: bool, chance: &mut Rng) -> Position {
    let mut up = nest.position;
    if !unique {
        up.heading = chance.u16(..);
    }
    if nest.spread == 0.0 {
        return up;
    }
    let third = match chance.u8(0..100) {
        0..70 => 2.0,
        70..90 => 1.0,
        _ => 0.0,
    };
    let away = nest.spread * (third + chance.f32()) / 3.0;
    let (sin, cos) = (chance.f32() * TAU).sin_cos();
    if is_dungeon(up.region) {
        up.x += away * cos;
        up.z += away * sin;
        return up;
    }
    let there = in_world(up);
    let (region, at) = in_region(Point {
        x: there.x + away * cos,
        z: there.z + away * sin,
        ..there
    });
    (up.region, up.x, up.z) = (region, at.x, at.z);
    up
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nest::Tactics;
    use crate::walk::distance;

    /// 1000 monsters of a nest at the western edge of its region come up within
    /// its 600 units, in this region and the next one: about 700 in the outer
    /// third and 100 in the inner one.
    #[test]
    fn most_monsters_come_up_in_the_outer_third_of_the_spread() {
        let nest = Nest {
            ref_id: 1933,
            position: Position {
                region: 25000,
                x: 10.0,
                y: 0.0,
                z: 900.0,
                heading: 0,
            },
            count: 1,
            spread: 600.0,
            delay: (8, 12),
            hive: None,
            tactics: Tactics::default(),
        };
        let mut chance = Rng::with_seed(19);
        let (mut thirds, mut west) = ([0; 3], 0);
        for _ in 0..1000 {
            let up = place(&nest, false, &mut chance);
            thirds[(distance(up, nest.position) / 200.0) as usize] += 1;
            west += u32::from(up.region == 24999);
        }
        assert!((650..750).contains(&thirds[2]), "{thirds:?}");
        assert!((50..150).contains(&thirds[0]), "{thirds:?}");
        assert!((400..600).contains(&west), "{west}");
    }
}
