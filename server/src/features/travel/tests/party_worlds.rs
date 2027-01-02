//! The worlds of parties: who opens a copy, who follows, how often, and who has to go.

use packets::agent::ingame::TeleportRequest;
use packets::agent::party::PartyLeave;

use super::super::copies::{close, open};
use super::super::party_worlds::Entries;
use crate::features::testing::client::erase;
use crate::features::testing::{
    arrive, character, enter, found_party, frames, on_store, opcodes, row, send, shard, steps,
    teleport,
};
use crate::gameworld::{Entry, GameWorld};
use crate::layer::Layer;
use crate::refdata::RefData;
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

/// The gate, and the points of the first two tombs, in worlds 57 and 58.
const GATE: u32 = 27744;
const FIRST: u32 = 165;
const SECOND: u32 = 166;

const MINUTE: u32 = 60_000;

/// The gate stands where the characters do, and the one that leads out of the first tomb
/// further off. Each tomb has one copy, and lets everybody in twice a day. Its point has another
/// name than in the user's data: by that name the quests would bar it.
fn tombs() -> RefData {
    let point = |id, owner, name, x, world| {
        let named = [(0, "1"), (1, id), (2, name), (3, owner), (4, "SN_ZONE")];
        let placed = [(5, "25000"), (6, x), (8, "1419"), (9, "150"), (12, world)];
        row(13, &[named, placed].concat())
    };
    let points = [
        point("164", "27744", "GATE_TOMB_GATE_IN", "969", "1"),
        point("165", "27745", "GATE_OUT_1", "1200", "57"),
        point("166", "27746", "GATE_OUT_2", "1200", "58"),
    ];
    let links = ["165", "166"].map(|to| row(22, &[(0, "1"), (1, "164"), (2, to), (7, "2")]));
    let building = |id, name, x| {
        let named = [(0, "1"), (1, id), (2, name)];
        let placed = [(41, "25000"), (43, x), (45, "1419")];
        row(58, &[named, placed].concat())
    };
    let buildings = [
        building("27744", "STORE_TOMB_GATE_IN", "969"),
        building("27745", "STORE_TOMB_GATE_OUT_1", "1200"),
    ];
    let mut refdata = RefData::default();
    let tables = [
        &points.join("\n")[..],
        &links.join("\n"),
        &buildings.join("\n"),
    ];
    refdata.add_teleports(tables).unwrap();
    let tomb = GameWorld {
        copies: 1,
        players: 8,
        lasts: 120 * MINUTE,
        lasts_empty: 5 * MINUTE,
        entry: Entry {
            in_party: true,
            no_other_copy: true,
            most_a_day: Some(2),
            ..Entry::default()
        },
        ..GameWorld::default()
    };
    refdata.worlds.insert(57, tomb.clone());
    refdata.worlds.insert(58, tomb);
    refdata
}

/// Hero and Ada at the gate.
fn two() -> (World, [SessionId; 2]) {
    let cast = ["Hero", "Ada"].map(|name| character(name, 969.0, 1419.0));
    let (world, who) = shard(tombs(), |_| {}, cast.to_vec());
    (world, [who[0].0, who[1].0])
}

/// The two are in a party that Hero leads.
fn party(world: &mut World, two: [SessionId; 2]) {
    let two = two.map(|session| (session, world.uid(session).unwrap()));
    found_party(world, &two, 7);
}

/// The character of `session` asks the gate for the way to the point `to`, and goes it. The
/// layer that it arrives in, or the code for why it stays.
fn go(world: &mut World, session: SessionId, to: u32) -> Result<Layer, u16> {
    let gate = world.gates().find(|(_, gate)| gate.ref_id == GATE);
    let gate = gate.unwrap().0;
    frames(world, session);
    let way = TeleportRequest {
        npc_unique_id: gate,
        kind: 2,
        destination_id: Some(to),
        extra: None,
    };
    send(world, session, way);
    let mut answers = frames(world, session);
    answers.retain(|(opcode, _)| *opcode == 0xB05A);
    let answers: Vec<&[u8]> = answers.iter().map(|(_, body)| &body[..]).collect();
    match answers[..] {
        [[2, 1, 0], [2, low, high]] => Err(u16::from_le_bytes([*low, *high])),
        [[2, 1, 0], [1]] => {
            let uid = arrive(world, session);
            Ok(world.player(uid).unwrap().character.position.layer)
        }
        _ => panic!("{answers:?}"),
    }
}

/// The character of `session` is back at the gate.
fn come_out(world: &mut World, session: SessionId) {
    teleport(world, session, 969.0, 1419.0);
}

/// The time of the copy `layer`, which nobody is in, is up.
fn ends(world: &mut World, layer: Layer) {
    close(world, layer);
    steps(world, STEPS_PER_SECOND);
}

/// Witness for the codes and the notice: `[F OpenVSRO, e404152d5]` alone; no capture.
#[test]
fn whoever_leads_the_party_opens_a_tomb_and_the_others_follow() {
    let (mut world, [h, a]) = two();
    assert_eq!(go(&mut world, h, FIRST), Err(0x1C2A));
    party(&mut world, [h, a]);
    assert_eq!(go(&mut world, a, FIRST), Err(0x1C28));
    let copy = open(&mut world, 57, MINUTE, MINUTE).unwrap();
    assert_eq!(
        go(&mut world, h, FIRST),
        Err(0x1C29),
        "the only copy is another's"
    );
    ends(&mut world, copy);

    frames(&mut world, a);
    assert_eq!(go(&mut world, h, FIRST), Ok(copy));
    let mut told = frames(&mut world, a);
    told.retain(|(opcode, _)| *opcode == 0x300C);
    assert_eq!(told, [(0x300C, vec![0x1B, 0x0C, 57, 0])]);
    assert_eq!(go(&mut world, a, SECOND), Err(0x1C28), "he is in the first");
    assert_eq!(go(&mut world, a, FIRST), Ok(copy));
    let inside = world.gates();
    let inside = inside.filter(|(_, gate)| gate.position.layer == copy);
    let inside: Vec<u32> = inside.map(|(_, gate)| gate.ref_id).collect();
    assert_eq!(inside, [27745], "the gate that leads out");
}

/// Each way back into the copy that is open is for nothing, and each tomb counts on its own.
#[test]
fn a_third_time_on_one_day_is_too_often() {
    let (mut world, [h, a]) = two();
    party(&mut world, [h, a]);
    let [first, second] = [57, 58].map(|of| Layer::copy(of, 1));
    for _ in 0..2 {
        for _ in 0..3 {
            assert_eq!(go(&mut world, h, FIRST), Ok(first));
            come_out(&mut world, h);
        }
        assert_eq!(go(&mut world, h, SECOND), Err(0x1C31), "the first is open");
        ends(&mut world, first);
    }
    assert_eq!(go(&mut world, h, FIRST), Err(0x1C27));
    assert_eq!(go(&mut world, h, SECOND), Ok(second));
    come_out(&mut world, h);
    ends(&mut world, second);

    let uid = world.uid(h).unwrap();
    let id = world.player(uid).unwrap().character.id;
    let entries = &mut world.state_mut::<Entries>().0;
    entries.get_mut((id, 57)).unwrap().day -= 1;
    assert_eq!(go(&mut world, h, FIRST), Ok(first), "the next day");
}

/// Ada leaves, and with that the party of two is over. Neither has a way back into the copy.
#[test]
fn without_a_party_everybody_goes_home() {
    let (mut world, [h, a]) = two();
    party(&mut world, [h, a]);
    for session in [h, a] {
        go(&mut world, session, FIRST).unwrap();
        frames(&mut world, session);
    }
    send(&mut world, a, PartyLeave);
    steps(&mut world, STEPS_PER_SECOND);
    for session in [h, a] {
        assert!(opcodes(&frames(&mut world, session)).contains(&0x34B5));
        let uid = arrive(&mut world, session);
        let at = world.player(uid).unwrap().character.position;
        assert_eq!(at.layer, Layer::SHARED);
        assert_eq!(go(&mut world, session, FIRST), Err(0x1C2A));
    }
    party(&mut world, [h, a]);
    assert_eq!(
        go(&mut world, h, FIRST),
        Err(0x1C29),
        "their old one is still open"
    );
}

/// Once Hero is erased, the store would refuse a row that is left.
#[test]
fn how_often_one_went_in_outlives_the_server() {
    let (mut world, [h, a]) = two();
    party(&mut world, [h, a]);
    go(&mut world, h, FIRST).unwrap();
    let mut world = on_store(world.take_store(), tombs(), |_| {});
    let [(h, _), (a, _)] = ["Hero", "Ada"].map(|name| enter(&mut world, name));
    party(&mut world, [h, a]);
    go(&mut world, h, FIRST).unwrap();
    come_out(&mut world, h);
    ends(&mut world, Layer::copy(57, 1));
    assert_eq!(go(&mut world, h, FIRST), Err(0x1C27));
    let uid = world.uid(h).unwrap();
    erase(&mut world, h, uid);
}
