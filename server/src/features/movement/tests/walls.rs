//! A wall and a hill in the way of a character.

use glam::Vec2;
use packets::agent::prelude::{MovementPositionUpdate, MovementRequest, MovementResponse};

use super::hero;
use crate::features::movement::walking::{approach, halt};
use crate::features::testing::{
    character, frames, opcodes, record, send, shard, steps, teleport, wire, REGION,
};
use crate::ground::Ground;
use crate::refdata::RefData;
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

/// A wall 50 units north of [`hero`], across the whole region.
const WALL: f32 = 1469.0;

/// The ground: a ridge between him and the wall.
fn height(z: f32) -> f32 {
    100.0 - (z - 1440.0).abs()
}

/// [`hero`] and Other, who sees him, in the game.
fn walled() -> (World, [(SessionId, u32); 2]) {
    let mut refdata = RefData::default();
    let wall = (Vec2::new(0.0, WALL), Vec2::new(1920.0, WALL));
    refdata.ground = Ground::ridges(REGION, height, vec![wall]);
    let cast = vec![hero(), character("Other", 979.0, 1419.0)];
    let (world, cast) = shard(refdata, |_| {}, cast);
    (world, [cast[0], cast[1]])
}

/// To the place beyond the wall, 150 units straight north.
fn north() -> MovementRequest {
    MovementRequest::ToLocation {
        region: REGION,
        x: 969,
        y: 0,
        z: 1569,
    }
}

/// The answer to it.
fn goes(unique_id: u32) -> (u16, Vec<u8>) {
    wire(MovementResponse {
        unique_id,
        has_destination: true,
        region: REGION,
        x: 969,
        y: 0,
        z: 1569,
        ..Default::default()
    })
}

/// What tells where the character `uid` stands: on the ground, looking north.
fn stands(world: &World, uid: u32) -> (u16, Vec<u8>) {
    let at = world.player(uid).unwrap().character.position;
    assert!((at.y - height(at.z)).abs() < 0.01, "{at:?}");
    wire(MovementPositionUpdate {
        unique_id: uid,
        region: REGION,
        x: 969.0,
        y: at.y,
        z: at.z,
        heading: 0x4000,
    })
}

/// Hero and Other are told the place he asked for (0xB021) and, when he has run
/// the 49.8 units to the wall, where he stands (0xB023). Asked again, he is told
/// both again.
#[test]
fn a_wall_stops_a_character_on_its_way() {
    let (mut world, [(hero, uid), (other, _)]) = walled();
    send(&mut world, hero, north());
    steps(&mut world, STEPS_PER_SECOND - 1);
    assert_eq!(frames(&mut world, hero), [goes(uid)]);
    steps(&mut world, 1);
    assert_eq!(frames(&mut world, hero), [stands(&world, uid)]);
    assert_eq!(frames(&mut world, other), [goes(uid), stands(&world, uid)]);
    let at = world.player(uid).unwrap().character.position;
    assert!((WALL - 0.3..WALL - 0.1).contains(&at.z), "{at:?}");
    steps(&mut world, STEPS_PER_SECOND);
    assert_eq!(frames(&mut world, hero), []);
    send(&mut world, hero, north());
    steps(&mut world, 1);
    assert_eq!(frames(&mut world, hero), [goes(uid), stands(&world, uid)]);
}

/// Sent north without a place to go to, Hero stops at the wall as well. Who comes
/// into his sight on the way is shown that he goes that way.
#[test]
fn a_wall_stops_a_character_that_goes_in_a_direction() {
    let (mut world, [(hero, uid), (other, _)]) = walled();
    let north = MovementRequest::ToAngle { angle: 0x4000 };
    send(&mut world, hero, north);
    // 20 units.
    steps(&mut world, 12);
    teleport(&mut world, other, 979.0, 1419.0);
    let shown = record(&mut world, other, uid).movement.unwrap();
    assert_eq!((shown.source, shown.angle), (Some(1), Some(0x4000)));
    steps(&mut world, STEPS_PER_SECOND - 12);
    assert_eq!(frames(&mut world, other), [stands(&world, uid)]);
}

/// On the ridge Hero is shown and told on the ground, not on the straight line
/// through it. His record names the place he asked for, beyond the wall.
#[test]
fn a_character_on_its_way_is_told_on_the_ground() {
    let (mut world, [(hero, uid), (other, _)]) = walled();
    send(&mut world, hero, north());
    // 20 units.
    steps(&mut world, 12);
    teleport(&mut world, other, 979.0, 1419.0);
    let shown = record(&mut world, other, uid);
    let (y, z) = (shown.position.y, shown.position.z);
    assert!((1438.0..1440.0).contains(&z), "{z}");
    assert!((y - height(z)).abs() < 0.01, "{y} at {z}");
    let way = shown.movement.unwrap();
    assert_eq!((way.dest_region, way.dest_z), (Some(REGION), Some(1569)));
    halt(&mut world, uid);
    assert_eq!(frames(&mut world, other), [stands(&world, uid)]);
}

/// Hero goes for something beyond the wall. He runs up to the wall and stands
/// there without another word, until what he goes for is on his side.
#[test]
fn who_approaches_stands_at_a_wall_until_there_is_a_way() {
    let (mut world, [(hero, uid), _]) = walled();
    let there = |z| character("", 969.0, z).position;
    for _ in 0..2 * STEPS_PER_SECOND {
        if world.player(uid).unwrap().walk.is_none() {
            approach(&mut world, uid, there(1571.0), 2.0);
        }
        world.step();
    }
    assert_eq!(frames(&mut world, hero), [goes(uid), stands(&world, uid)]);
    approach(&mut world, uid, there(1421.0), 2.0);
    assert_eq!(opcodes(&frames(&mut world, hero)), [0xB021]);
}
