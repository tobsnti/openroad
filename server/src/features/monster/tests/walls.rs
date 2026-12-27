//! Monsters, walls and a hill near Hero, who stands at 969 and 1419.

use std::collections::BTreeSet;

use glam::Vec2;
use packets::Packet;

use super::fight::blows;
use super::hero;
use crate::features::monster::fight::open;
use crate::features::monster::set_out;
use crate::features::testing::fight::{arena, lair, over};
use crate::features::testing::{shard, REGION};
use crate::ground::Ground;
use crate::monster::entity;
use crate::refdata::RefData;
use crate::store::{Character, Position};
use crate::walk::{in_world, on_one_floor, span, Point};
use crate::world::{SessionId, World};

/// A wall north of Hero, across the whole region.
const WALL: f32 = 1450.0;

/// Hero in the game with a Mangnyang at 900 and `z`, on ground 40 units high.
fn walled(z: f32) -> (World, SessionId, u32) {
    let mut refdata = arena(&format!("1933\t{REGION}\t900.0\t0.0\t{z}\r\n"));
    let wall = (Vec2::new(0.0, WALL), Vec2::new(1920.0, WALL));
    refdata.ground = Ground::flat(REGION, 40.0, vec![wall]);
    let (world, cast) = shard(refdata, |_| {}, vec![hero()]);
    let (mob, _) = world.monsters().next().expect("it came up");
    (world, cast[0].0, mob)
}

/// The Mangnyang runs for a place 100 units away, 50 of them beyond the wall.
/// Hero is told that place (0xB021) and, when it has run the 49.8 units to the
/// wall, where it stands (0xB023). From there it does not set out again.
#[test]
fn a_wall_stops_a_monster_on_its_way() {
    let (mut world, hero, mob) = walled(1400.0);
    let here = in_world(world.monster(mob).unwrap().position);
    let there = Point {
        z: here.z + 100.0,
        ..here
    };
    // 49.8 units at 22 units a second.
    assert_eq!(set_out(&mut world, mob, there, true), 68);
    let mut told = Vec::new();
    for (step, packet) in over(&mut world, hero, 90) {
        match packet {
            Packet::MovementResponse(to) if to.unique_id == mob => {
                told.push((step, 0xB021, to.z as f32));
            }
            Packet::MovementPositionUpdate(at) if at.unique_id == mob => {
                assert_eq!((at.x, at.y), (900.0, 40.0));
                told.push((step, 0xB023, at.z));
            }
            _ => {}
        }
    }
    let [(0, 0xB021, 1500.0), (68, 0xB023, stop)] = told[..] else {
        panic!("{told:?}");
    };
    assert!((WALL - 0.3..WALL - 0.1).contains(&stop), "{stop}");
    assert_eq!(set_out(&mut world, mob, there, true), 0);
}

/// The Mangnyang runs over a ridge, from as high on the one side to as high on
/// the other. On its way it is shown on the slope, not on the straight line
/// through the hill, and so is Hero told where it halts (0xB023).
#[test]
fn a_monster_on_its_way_is_told_on_the_ground() {
    let height = |z: f32| 100.0 - (z - 1440.0).abs();
    let mut refdata = arena(&format!("1933\t{REGION}\t900.0\t0.0\t1400.0\r\n"));
    refdata.ground = Ground::ridges(REGION, height, Vec::new());
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero()]);
    let (mob, monster) = world.monsters().next().expect("it came up");
    let here = in_world(monster.position);
    let there = Point {
        z: here.z + 80.0,
        ..here
    };
    set_out(&mut world, mob, there, true);
    over(&mut world, cast[0].0, 40);
    let shown = entity(mob, world.monster(mob).unwrap(), &world.refdata().ground);
    let (y, z) = (shown.position.y, shown.position.z);
    assert!((1425.0..1435.0).contains(&z), "{z}");
    assert!((y - height(z)).abs() < 0.01, "{y} at {z}");
    world.halt_monster(mob);
    let told = over(&mut world, cast[0].0, 1);
    let halts = told.into_iter().filter_map(|(_, packet)| match packet {
        Packet::MovementPositionUpdate(at) if at.unique_id == mob => Some((at.y, at.z)),
        _ => None,
    });
    assert_eq!(halts.collect::<Vec<_>>(), [(y, z)]);
}

/// Ten minutes 20 units beside the wall: no step of the Mangnyang starts
/// towards it from less than 30 units away, and it never gets past it.
#[test]
fn a_step_does_not_start_towards_a_near_wall() {
    let (mut world, _, mob) = walled(WALL - 20.0);
    let mut steps = 0;
    for _ in 0..10 * 60 * 30 {
        world.step();
        let monster = world.monster(mob).unwrap();
        assert!(monster.position.z < WALL, "{:?}", monster.position);
        let starts = monster.walk.filter(|walk| walk.steps == 0);
        if let Some(walk) = starts.filter(|_| !monster.running) {
            let (way_x, way_z) = (walk.to.x - walk.from.x, walk.to.z - walk.from.z);
            let ahead = monster.position.z + 30.0 * way_z / way_x.hypot(way_z);
            assert!(ahead < WALL, "{walk:?}");
            steps += 1;
        }
    }
    assert!(steps > 20, "{steps}");
}

/// A Mangnyang that attacks of itself sees Hero across a wall that ends 40 units
/// to either side of the straight way. It goes around it and strikes him.
#[test]
fn a_monster_goes_around_a_wall_to_its_target() {
    let mut refdata = lair(&format!("1933\t{REGION}\t880.0\t0.0\t1419.0\r\n"), "0");
    let tactics = &mut refdata.nests[0].tactics;
    (tactics.aggressive, tactics.sight) = (true, 300.0);
    let wall = (Vec2::new(920.0, 1379.0), Vec2::new(920.0, 1459.0));
    refdata.ground = Ground::flat(REGION, 40.0, vec![wall]);
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero()]);
    let (mob, _) = world.monsters().next().expect("it came up");
    let blows = blows(&mut world, cast[0].0, mob, 20 * 30);
    assert!(
        !blows.is_empty(),
        "{:?}",
        world.monster(mob).unwrap().position
    );
}

/// Three rooms of a dungeon in a row, the middle one lower: their middles.
const ROW: [(f32, f32, f32); 3] = [
    (-100.0, 40.0, 1419.0),
    (-140.0, 38.0, 1419.0),
    (-180.0, 40.0, 1419.0),
];

/// Seven rooms around three sides of a square: from the first to the last it is
/// 80 units, and 240 by the others.
const BEND: [(f32, f32, f32); 7] = [
    (-100.0, 40.0, 1419.0),
    (-140.0, 40.0, 1419.0),
    (-180.0, 40.0, 1419.0),
    (-180.0, 40.0, 1459.0),
    (-180.0, 40.0, 1499.0),
    (-140.0, 40.0, 1499.0),
    (-100.0, 40.0, 1499.0),
];

/// `rooms` of a dungeon, 40 units long each. Hero stands in the first and a
/// Mangnyang in the last.
fn dungeon(rooms: &[(f32, f32, f32)]) -> (RefData, Character) {
    let at = |&(x, y, z): &(f32, f32, f32)| Position {
        region: 0x8001,
        x,
        y,
        z,
        heading: 0,
    };
    let (x, y, z) = rooms[rooms.len() - 1];
    let mut refdata = lair(&format!("1933\t-32767\t{x}\t{y}\t{z}\r\n"), "0");
    let floors = rooms.iter().map(at);
    refdata.ground = floors.fold(Ground::default(), |ground, room| {
        ground.with_floor(room, room.y, 8)
    });
    let hero = Character {
        position: at(&rooms[0]),
        ..hero()
    };
    (refdata, hero)
}

/// In a dungeon a Mangnyang that attacks of itself runs through the rooms to Hero
/// and strikes him.
#[test]
fn a_monster_goes_from_room_to_room_to_its_target() {
    let (mut refdata, hero) = dungeon(&ROW);
    let tactics = &mut refdata.nests[0].tactics;
    (tactics.aggressive, tactics.sight) = (true, 300.0);
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero]);
    let (mob, _) = world.monsters().next().expect("it came up");
    let blows = blows(&mut world, cast[0].0, mob, 20 * 30);
    let at = world.monster(mob).unwrap().position;
    assert!(!blows.is_empty(), "{at:?}");
    assert_eq!(at.region, 0x8001);
}

/// It finds the way around a bend, where no step aside brings it any nearer. When
/// Hero is dead it runs home the same way, to two thirds of its 40 units at most.
#[test]
fn a_monster_finds_the_way_through_the_rooms() {
    let (mut refdata, hero) = dungeon(&BEND);
    let tactics = &mut refdata.nests[0].tactics;
    (tactics.aggressive, tactics.sight) = (true, 300.0);
    tactics.home_radius = 40.0;
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero]);
    let (mob, monster) = world.monsters().next().expect("it came up");
    let home = in_world(monster.home);
    let away = |world: &World| span(in_world(world.monster(mob).unwrap().position), home);
    let (session, uid) = cast[0];
    let blows = blows(&mut world, session, mob, 20 * 30);
    assert!(!blows.is_empty(), "{}", away(&world));
    world.player_mut(uid).unwrap().character.hp = 0;
    let steps = (0..30 * 30).take_while(|_| {
        world.step();
        away(&world) > 40.0 * 2.0 / 3.0 + 1.0
    });
    assert!(steps.count() < 30 * 30, "{}", away(&world));
}

/// From the next room it strikes him. Lifted to the floor above, 140 units up as in the
/// Donwhang cave, it does not any more, and one that comes up there does not see him.
#[test]
fn a_monster_lets_be_who_is_on_another_floor() {
    let [here, above, beside] =
        [(-100.0, 40.0), (-100.0, 180.0), (-140.0, 40.0)].map(|(x, y)| (x, y, 1419.0));
    for (rooms, strikes) in [(&[here, above, beside][..], true), (&[here, above], false)] {
        let (mut refdata, hero) = dungeon(rooms);
        let tactics = &mut refdata.nests[0].tactics;
        (tactics.aggressive, tactics.sight) = (true, 300.0);
        let (mut world, cast) = shard(refdata, |_| {}, vec![hero]);
        let (mob, _) = world.monsters().next().expect("it came up");
        let struck = blows(&mut world, cast[0].0, mob, 10 * 30);
        assert_eq!(!struck.is_empty(), strikes, "{rooms:?}");
        world.halt_monster(mob);
        world.monster_mut(mob).unwrap().position.y = 180.0;
        assert_eq!(blows(&mut world, cast[0].0, mob, 10 * 30), []);
    }
}

/// From straight above Hero, on another floor, it comes down a winding stair until it can
/// strike him. From the foot of the stair it goes home until it is on its own floor.
#[test]
fn a_monster_takes_the_stairs() {
    let square = [&BEND[..], &[(-100.0, 40.0, 1459.0)]].concat();
    let climb = (0..25u8).map(|step| f32::from(step) * 4.5);
    let stairs = square.iter().cycle().zip(climb);
    let stairs: Vec<_> = stairs.map(|(&(x, y, z), up)| (x, y + up, z)).collect();
    let (refdata, hero) = dungeon(&stairs);
    let foot = hero.position;
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero]);
    let ((session, uid), (mob, monster)) = (cast[0], world.monsters().next().expect("it came up"));
    let home = monster.home;
    let is_up = |world: &World| on_one_floor(world.monster(mob).unwrap().position, home);
    open(&mut world, mob, uid);
    assert_ne!(blows(&mut world, session, mob, 40 * 30), []);
    world.player_mut(uid).unwrap().character.hp = 0;
    world.halt_monster(mob);
    world.monster_mut(mob).unwrap().position = foot;
    assert!(!is_up(&world));
    let steps = (0..40 * 30).take_while(|_| {
        world.step();
        !is_up(&world)
    });
    assert!(steps.count() < 40 * 30);
}

/// A calm one wanders about there, but never to where no room is.
#[test]
fn a_calm_monster_stays_in_its_rooms() {
    let (refdata, hero) = dungeon(&ROW);
    let (mut world, _) = shard(refdata, |_| {}, vec![hero]);
    let (mob, _) = world.monsters().next().expect("it came up");
    let mut seen = BTreeSet::new();
    for _ in 0..300 * 30 {
        world.step();
        let at = world.monster(mob).unwrap().position;
        let inside = (-200.0..=-80.0).contains(&at.x) && (1399.0..=1439.0).contains(&at.z);
        assert!(inside && at.region == 0x8001, "{at:?}");
        seen.insert(at.x as i32 / 40);
    }
    assert!(seen.len() > 1, "{seen:?}");
}

/// A Mangnyang 300 units north of its place, with a wall of 80 units across the
/// way, runs around it and home, to two thirds of its 250 at most, without a
/// rest on the way.
#[test]
fn a_monster_runs_home_around_a_wall() {
    let mut refdata = arena(&format!("1933\t{REGION}\t900.0\t0.0\t1300.0\r\n"));
    let wall = (Vec2::new(860.0, 1550.0), Vec2::new(940.0, 1550.0));
    refdata.ground = Ground::flat(REGION, 40.0, vec![wall]);
    let (mut world, _) = shard(refdata, |_| {}, vec![hero()]);
    let (mob, monster) = world.monsters().next().expect("it came up");
    let home = in_world(monster.home);
    world.monster_mut(mob).unwrap().position.z = 1600.0;
    let away = |world: &World| span(in_world(world.monster(mob).unwrap().position), home);
    let runs = |world: &World| world.monster(mob).unwrap().running;
    while !runs(&world) {
        world.step();
    }
    // 300 units and the way around the wall, at 22 a second.
    let steps = (0..20 * 30).take_while(|_| {
        world.step();
        away(&world) > 250.0 * 2.0 / 3.0 + 1.0
    });
    assert!(steps.count() < 15 * 30, "{}", away(&world));
}
