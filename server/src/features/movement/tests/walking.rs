//! Walking in-process: a character asks to go somewhere and the world moves it
//! there at its run speed.

use packets::agent::ingame::{MovementAngleRequest, MovementSource, MovementStopRequest};
use packets::agent::prelude::{MovementRequest, MovementResponse};
use packets::Packet;

use super::{entered, hero};
use crate::features::testing::{
    character, empty_shard, frames, loading, opcodes, send, shard, steps, wire, REGION,
};
use crate::ground::Ground;
use crate::refdata::RefData;
use crate::store::Position;
use crate::tick::STEPS_PER_SECOND;
use crate::world::{Event, Reason, SessionId, World};

fn game() -> (World, SessionId, u32) {
    entered(RefData::default())
}

/// A walk to (`x`, 1419) of `region`: along the line Hero stands on.
fn to(region: u16, x: i32) -> MovementRequest {
    MovementRequest::ToLocation {
        region,
        x,
        y: 0,
        z: 1419,
    }
}

fn x_of(world: &World, uid: u32) -> f32 {
    world.player(uid).unwrap().character.position.x
}

/// 150 units at 50 units a second take three seconds.
#[test]
fn a_character_walks_to_its_destination_at_its_run_speed() {
    let (mut world, s, uid) = game();
    send(&mut world, s, to(REGION, 1119));
    let answer = MovementResponse {
        unique_id: uid,
        has_destination: true,
        region: REGION,
        x: 1119,
        y: 0,
        z: 1419,
        ..Default::default()
    };
    assert_eq!(frames(&mut world, s), [wire(answer)]);
    steps(&mut world, 3 * STEPS_PER_SECOND - 1);
    let left = 1119.0 - x_of(&world, uid);
    let step = 50.0 / STEPS_PER_SECOND as f32;
    assert!(
        left > 0.0 && left <= step + 1e-3,
        "one step short, {left} left"
    );
    steps(&mut world, 1);
    assert_eq!(x_of(&world, uid), 1119.0);
    assert_eq!(world.player(uid).unwrap().walk, None);
}

/// On its way to a place Hero is sent north. He is told so once and goes 3,000
/// units in a minute, however he turns on the way.
#[test]
fn a_character_goes_on_in_a_direction() {
    let (mut world, s, unique_id) = game();
    send(&mut world, s, to(REGION, 1119));
    frames(&mut world, s);
    let north = 0x4000;
    send(&mut world, s, MovementRequest::ToAngle { angle: north });
    let source = MovementSource {
        region: REGION,
        x: 969.0,
        y: 0.0,
        z: 1419.0,
    };
    let answer = MovementResponse {
        unique_id,
        angle: north,
        moving: true,
        source: Some(source),
        ..Default::default()
    };
    assert_eq!(frames(&mut world, s), [wire(answer)]);
    send(&mut world, s, MovementAngleRequest { angle: 0x8000 });
    steps(&mut world, 60 * STEPS_PER_SECOND);
    assert_eq!(frames(&mut world, s), []);
    let at = world.player(unique_id).unwrap().character.position;
    // Two rows of regions further north, 1419 + 3000 - 2 * 1920.
    assert_eq!(
        (at.region, at.x, at.heading),
        (REGION + 0x200, 969.0, north)
    );
    assert!((at.z - 579.0).abs() < 0.1, "{at:?}");
}

/// The client stops who goes in a direction, but not who goes to a place, even to
/// one at the end of a leg.
#[test]
fn who_goes_in_a_direction_stops_at_once() {
    let (mut world, s, uid) = game();
    let mut told = |packet: Packet| {
        send(&mut world, s, packet);
        steps(&mut world, 1);
        opcodes(&frames(&mut world, s))
    };
    let east = || MovementRequest::ToAngle { angle: 0 };
    let stop = || MovementStopRequest { angle: 0 };
    assert_eq!(told(east().into()), [0xB021]);
    assert_eq!(told(stop().into()), [0xB023]);
    assert!(told(stop().into()).is_empty());
    assert_eq!(told(east().into()), [0xB021]);
    assert_eq!(told(to(REGION + 1, 969).into()), [0xB021]);
    assert!(told(stop().into()).is_empty());
    assert!(world.player(uid).unwrap().walk.is_some());
}

/// North of the last row of regions there is no land.
#[test]
fn nobody_goes_in_a_direction_beyond_the_land() {
    let mut hero = hero();
    hero.position.region = 0x7FA8;
    let (mut world, cast) = shard(RefData::default(), |_| {}, vec![hero]);
    let (s, uid) = cast[0];
    send(&mut world, s, MovementRequest::ToAngle { angle: 0x4000 });
    assert_eq!(frames(&mut world, s), []);
    assert_eq!(world.player(uid).unwrap().walk, None);
}

#[test]
fn a_turn_on_the_spot_is_shown_to_its_client_and_to_the_others() {
    let both = vec![hero(), character("Other", 979.0, 1419.0)];
    let (mut world, cast) = shard(RefData::default(), |_| {}, both);
    let [(s, uid), (other, _)] = cast[..] else {
        panic!("two characters");
    };
    send(&mut world, s, MovementAngleRequest { angle: 0x8000 });
    let turned = [(0xB024, [&uid.to_le_bytes()[..], &[0x00, 0x80]].concat())];
    assert_eq!(frames(&mut world, s), turned);
    assert_eq!(frames(&mut world, other), turned);
    let at = world.player(uid).unwrap().character.position;
    assert_eq!((at.x, at.heading), (969.0, 0x8000));
}

#[test]
fn who_walks_to_a_place_does_not_turn_on_the_spot() {
    let (mut world, s, uid) = game();
    send(&mut world, s, to(REGION, 1119));
    frames(&mut world, s);
    send(&mut world, s, MovementAngleRequest { angle: 0x8000 });
    assert_eq!(frames(&mut world, s), []);
    steps(&mut world, 3 * STEPS_PER_SECOND);
    let at = world.player(uid).unwrap().character.position;
    assert_eq!((at.x, at.heading), (1119.0, 0));
}

/// The region east of 25000 is 25001: sector x 169 instead of 168.
#[test]
fn a_walk_across_the_region_border_ends_in_the_next_region() {
    let (mut world, s, uid) = game();
    send(&mut world, s, to(REGION + 1, 19));
    assert_eq!(opcodes(&frames(&mut world, s)), [0xB021]);
    // 1920 - 969 + 19 = 970 units at 50 units a second.
    steps(&mut world, (970 * STEPS_PER_SECOND).div_ceil(50));
    let player = world.player(uid).unwrap();
    let at = player.character.position;
    assert_eq!((at.region, at.x, at.z), (REGION + 1, 19.0, 1419.0));
    assert_eq!(player.walk, None);
}

/// A place 19 units beyond the east border of a region is in the next one, and
/// Hero is told it there.
#[test]
fn a_place_is_told_in_the_region_it_is_in() {
    let (mut world, s, unique_id) = game();
    send(&mut world, s, to(REGION, 1939));
    let answer = MovementResponse {
        unique_id,
        has_destination: true,
        region: REGION + 1,
        x: 19,
        y: 0,
        z: 1419,
        ..Default::default()
    };
    assert_eq!(frames(&mut world, s), [wire(answer)]);
}

/// A refused move gets no answer, as in the original.
#[test]
fn a_place_two_regions_away_or_in_a_dungeon_is_refused_without_an_answer() {
    let (mut world, s, uid) = game();
    send(&mut world, s, to(REGION + 2, 19));
    send(&mut world, s, to(REGION + 1, 1939));
    send(&mut world, s, to(0x8001, 100));
    assert_eq!(frames(&mut world, s), []);
    assert_eq!(world.take_events(), []);
    assert_eq!(world.player(uid).unwrap().walk, None);
}

/// In a dungeon a walk leads from room to room, but not to where no room is and
/// not out of the dungeon.
#[test]
fn a_walk_in_a_dungeon_stays_in_its_rooms() {
    let mut hero = hero();
    let room = |x| Position {
        region: 0x8001,
        x,
        ..hero.position
    };
    let mut refdata = RefData::default();
    refdata.ground = Ground::default()
        .with_floor(room(-100.0), 40.0, 8)
        .with_floor(room(-140.0), 42.0, 8);
    hero.position = room(-100.0);
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero]);
    let (s, unique_id) = cast[0];
    send(&mut world, s, to(0x8001, -140));
    let answer = MovementResponse {
        unique_id,
        has_destination: true,
        region: 0x8001,
        x: -140,
        y: 0,
        z: 1419,
        ..Default::default()
    };
    assert_eq!(frames(&mut world, s), [wire(answer)]);
    steps(&mut world, STEPS_PER_SECOND);
    let at = world.player(unique_id).unwrap().character.position;
    assert_eq!((at.region, at.x, at.y), (0x8001, -140.0, 42.0));
    send(&mut world, s, to(0x8001, -200));
    steps(&mut world, STEPS_PER_SECOND);
    assert_eq!(opcodes(&frames(&mut world, s)), [0xB021, 0xB023]);
    let left = x_of(&world, unique_id) + 160.0;
    assert!((0.0..0.5).contains(&left), "{left}");
    send(&mut world, s, to(REGION, -140));
    assert_eq!(frames(&mut world, s), []);
}

/// On its way, a character goes on when it is asked to a place 5 units beside
/// the one it is bound for. Once it stands, it goes there.
#[test]
fn a_place_beside_the_one_it_is_bound_for_changes_nothing() {
    let (mut world, s, uid) = game();
    send(&mut world, s, to(REGION, 1119));
    frames(&mut world, s);
    send(&mut world, s, to(REGION, 1124));
    steps(&mut world, 3 * STEPS_PER_SECOND);
    assert_eq!(frames(&mut world, s), []);
    assert_eq!(x_of(&world, uid), 1119.0);
    send(&mut world, s, to(REGION, 1124));
    assert_eq!(opcodes(&frames(&mut world, s)), [0xB021]);
}

#[test]
fn a_move_before_the_game_is_not_handled() {
    let mut world = empty_shard(RefData::default(), |_| {}, vec![hero()]);
    let s = loading(&mut world, "Hero");
    frames(&mut world, s);
    world.take_events();
    send(&mut world, s, to(REGION, 1119));
    assert_eq!(frames(&mut world, s), []);
    let rejected = Event::Rejected {
        session: s,
        opcode: 0x7021,
        len: 9,
        reason: Reason::NotHandled,
    };
    assert_eq!(world.take_events(), [rejected]);
}
