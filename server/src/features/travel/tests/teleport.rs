//! A teleport in-process: the character leaves, its client resets and loads
//! it again at the destination under a new unique id.

use bytes::Bytes;
use packets::agent::character_data::{parse_character_info, ItemClass, ItemClassResolver};
use packets::agent::entity_spawn::parse_single_spawn;
use packets::agent::prelude::MovementRequest;
use sro_textdata::characterdata::CharacterData;
use sro_textdata::spawn::SpawnTables;

use crate::features::testing::fight::{arena, armed, attack};
use crate::features::testing::{
    character, frames, model_row, npc, opcodes, send, shard, steps, REGION,
};
use crate::features::travel::api::start_teleport as start;
use crate::refdata::RefData;
use crate::store::{Character, Position};
use crate::world::{Event, Phase, Reason, SessionId, World};

/// The smith at the start point and a warehouse two regions east, by the
/// destination.
const NPCPOS: &str = "2003\t25000\t1000.0\t0.0\t1406.7\r\n\
                      2013\t25002\t120.0\t0.0\t120.0\r\n";

fn hero() -> Character {
    let mut hero = character("Hero", 969.0, 1419.0);
    hero.position.heading = 0x4000;
    hero
}

/// `cast` in a world of [`NPCPOS`].
fn world(cast: Vec<Character>) -> (World, Vec<(SessionId, u32)>) {
    let mut refdata = RefData::default();
    for id in [2003, 2013] {
        refdata
            .add_characters(&model_row(id, [1, 2, 2], [0, 0]))
            .unwrap();
    }
    refdata.add_npcs(NPCPOS).unwrap();
    shard(refdata, |_| {}, cast)
}

/// The server holds no items here, so the reader never asks for a class.
struct NoItems;

impl ItemClassResolver for NoItems {
    fn item_class(&self, _: u32) -> ItemClass {
        ItemClass::Unknown
    }
}

/// Hero teleports two regions east. Its client is sent the empty state board
/// (0x30D2), is told the smith is gone (one despawn group), then 0x34B5 with
/// the region, and nothing else until
/// it reset: a walk in between is not answered. After 0x34B6 comes the
/// record at the destination under a new uid, after 0x3012 the values, the
/// warehouse there and the list of friends; the old uid is gone.
#[test]
fn a_teleport_reloads_the_character_at_the_destination_under_a_new_uid() {
    let (mut world, cast) = world(vec![hero()]);
    let (s, hero) = cast[0];
    let destination = Position {
        region: REGION + 2,
        x: 100.0,
        y: 0.0,
        z: 100.0,
        heading: 0,
    };
    assert!(start(&mut world, hero, destination));
    let left = frames(&mut world, s);
    assert_eq!(opcodes(&left), [0x30D2, 0x3017, 0x3019, 0x3018, 0x34B5]);
    assert_eq!(&left[0].1[..], &[0, 0, 0, 0]);
    assert_eq!(
        (left[1].1[0], &left[2].1[..]),
        (2, &npc(&world, 2003).to_le_bytes()[..])
    );
    assert_eq!(&left[4].1[..], &(REGION + 2).to_le_bytes());
    assert!(matches!(world.phase(s), Some(Phase::Teleporting { uid, .. }) if uid == hero));

    let walk = MovementRequest::ToLocation {
        region: REGION + 2,
        x: 110,
        y: 0,
        z: 100,
    };
    send(&mut world, s, walk);
    assert!(frames(&mut world, s).is_empty());
    let unanswered = Event::Rejected {
        session: s,
        opcode: 0x7021,
        len: 9,
        reason: Reason::NotHandled,
    };
    assert_eq!(world.take_events(), [unanswered]);

    world.receive(s, 0x34B6, Bytes::new());
    let loaded = frames(&mut world, s);
    assert_eq!(opcodes(&loaded), [0x34A5, 0x3013, 0x34A6, 0x3020]);
    let Some(Phase::Joining { uid: again, .. }) = world.phase(s) else {
        panic!("the client loads the world");
    };
    assert_ne!(again, hero);
    assert_eq!(loaded[3].1[..4], again.to_le_bytes());
    let info = parse_character_info(&loaded[1].1, Some(again), &NoItems);
    assert!(info.fully_parsed, "failed at {:?}", info.failed_stage);
    let at = info
        .spawn
        .map(|p| (p.unique_id, p.region, p.x, p.z, p.heading));
    assert_eq!(at, Some((again, REGION + 2, 100.0, 100.0, 0x4000)));

    world.receive(s, 0x3012, Bytes::new());
    let seen = frames(&mut world, s);
    let entered = [0x303D, 0x3017, 0x3019, 0x3018, 0x3305, 0x3153];
    assert_eq!(opcodes(&seen), entered);
    assert_eq!(seen[1].1[0], 1);
    assert_eq!(seen[2].1[4..8], npc(&world, 2013).to_le_bytes());
    assert_eq!(
        world.take_events(),
        [Event::Joined {
            session: s,
            uid: again
        }]
    );
    assert!(world.player(hero).is_none());
    let moved = world.player(again).unwrap().character.position;
    assert_eq!((moved.region, moved.x, moved.z), (REGION + 2, 100.0, 100.0));
}

/// A place given past the region's east edge (2,000 of 1,920) is the place 80
/// units into the next region: so 0x34B5 and the record name it, the client
/// takes the spawn, and a walk it asks for there is answered.
#[test]
fn a_teleport_past_the_regions_edge_lands_in_the_next_region() {
    let (mut world, cast) = world(vec![hero()]);
    let (s, hero) = cast[0];
    let past = Position {
        region: REGION,
        x: 2000.0,
        y: 0.0,
        z: 100.0,
        heading: 0,
    };
    assert!(start(&mut world, hero, past));
    let left = frames(&mut world, s);
    assert_eq!(&left.last().unwrap().1[..], &(REGION + 1).to_le_bytes());

    world.receive(s, 0x34B6, Bytes::new());
    let loaded = frames(&mut world, s);
    let Some(Phase::Joining { uid: again, .. }) = world.phase(s) else {
        panic!("the client loads the world");
    };
    let info = parse_character_info(&loaded[1].1, Some(again), &NoItems);
    let at = info.spawn.map(|p| (p.region, p.x, p.z));
    assert_eq!(at, Some((REGION + 1, 80.0, 100.0)));

    world.receive(s, 0x3012, Bytes::new());
    frames(&mut world, s);
    let walk = MovementRequest::ToLocation {
        region: REGION + 1,
        x: 120,
        y: 0,
        z: 100,
    };
    send(&mut world, s, walk);
    assert!(opcodes(&frames(&mut world, s)).contains(&0xB021));
}

/// Hero runs at a Mangnyang 400 units away when it leaves, and its client
/// takes a second to reset: Hero is not carried off on the way to its target,
/// and its client is told nothing more of the attack.
#[test]
fn an_attacker_that_teleports_arrives_at_its_destination() {
    let refdata = arena("1933\t25000\t969.0\t0.0\t1019.0\r\n");
    let (mut world, cast) = shard(refdata, |_| {}, vec![armed(hero())]);
    let (s, hero) = cast[0];
    let mob = world.monsters().next().expect("it is placed").0;
    send(&mut world, s, attack(mob));
    steps(&mut world, 1);
    let destination = Position {
        region: REGION + 2,
        x: 100.0,
        y: 0.0,
        z: 100.0,
        heading: 0,
    };
    assert!(start(&mut world, hero, destination));
    frames(&mut world, s);
    steps(&mut world, 30);
    assert_eq!(frames(&mut world, s), []);
    world.receive(s, 0x34B6, Bytes::new());
    let Some(Phase::Joining { uid, .. }) = world.phase(s) else {
        panic!("the client loads the world");
    };
    let at = world.player(uid).unwrap().character.position;
    assert_eq!((at.region, at.x, at.z), (REGION + 2, 100.0, 100.0));
}

/// Bystander stands next to Hero. When Hero teleports within the region, the
/// Bystander's client is told Hero's old uid is gone (0x3016), and after
/// Hero's 0x3012 it is shown Hero under the new uid (0x3015).
#[test]
fn a_bystander_sees_the_old_uid_go_and_the_new_one_come() {
    let cast = vec![hero(), character("Bystander", 979.0, 1419.0)];
    let (mut world, cast) = world(cast);
    let [(s, hero), (b, _)] = cast[..] else {
        panic!("two characters");
    };
    let destination = Position {
        region: REGION,
        x: 969.0,
        y: 0.0,
        z: 1000.0,
        heading: 0,
    };
    assert!(start(&mut world, hero, destination));
    assert_eq!(
        frames(&mut world, b),
        [(0x3016, hero.to_le_bytes().to_vec())]
    );
    world.receive(s, 0x34B6, Bytes::new());
    world.receive(s, 0x3012, Bytes::new());
    let Some(Phase::Game { uid: again, .. }) = world.phase(s) else {
        panic!("Hero is in the game again");
    };
    let shown = frames(&mut world, b);
    assert_eq!(opcodes(&shown), [0x3015]);
    let characters = CharacterData::parse_shard(&model_row(1907, [1, 1, 0], [16, 50])).unwrap();
    let tables = SpawnTables {
        characters: Some(&characters),
        ..SpawnTables::default()
    };
    let (entity, _) = parse_single_spawn(&shown[0].1, &tables).unwrap();
    assert_eq!(entity.unique_id, again);
}
