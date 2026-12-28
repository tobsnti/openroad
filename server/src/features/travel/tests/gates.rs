//! The gates one walks through, by the mouth of the cave of Dunhuang: here it
//! lies in Hero's way.

use bytes::Bytes;
use packets::agent::ingame::{NoticeUpdate, TeleportResponse};
use packets::agent::pet::PetActionRequest;
use packets::agent::prelude::{GameReset, MovementRequest};
use packets::Packet;

use crate::features::testing::transport::{add_transport, transport_is_out};
use crate::features::testing::{
    arrive, character, frames, horse_row, opcodes, send, shard, steps, wire, HORSE, REGION,
};
use crate::ground::Ground;
use crate::mount::Mount;
use crate::refdata::RefData;
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

/// The user's gates out of the cave and into it (`teleportdata.txt:10-11`).
const GATES: &str =
    "1\t10\tGATE_DUNGEON_DH_OUT\t0\tSN_ZONE_25022\t-32767\t1011\t0\t-862\t90\t0\t0\t1\n\
     1\t11\tGATE_DUNGEON_DH_IN\t0\tSN_ZONE_25022\t27027\t1814\t452\t1834\t150\t0\t0\t1\n";

/// The user's link into the cave, from level 50 on (`teleportlink.txt:12`).
const LINK: &str = "1\t11\t10\t0\t0\t0\t0\t1\t50\t999\t2\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\n";

/// Hero at `level`, 60 units west of the middle of the gate, which is 40 wide.
fn before_the_gate(level: u8) -> (World, SessionId, u32) {
    let mut hero = character("Hero", 909.0, 1419.0);
    hero.level = level;
    let gate = character("", 969.0, 1419.0).position;
    let mut refdata = RefData::default();
    refdata.add_characters(&horse_row()).unwrap();
    add_transport(&mut refdata, "99");
    refdata.add_teleports([GATES, LINK, ""]).unwrap();
    let land = Ground::flat(REGION, 0.0, Vec::new());
    let floor = land.with_floor(gate, 0.0, 0);
    refdata.ground = floor.with_zone("gate_dungeon_dh_in");
    let (world, cast) = shard(refdata, |_| {}, vec![hero]);
    (world, cast[0].0, cast[0].1)
}

/// To the other side of the gate: 120 units, two and a half seconds on foot.
const ACROSS: MovementRequest = MovementRequest::ToLocation {
    region: REGION,
    x: 1029,
    y: 0,
    z: 1419,
};

/// What the client of `session` is sent in the three seconds after `request`.
fn told(world: &mut World, session: SessionId, request: impl Into<Packet>) -> Vec<(u16, Vec<u8>)> {
    send(world, session, request);
    steps(world, 3 * STEPS_PER_SECOND);
    frames(world, session)
}

/// Who walks into the gate leaves for the cave at once, as with a teleporter.
/// But as its client asked for nothing, no 0xB05A answers it.
#[test]
fn who_walks_into_a_gate_comes_out_behind_it() {
    let (mut world, s, _) = before_the_gate(50);
    let left = told(&mut world, s, ACROSS);
    assert_eq!(opcodes(&left), [0xB021, 0x30D2, 0x34B5]);
    assert_eq!(left[2], wire(GameReset { region: 0x8001 }));
    let hero = arrive(&mut world, s);
    let at = world.player(hero).unwrap().character.position;
    assert_eq!(at.region, 0x8001);
}

/// Who is below the gate's level is told so once, and walks on.
#[test]
fn a_gate_refuses_who_is_below_its_level() {
    let (mut world, s, hero) = before_the_gate(49);
    let refused = wire(TeleportResponse::Status { code: 0x1C15 });
    assert_eq!(told(&mut world, s, ACROSS)[1..], [refused]);
    let at = world.player(hero).unwrap().character.position;
    assert_eq!((at.region, at.x), (REGION, 1029.0));
}

/// So is who has a transport out, even if it does not ride on it.
#[test]
fn a_gate_refuses_who_has_a_transport() {
    let (mut world, s, hero) = before_the_gate(50);
    transport_is_out(&mut world, (s, hero), vec![]);
    frames(&mut world, s);
    let (code, tail) = (0x0C04, Bytes::new());
    let refused = wire(NoticeUpdate::Raw { code, tail });
    assert!(told(&mut world, s, ACROSS).contains(&refused));
    let at = world.player(hero).unwrap().character.position;
    assert_eq!((at.region, at.x), (REGION, 1029.0));
}

/// So is who rides, whatever its level.
#[test]
fn a_gate_refuses_a_rider() {
    let (mut world, s, hero) = before_the_gate(50);
    let horse = Mount {
        uid: world.next_uid(),
        ref_id: HORSE,
        hp: 983,
    };
    world.set_mount(hero, Some(horse));
    let across = PetActionRequest::Movement {
        pet_unique_id: horse.uid,
        region: REGION,
        x: 1029,
        y: 0,
        z: 1419,
    };
    let (code, tail) = (0x0C04, Bytes::new());
    let refused = wire(NoticeUpdate::Raw { code, tail });
    assert_eq!(told(&mut world, s, across)[1..], [refused]);
    let at = world.player(hero).unwrap().character.position;
    assert_eq!((at.region, at.x), (REGION, 1029.0));
}
