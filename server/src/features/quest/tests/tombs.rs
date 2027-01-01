//! The gate to the Pharaoh's tombs.

use packets::agent::ingame::{TeleportRequest, TeleportResponse};
use packets::agent::prelude::SelectEntityRequest;

use super::{ask, hero_among, with_givers};
use crate::features::quest::journal::{Finished, Journal, Journals};
use crate::features::testing::{row, wire};
use crate::quests::tests::given_named;
use crate::world::{SessionId, World};

const FOR_TWO: &str = "QNO_SD_MA_021";
const FOR_ALL: &str = "QNO_SD_HW_008";

/// The points of the three tombs.
const TOMBS: [&str; 3] = ["165", "166", "167"];

/// A hero of `level` that finished the quest `did`, if any, by the gate that is handed back.
fn at_the_gate(level: u8, did: Option<&str>) -> (World, SessionId, u32) {
    let point = |id: &str, owner: &str, name: &str| {
        let named = [(0, "1"), (1, id), (2, name), (3, owner), (4, "SN_ZONE")];
        let placed = [(5, "25000"), (6, "350"), (8, "1400"), (9, "150"), (12, "1")];
        row(13, &[named, placed].concat())
    };
    let points = [
        point("164", "27744", "GATE_TOMB_GATE_IN"),
        point("165", "27745", "GATE_TOMB_GATE_OUT_1"),
        point("166", "27746", "GATE_TOMB_GATE_OUT_2"),
        point("167", "27747", "GATE_TOMB_GATE_OUT_3"),
    ];
    let links = TOMBS.map(|to| row(22, &[(0, "1"), (1, "164"), (2, to), (7, "2")]));
    let named = [(0, "1"), (1, "27744"), (2, "STORE_TOMB_GATE_IN")];
    let placed = [(41, "25000"), (43, "350"), (45, "1400")];
    let gate = row(58, &[named, placed].concat());
    let mut refdata = with_givers(given_named(FOR_TWO, FOR_ALL));
    let tables = [&points.join("\n")[..], &links.join("\n"), &gate];
    refdata.add_teleports(tables).unwrap();

    let (mut world, s, uid) = hero_among(refdata, level);
    let mut quests = world.refdata().quests().iter();
    let did = did.map(|code| quests.find(|quest| quest.code == code).unwrap().id);
    let done = did.map(|id| (id, Finished { times: 1, day: 0 }));
    let journal = Journal {
        finished: done.into_iter().collect(),
        ..Journal::default()
    };
    let character = world.player(uid).unwrap().character.id;
    world.state_mut::<Journals>().0.insert(character, journal);
    let gate = world.gates().next().unwrap().0;
    (world, s, gate)
}

/// The gate says how many tombs are open, in front of its one service, and takes the hero into
/// these alone.
///
/// Witness: [F OpenVSRO, e404152d5] alone, its server and its client. That the server turns the
/// others down is **ours**.
#[test]
fn a_tomb_is_open_from_a_level_or_a_quest_on() {
    for (level, did, open) in [
        (99, None, 0),
        (100, None, 1),
        (99, Some(FOR_TWO), 2),
        (99, Some(FOR_ALL), 3),
    ] {
        for (tomb, to) in (1..).zip(TOMBS) {
            let (mut world, s, gate) = at_the_gate(level, did);
            let select = SelectEntityRequest { unique_id: gate };
            let answer = [&[1][..], &gate.to_le_bytes(), &[open, 1, 8]].concat();
            assert_eq!(ask(&mut world, s, select.into()), [(0xB045, answer)]);

            let way = TeleportRequest {
                npc_unique_id: gate,
                kind: 2,
                destination_id: Some(to.parse().unwrap()),
                extra: None,
            };
            let code = if tomb <= open { 1 } else { 2 };
            let answers = ask(&mut world, s, way.into());
            let first = wire(TeleportResponse::Status { code });
            assert_eq!(answers[0], first, "{level} {did:?} {tomb}");
        }
    }
}
