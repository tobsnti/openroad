//! The Dimension Holes: what one opens, and who may open it.

use packets::agent::ingame::TeleportRequest;

use super::super::copies::{close, open};
use crate::features::testing::client::refusal;
use crate::features::testing::{arrive, character, frames, row, send, shard, steps, REGION};
use crate::gameworld::GameWorld;
use crate::ground::Ground;
use crate::layer::Layer;
use crate::placed::{Gate, Opened};
use crate::refdata::RefData;
use crate::store::{Character, Item, Position};
use crate::tick::STEPS_PER_SECOND;
use crate::walk::distance;
use crate::world::{SessionId, World};

/// `ITEM_ETC_TELEPORT_HOLE_TOGUI_35_50_LEVEL_1` of the user's itemdata, and the gate that it
/// names.
const HOLE: u32 = 35883;
const GATE: u32 = 19556;

/// Where Hero has it.
const SLOT: u8 = 13;

const HOUR: u32 = 60 * 60 * 1000;

/// Where one comes into world 63.
fn inside() -> Position {
    Position::at(32484, 1063.5, -693.9, 1125.0)
}

/// The hole and world 63, into which it leads, as the user's data has them, but with a single
/// copy.
fn refdata() -> RefData {
    let (name, gate) = ("INS_GOD_TOGUI_35_50_LEVEL_1", "INS_QUEST_TELEPORT");
    let kind = [(9, "3"), (10, "3"), (11, "12"), (12, "7")];
    let says = [
        (121, name),
        (122, "35"),
        (124, "50"),
        (130, "1"),
        (133, gate),
    ];
    let hole = [&[(1, "35883")][..], &kind, &says].concat();
    let building = [(0, "1"), (1, "19556"), (2, gate), (5, "SN_GATE")];
    let world = GameWorld {
        name: name.into(),
        copies: 1,
        players: 4,
        lasts: 2 * HOUR,
        lasts_empty: HOUR / 6,
        start: Some(inside()),
        ..GameWorld::default()
    };
    let mut refdata = RefData::default();
    refdata.add_items(&row(161, &hole)).unwrap();
    let buildings = row(58, &building);
    refdata.add_teleports(["", "", &buildings]).unwrap();
    refdata.worlds.insert(63, world);
    refdata.ground = Ground::flat(REGION, 0.0, vec![]);
    refdata
}

/// Hero, who is of this level and has a hole.
fn entered(refdata: RefData, level: u8) -> (World, SessionId, u32) {
    let hero = Character {
        level,
        bag: vec![Item::one(SLOT, HOLE)],
        ..character("Hero", 969.0, 1419.0)
    };
    let (world, cast) = shard(refdata, |_| {}, vec![hero]);
    let (session, uid) = cast[0];
    (world, session, uid)
}

fn his(world: &World, uid: u32) -> &Character {
    &world.player(uid).unwrap().character
}

/// What his client is sent when he uses the hole. Behind the slot are its TypeIDs in a word.
/// Witness: `[V PK2]` alone, the TypeIDs of the user's itemdata; no capture.
fn use_hole(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    frames(world, session);
    world.receive(session, 0x704C, vec![SLOT, 0x6C, 0x3E].into());
    frames(world, session)
}

/// The gates that somebody opened.
fn opened(world: &World) -> Vec<(u32, &Gate)> {
    let gates = world.gates();
    gates.filter(|(_, gate)| gate.opened.is_some()).collect()
}

/// The gate stands 50 units from Hero and takes him into the copy. When that closes, he is
/// back where he was, and the gate is gone.
#[test]
fn a_hole_opens_a_copy_and_a_gate_into_it() {
    let (mut world, s, uid) = entered(refdata(), 35);
    let before = his(&world, uid).position;
    use_hole(&mut world, s);
    assert!(his(&world, uid).bag.is_empty());
    let copy = Layer::copy(63, 1);
    let [(through, gate)] = opened(&world)[..] else {
        panic!("one hole opens one gate");
    };
    let leads = Opened {
        by: "Hero".into(),
        item: HOLE,
        unknown: 1,
        to: inside().in_layer(copy),
    };
    assert_eq!((gate.ref_id, gate.opened.as_ref()), (GATE, Some(&leads)));
    assert!((distance(before, gate.position) - 50.0).abs() < 0.1);

    let request = TeleportRequest {
        npc_unique_id: through,
        kind: 3,
        destination_id: None,
        extra: Some(0),
    };
    send(&mut world, s, request);
    let uid = arrive(&mut world, s);
    let at = his(&world, uid).position;
    assert_eq!((at.region, at.layer), (inside().region, copy));

    close(&mut world, copy);
    steps(&mut world, STEPS_PER_SECOND);
    let uid = arrive(&mut world, s);
    assert_eq!(his(&world, uid).position, before);
    steps(&mut world, STEPS_PER_SECOND);
    assert!(opened(&world).is_empty());
}

/// What is in the way is told in this order, and Hero keeps the hole
/// [F OpenVSRO, e404152d5].
#[test]
fn a_hole_that_does_not_open_stays_in_the_bag() {
    let told = |refdata: RefData, level: u8| {
        let (mut world, s, uid) = entered(refdata, level);
        open(&mut world, 63, HOUR, HOUR);
        let told = use_hole(&mut world, s);
        assert_eq!(his(&world, uid).bag.len(), 1);
        assert!(opened(&world).is_empty());
        told
    };
    let refused = |code| vec![(0xB04C, refusal(code))];
    let nowhere = || {
        let mut refdata = refdata();
        refdata.worlds.clear();
        refdata
    };
    let mut battlefield = nowhere();
    let region = format!("{REGION}\t0\t0\tx\tx\t1\t1\t-1\n");
    battlefield.add_regions(&region).unwrap();
    assert_eq!(told(battlefield, 34), refused(0x184B));
    assert_eq!(told(nowhere(), 34), refused(0x183E));
    assert_eq!(told(refdata(), 34), refused(0x1851));
    assert_eq!(told(refdata(), 51), refused(0x1851));
    assert_eq!(told(refdata(), 50), refused(0x1852));
}
