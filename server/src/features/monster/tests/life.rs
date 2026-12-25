//! How nests fill up, replace their dead and share the places of a hive.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use crate::features::testing::empty_shard;
use crate::features::testing::fight::arena;
use crate::nest::{Nest, Tactics};
use crate::world::World;

/// The steps from one monster of a nest to its next: its 8 to 12 s and up to a
/// second more.
const DELAY: RangeInclusive<u64> = 8 * 30 + 1..=13 * 30;

/// A world with `n` nests of Mangnyangs, each as `tell` leaves it.
fn nests(n: u32, tell: fn(&mut Nest)) -> World {
    let rows = (1..=n).map(|x| format!("1933\t25000\t{x}00.0\t0.0\t100.0\r\n"));
    let mut refdata = arena(&rows.collect::<String>());
    refdata.nests.iter_mut().for_each(tell);
    empty_shard(refdata, |_| {}, vec![])
}

fn die(world: &mut World, uid: u32) {
    world.monster_mut(uid).unwrap().hp = 0;
    world.killed(0, uid);
}

/// How many monsters there are each time that changes within `n` steps, with
/// the step.
fn counts(world: &mut World, n: u64) -> Vec<(u64, usize)> {
    let mut seen = vec![(0, world.monsters().count())];
    for step in 1..=n {
        world.step();
        let now = world.monsters().count();
        if seen.last().is_some_and(|(_, last)| *last != now) {
            seen.push((step, now));
        }
    }
    seen
}

/// A nest of three starts with one monster and gets the others one at a time,
/// but no fourth. When all die at once, it begins anew after their bodies are
/// gone.
#[test]
fn a_nest_fills_up_one_by_one_and_so_replaces_its_dead() {
    let mut world = nests(1, |nest| nest.count = 3);
    let [(0, 1), (second, 2), (third, 3)] = counts(&mut world, 1500)[..] else {
        panic!("three come up");
    };
    for wait in [second, third - second] {
        assert!(DELAY.contains(&wait), "{wait}");
    }
    let all: Vec<u32> = world.monsters().map(|(uid, _)| uid).collect();
    for uid in all {
        die(&mut world, uid);
    }
    let [_, (150, 0), (first, 1), (second, 2), (third, 3)] = counts(&mut world, 1500)[..] else {
        panic!("three come up again");
    };
    for wait in [first - 150, second - first, third - second] {
        assert!(DELAY.contains(&wait), "{wait}");
    }
}

/// Four nests of a hive that has one monster at most: it comes back, but not
/// always in the nest it died in.
#[test]
fn a_hive_of_one_has_its_monster_in_any_of_its_nests() {
    let mut world = nests(4, |nest| nest.hive = Some((2, 1)));
    let mut places = BTreeSet::new();
    for _ in 0..30 {
        let (uid, monster) = world.monsters().next().unwrap();
        places.insert(monster.nest);
        die(&mut world, uid);
        let [(0, 1), (150, 0), (back, 1)] = counts(&mut world, 150 + DELAY.end())[..] else {
            panic!("one comes back, alone");
        };
        assert!(DELAY.contains(&(back - 150)), "{back}");
    }
    assert!(places.len() > 1, "{places:?}");
}

/// A nest that has nothing but champions, which attack of themselves. Each
/// Mangnyang comes up with twice the 54 HP and 1.5 times the speeds of its row,
/// 8 and 22, as on the vSRO server (`packet_dump/0x3015.log:3`), and behaves as
/// they do.
#[test]
fn a_champion_comes_up_with_numbers_of_its_own() {
    let mut world = nests(1, |nest| {
        let theirs = Tactics {
            aggressive: true,
            ..nest.tactics
        };
        nest.champions = Some((101, theirs));
    });
    for _ in 0..2 {
        let (uid, champion) = world.monsters().next().unwrap();
        let data = champion.data;
        let shown = (data.rarity, champion.hp, data.walk_speed, data.run_speed);
        assert_eq!(shown, (1, 108, 12.0, 33.0));
        assert!(champion.tactics.aggressive);
        die(&mut world, uid);
        counts(&mut world, 150 + DELAY.end());
    }
}
