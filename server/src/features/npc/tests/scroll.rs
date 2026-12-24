//! The return scroll in-process (studio decision 0028 E7): used from the bag,
//! it works for its `Param1` and then takes its user to the return point.

use bytes::Bytes;
use packets::agent::ingame::{LogoutRequest, TeleportRequest, LOGOUT_MODE_EXIT};
use packets::agent::prelude::ItemUseRequest;
use packets::Packet;

use crate::features::testing::{character, frames, model_row, send, shard, steps};
use crate::refdata::RefData;
use crate::store::{Character, Item, Position};
use crate::world::{Event, Reason, SessionId, World};

/// Jangan's and Donwhang's gates and the soldier EM1
/// (`teleportdata.txt:1,2,36`).
const TELEPORTERS: &str = "1\t1\tGATE_CH\t2094\tSN_ZONE_22001\t25000\t969\t0\t1369\t150\t1\t0\t1\n\
     1\t2\tGATE_WC\t2095\tSN_ZONE_22002\t26265\t957\t-80\t1508\t200\t1\t0\t1\n\
     1\t42\tGATE_NPC_CH_SOLDIER_EM1\t2031\tSN_ZONE_13002\t25000\t976\t-6\t1834\t60\t0\t0\t1\n";

/// Where the user's data puts the soldier EM1 (`npcpos.txt:7`).
const NPCPOS: &str = "2031\t25000\t1009.54\t0.0\t1902.64\r\n";

/// The fixture's scroll, `ITEM_ETC_SCROLL_RETURN_NEWBIE_01`
/// (`itemdata_15000.txt:15`): five of them in the bag.
const SCROLL: u32 = 10382;
const SLOT: u8 = 14;

/// The scroll's itemdata row as far as the server reads it: TypeID 3/3/3/1,
/// `Param1` 30000 and `RESURRECT` beside `Param3`.
fn scroll_row() -> String {
    let mut row = vec![String::from("0"); 126];
    (row[0], row[1], row[2]) = ("1".into(), SCROLL.to_string(), "SCROLL".into());
    for (at, tid) in [(9, "3"), (10, "3"), (11, "3"), (12, "1")] {
        row[at] = tid.into();
    }
    (row[118], row[123]) = ("30000".into(), "RESURRECT".into());
    row.join("\t")
}

/// Hero by the soldier EM1 with the scrolls, in the game, its return point
/// Donwhang's gate; what its client was sent so far is dropped.
fn entered() -> (World, SessionId, u32) {
    let mut refdata = RefData::default();
    refdata.add_characters(&model_row(2031, [1, 2, 2], [0, 0]));
    refdata.add_npcs(NPCPOS).unwrap();
    refdata.add_teleports([TELEPORTERS, "", ""]);
    refdata.add_items(&scroll_row());
    let hero = Character {
        position: Position {
            region: 25000,
            x: 976.0,
            y: -6.0,
            z: 1834.0,
            heading: 0x4000,
        },
        return_point: 2095,
        bag: vec![Item {
            slot: SLOT,
            ref_id: SCROLL,
            count: 5,
        }],
        ..character("Hero", 976.0, 1834.0)
    };
    let (world, cast) = shard(refdata, |_| {}, vec![hero]);
    let (s, uid) = cast[0];
    (world, s, uid)
}

/// A body that opens with `uid`.
fn of(uid: u32, rest: &[u8]) -> Vec<u8> {
    [&uid.to_le_bytes()[..], rest].concat()
}

/// Hero uses a scroll, with the type word of the vSRO capture's.
fn use_scroll(world: &mut World, session: SessionId) {
    let request = ItemUseRequest::Simple {
        slot: SLOT,
        type_id: 0x09EC,
    };
    send(world, session, Packet::ItemUseRequest(request));
}

fn opcodes(frames: &[(u16, Vec<u8>)]) -> Vec<u16> {
    frames.iter().map(|f| f.0).collect()
}

/// As at the vSRO server (2026-08-17 14:57:51, `0x30bf.log:292`,
/// `0xb04c.log:25`, `0x305c.log:6`): scroll state 1, the use with the four
/// left, the effect; and 30000 ms (900 steps) later the teleport to the
/// return point, Donwhang's gate, which begins with the state board.
#[test]
fn a_return_scroll_takes_its_user_home_after_its_param1() {
    let (mut world, s, uid) = entered();
    use_scroll(&mut world, s);
    let used = [
        (0x30BF, of(uid, &[11, 1])),
        (0xB04C, vec![1, SLOT, 4, 0, 0xEC, 0x09]),
        (0x305C, of(uid, &SCROLL.to_le_bytes())),
    ];
    assert_eq!(frames(&mut world, s), used);
    steps(&mut world, 899);
    assert!(!opcodes(&frames(&mut world, s)).contains(&0x34B5));
    world.step();
    let left = frames(&mut world, s);
    let ends = (left.first().unwrap(), left.last().unwrap());
    assert_eq!((ends.0 .0, ends.1 .0), (0x30D2, 0x34B5));
    assert_eq!(ends.1 .1, 26265u16.to_le_bytes());
}

/// The user keeps where it stood as the point it returned from, which kind 5
/// of 0x705A goes back to; the original likely keeps it when the scroll is
/// used [U].
#[test]
fn a_used_scroll_keeps_where_its_user_stood() {
    let (mut world, s, uid) = entered();
    let stood = world.player(uid).unwrap().character.position;
    use_scroll(&mut world, s);
    let kept = world.player(uid).unwrap().character.returned_from;
    assert_eq!(
        kept,
        Some(Position {
            heading: 0,
            ..stood
        })
    );
}

/// While the scroll works, a teleporter answers 0x1C14, the original's code
/// for it [V original server], and a second scroll is refused [U].
#[test]
fn a_working_scroll_bars_a_teleporter_and_a_second_scroll() {
    let (mut world, s, _) = entered();
    use_scroll(&mut world, s);
    frames(&mut world, s);
    let soldier = world.npcs().find(|(_, n)| n.ref_id == 2031).unwrap().0;
    let request = TeleportRequest {
        npc_unique_id: soldier,
        kind: 2,
        destination_id: Some(42),
        extra: None,
    };
    send(&mut world, s, Packet::TeleportRequest(request));
    assert_eq!(frames(&mut world, s), [(0xB05A, vec![2, 0x14, 0x1C])]);
    use_scroll(&mut world, s);
    assert_eq!(frames(&mut world, s), [(0xB04C, vec![2, 0x3E, 0x18])]);
}

/// While the scroll works, a logout is refused with 0x0802, the original's
/// code for a character in a teleport [F OpenVSRO, 3fd41c714]; nothing counts
/// down, so a cancel finds no logout.
#[test]
fn a_working_scroll_bars_a_logout() {
    let (mut world, s, _) = entered();
    use_scroll(&mut world, s);
    frames(&mut world, s);
    let request = LogoutRequest {
        mode: LOGOUT_MODE_EXIT,
    };
    send(&mut world, s, Packet::LogoutRequest(request));
    assert_eq!(frames(&mut world, s), [(0xB005, vec![2, 0x02, 0x08])]);
    world.receive(s, 0x7006, Bytes::new());
    assert_eq!(frames(&mut world, s), [(0xB006, vec![2, 0, 0])]);
}

/// The cast gauge's 0x705B stops the scroll: `01` and scroll state 0, no
/// teleport after its time, and the scroll stays used. A second cancel finds
/// nothing working.
#[test]
fn the_cast_gauges_cancel_stops_the_scroll() {
    let (mut world, s, uid) = entered();
    use_scroll(&mut world, s);
    frames(&mut world, s);
    world.receive(s, 0x705B, Bytes::new());
    let stopped = [(0xB05B, vec![1]), (0x30BF, of(uid, &[11, 0]))];
    assert_eq!(frames(&mut world, s), stopped);
    steps(&mut world, 900);
    assert!(frames(&mut world, s).is_empty());
    let bag = &world.player(uid).unwrap().character.bag;
    assert_eq!(bag[0].count, 4);
    world.take_events();
    world.receive(s, 0x705B, Bytes::new());
    let refused = Event::Rejected {
        session: s,
        opcode: 0x705B,
        len: 0,
        reason: Reason::NotHandled,
    };
    assert_eq!(world.take_events(), [refused]);
}

/// A death stops the scroll: no teleport after its time.
#[test]
fn a_death_stops_the_scroll() {
    let (mut world, s, uid) = entered();
    use_scroll(&mut world, s);
    assert!(crate::death::kill(&mut world, uid));
    frames(&mut world, s);
    steps(&mut world, 900);
    assert!(!opcodes(&frames(&mut world, s)).contains(&0x34B5));
}
