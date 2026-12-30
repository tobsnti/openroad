//! How nests fill up, replace their dead and share the places of a hive.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use glam::Vec2;
use packets::agent::party::PartySetup;
use sro_textdata::nest::RefHive;

use crate::features::combat::api::kill;
use crate::features::testing::fight::{arena, MANGNYANG};
use crate::features::testing::{character, empty_shard, found_party, row, shard, teleport};
use crate::ground::Ground;
use crate::nest::{Nest, Tactics};
use crate::refdata::RefData;
use crate::world::{SessionId, World};

/// The steps from one monster of a nest to its next: its 8 to 12 s and up to a
/// second more.
const DELAY: RangeInclusive<u64> = 8 * 30 + 1..=13 * 30;

/// `n` nests of Mangnyangs, each as `tell` leaves it.
fn field(n: u32, tell: fn(&mut Nest)) -> RefData {
    let rows = (1..=n).map(|x| format!("1933\t25000\t{x}00.0\t0.0\t100.0\r\n"));
    let mut refdata = arena(&rows.collect::<String>());
    refdata.nests.iter_mut().for_each(tell);
    refdata
}

/// A world with the nests of [`field`].
fn nests(n: u32, tell: fn(&mut Nest)) -> World {
    empty_shard(field(n, tell), |_| {}, vec![])
}

pub(super) fn die(world: &mut World, uid: u32) {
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

/// The nest has two monsters in all, though each dies as soon as it is up.
#[test]
fn where_monsters_come_up_once_none_replaces_the_dead() {
    let mut world = nests(1, |nest| (nest.count, nest.once) = (2, true));
    let mut died = 0;
    for _ in 0..2000 {
        let up = world.monsters().find(|(_, m)| m.hp > 0);
        if let Some(uid) = up.map(|(uid, _)| uid) {
            die(&mut world, uid);
            died += 1;
        }
        world.step();
    }
    assert_eq!((died, world.monsters().count()), (2, 0));
}

#[test]
fn a_nest_that_sleeps_has_no_monsters() {
    let mut world = nests(1, |nest| nest.asleep = true);
    assert_eq!(counts(&mut world, 1500), [(0, 0)]);
}

/// Nests next to a wall, on ground 40 units above their rows: every monster
/// comes up in front of it and on the ground. A nest whose place fell behind it
/// has no monster at first, but tries again long before the 8 s are over that
/// it waits for another.
#[test]
fn no_monster_comes_up_behind_a_wall() {
    let mut refdata = field(19, |nest| nest.spread = 50.0);
    let wall = (Vec2::new(0.0, 110.0), Vec2::new(1920.0, 110.0));
    refdata.ground = Ground::flat(25000, 40.0, vec![wall]);
    let mut world = empty_shard(refdata, |_| {}, vec![]);
    let first = world.monsters().count();
    assert!((5..15).contains(&first), "{first}");
    counts(&mut world, 7 * 30);
    let up: Vec<(f32, f32)> = world
        .monsters()
        .map(|(_, monster)| (monster.position.y, monster.position.z))
        .collect();
    assert_eq!(up.len(), 19);
    assert!(up.iter().all(|(y, z)| *y == 40.0 && *z < 110.0), "{up:?}");
}

/// The row of a nest on a building, 60 units above its floor and 500 above the
/// land around it: its monsters come up on that floor.
#[test]
fn a_nest_on_a_building_has_its_monsters_there() {
    let mut refdata = field(1, |nest| nest.spread = 10.0);
    let ground = Ground::flat(25000, -500.0, vec![]);
    refdata.ground = ground.with_floor(refdata.nests[0].position, -60.0, 0);
    let world = empty_shard(refdata, |_| {}, vec![]);
    let (_, monster) = world.monsters().next().unwrap();
    assert_eq!((monster.position.y, monster.home.y), (-60.0, -60.0));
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

/// Two players stay at the nest of one monster. That is a crowd for it: the next one comes
/// after 70 of its 100 s.
#[test]
fn a_crowd_at_a_nest_brings_the_next_monster_sooner() {
    let refdata = field(1, |nest| {
        nest.delay = (100, 100);
        nest.crowd = Some(RefHive {
            id: 2,
            by_players: 1,
            count: 0,
            monsters_per_player: 1.0,
            speed_step: 30,
            speed_most: 80,
            world: 1,
            hatches: 1,
        });
    });
    let cast = ["Hero", "Rin"].map(|name| character(name, 100.0, 100.0));
    let (mut world, _) = shard(refdata, |_| {}, cast.into());
    let (uid, _) = world.monsters().next().unwrap();
    die(&mut world, uid);
    let [(0, 1), (gone, 0), (back, 1)] = counts(&mut world, 2500)[..] else {
        panic!("one comes back");
    };
    assert!(
        (70 * 30 + 1..=71 * 30).contains(&(back - gone)),
        "{gone} {back}"
    );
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
            sees_hidden: false,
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

/// Hero and Rin are in a party with `setup`. Rin does `then`, and Hero kills a
/// monster of level 10 called `name` in its nest. The rarity and the HP of the
/// next twelve that come up there and die of nothing.
fn after_a_party(name: &str, setup: u8, then: fn(&mut World, SessionId, u32)) -> Vec<(u8, u32)> {
    let mut refdata = arena(MANGNYANG);
    let kind = [(1, "1933"), (2, name), (9, "1"), (10, "2"), (11, "1")];
    let values = [(12, "1"), (46, "8"), (47, "22"), (57, "10"), (59, "54")];
    let monster = row(105, &[kind, values].concat());
    refdata.add_characters(&monster).unwrap();
    let cast = ["Hero", "Rin"].map(|name| character(name, 969.0, 1419.0));
    let (mut world, cast) = shard(refdata, |_| {}, cast.into());
    found_party(&mut world, &cast, setup);
    then(&mut world, cast[1].0, cast[1].1);
    let (first, _) = world.monsters().next().unwrap();
    world.monster_mut(first).unwrap().hurt(cast[0].1, 54);
    die(&mut world, first);
    let next = |_| {
        counts(&mut world, 150 + DELAY.end());
        let (uid, monster) = world.monsters().next().unwrap();
        let shown = (monster.data.rarity, monster.hp);
        die(&mut world, uid);
        shown
    };
    (0..12).map(next).collect()
}

/// Where one of a party that shares its EXP killed with another near, one party
/// monster comes up, sooner or later, with ten times the HP. None does for a
/// party that does not share, for one whose other member is dead or 1048 units
/// away, or in place of a quest's own monster.
#[test]
fn a_party_monster_comes_up_where_a_party_killed() {
    let near = |_: &mut World, _, _| {};
    let far = |world: &mut World, session, _| {
        teleport(world, session, 1900.0, 1900.0);
    };
    let dead = |world: &mut World, _, uid| assert!(kill(world, uid));
    let shares = PartySetup::EXP_SHARED;
    let mut come = after_a_party("MOB", shares, near);
    come.retain(|shown| *shown != (0, 54));
    assert_eq!(come, [(0x10, 540)]);
    for ordinary in [
        after_a_party("MOB", 0, near),
        after_a_party("MOB", shares, far),
        after_a_party("MOB", shares, dead),
        after_a_party("MOB_QT_01", shares, near),
    ] {
        assert_eq!(ordinary, [(0, 54); 12]);
    }
}
