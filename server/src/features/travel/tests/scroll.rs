//! The return scroll in-process (studio decision 0028 E7): used from the bag,
//! it works for its `Param1` and then takes its user to the return point.

use bytes::Bytes;
use packets::agent::ingame::{
    CharacterActionRequest, LogoutRequest, TeleportRequest, LOGOUT_MODE_EXIT,
};
use packets::agent::prelude::{ItemUseRequest, MovementRequest};
use packets::Packet;

use crate::features::combat::api::kill;
use crate::features::murder::testing::guilty;
use crate::features::testing::transport::{add_transport, transport_is_out, SUITS};
use crate::features::testing::{
    arrive, character, frames, model_row, opcodes, row, send, shard, steps,
};
use crate::layer::Layer;
use crate::outfit::SUIT_SLOT;
use crate::refdata::RefData;
use crate::store::{Character, Item, Position};
use crate::world::{SessionId, World};

/// Jangan's and Donwhang's gates, the thieves' den and the soldier EM1
/// (`teleportdata.txt:1,2,8,36`).
const TELEPORTERS: &str = "1\t1\tGATE_CH\t2094\tSN_ZONE_22001\t25000\t969\t0\t1369\t150\t1\t0\t1\n\
     1\t2\tGATE_WC\t2095\tSN_ZONE_22002\t26265\t957\t-80\t1508\t200\t1\t0\t1\n\
     1\t8\tGATE_TD\t2197\tSN_ZONE_25022\t24758\t760\t-28\t900\t80\t0\t1\t1\n\
     1\t42\tGATE_NPC_CH_SOLDIER_EM1\t2031\tSN_ZONE_13002\t25000\t976\t-6\t1834\t60\t0\t0\t1\n";

/// Where the user's data puts the soldier EM1 (`npcpos.txt:7`).
const NPCPOS: &str = "2031\t25000\t1009.54\t0.0\t1902.64\r\n";

/// The fixture's scroll, `ITEM_ETC_SCROLL_RETURN_NEWBIE_01`
/// (`itemdata_15000.txt:15`): five of them in the bag.
const SCROLL: u32 = 10382;
const SLOT: u8 = 14;

/// `ITEM_ETC_SCROLL_RETURN_THIEFDEN_01`, one of them beside the others.
const DEN_SCROLL: u32 = 2128;
const DEN_SLOT: u8 = 15;

/// `ITEM_MALL_REVERSE_RETURN_SCROLL`, three of them in the bag: TypeID 3/3/3/3, `Param1`
/// 1000 and `Param2` 1.
const REVERSE: u32 = 3795;
const REVERSE_SLOT: u8 = 16;

/// Where Hero last returned from and where it last died, in regions of their own.
const RETURNED_FROM: Position = Position::at(24490, 514.0, -20.0, 90.0);
const DIED_AT: Position = Position::at(23712, 771.0, 1390.0, 966.0);

/// A return scroll's itemdata row as far as the server reads it: TypeID 3/3/3/1,
/// `Param1` 30000 (300000 for the den's in the user's data), and what stands
/// beside `Param3` and `Param4`.
fn scroll_row(ref_id: u32, leads: [&str; 2]) -> String {
    let ref_id = ref_id.to_string();
    let type_ids = [(9, "3"), (10, "3"), (11, "3"), (12, "1")];
    let params = [(118, "30000"), (123, leads[0]), (125, leads[1])];
    row(161, &[&[(1, &*ref_id)][..], &type_ids, &params].concat())
}

/// The row of [`REVERSE`].
fn reverse_row() -> String {
    let ref_id = REVERSE.to_string();
    let type_ids = [(9, "3"), (10, "3"), (11, "3"), (12, "3")];
    let params = [(118, "1000"), (120, "1")];
    row(161, &[&[(1, &*ref_id)][..], &type_ids, &params].concat())
}

/// Hero by the soldier EM1 with the scrolls, in the game, its return point
/// Donwhang's gate; what its client was sent so far is dropped.
fn entered() -> (World, SessionId, u32) {
    let mut refdata = RefData::default();
    refdata
        .add_characters(&model_row(2031, [1, 2, 2], [0, 0]))
        .unwrap();
    refdata.add_npcs(NPCPOS).unwrap();
    let den = row(58, &[(0, "1"), (1, "2197"), (2, "STORE_TD_GATE")]);
    refdata.add_teleports([TELEPORTERS, "", &den]).unwrap();
    for (scroll, leads) in [
        (SCROLL, ["RESURRECT", "xxx"]),
        (DEN_SCROLL, ["THIEFDEN", "STORE_TD_GATE"]),
    ] {
        refdata.add_items(&scroll_row(scroll, leads)).unwrap();
    }
    refdata.add_items(&reverse_row()).unwrap();
    add_transport(&mut refdata, "1");
    let hero = Character {
        position: Position::at(25000, 976.0, -6.0, 1834.0).facing(0x4000),
        return_point: 2095,
        bag: vec![
            Item::new(SLOT, SCROLL, 5),
            Item::one(DEN_SLOT, DEN_SCROLL),
            Item::new(REVERSE_SLOT, REVERSE, 3),
        ],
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
    read(world, session, SLOT);
}

fn read(world: &mut World, session: SessionId, slot: u8) {
    let type_id = 0x09EC;
    let request = ItemUseRequest::Simple { slot, type_id };
    send(world, session, Packet::ItemUseRequest(request));
}

/// Hero reads the reverse scroll and names `place` behind it, as its client does.
fn read_reverse(world: &mut World, session: SessionId, place: u8) {
    let request = ItemUseRequest::WithSlot {
        slot: REVERSE_SLOT,
        type_id: 0x19EC,
        target_slot: place,
    };
    send(world, session, Packet::ItemUseRequest(request));
}

/// Hero wears `suit`.
fn put_on(world: &mut World, uid: u32, suit: u32) {
    let player = world.player_mut(uid).unwrap();
    player.character.equipment = vec![Item::one(SUIT_SLOT, suit)];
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

#[test]
fn who_sits_reads_no_scroll() {
    let (mut world, s, uid) = entered();
    send(&mut world, s, CharacterActionRequest::sit_stand());
    steps(&mut world, 45);
    frames(&mut world, s);
    use_scroll(&mut world, s);
    assert_eq!(frames(&mut world, s), [(0xB04C, vec![2, 5, 0])]);
    assert_eq!(world.player(uid).unwrap().character.bag[0].count, 5);
}

#[test]
fn who_has_a_transport_out_reads_no_scroll() {
    let (mut world, s, uid) = entered();
    put_on(&mut world, uid, SUITS[0]);
    transport_is_out(&mut world, (s, uid), vec![]);
    use_scroll(&mut world, s);
    assert_eq!(frames(&mut world, s), [(0xB04C, vec![2, 0x5E, 0x18])]);
}

/// [F OpenVSRO, e404152d5].
#[test]
fn a_murderer_reads_no_scroll() {
    let (mut world, s, uid) = entered();
    guilty(&mut world, uid, 1);
    frames(&mut world, s);
    use_scroll(&mut world, s);
    assert_eq!(frames(&mut world, s), [(0xB04C, vec![2, 0x75, 0x18])]);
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

/// While the scroll works, the state filter drops a request to a teleporter and
/// a walk. A second scroll passes it and is refused [F OpenVSRO, e404152d5].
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
    send(&mut world, s, MovementRequest::ToAngle { angle: 90 });
    assert_eq!(frames(&mut world, s), []);
    use_scroll(&mut world, s);
    assert_eq!(frames(&mut world, s), [(0xB04C, vec![2, 0x5D, 0x18])]);
}

/// A thief goes there with its transport. Its scroll state is 2 meanwhile, and bars
/// neither a walk nor anything else but another way out [F OpenVSRO, e404152d5].
#[test]
fn the_dens_scroll_takes_a_thief_and_its_transport_there() {
    let (mut world, s, uid) = entered();
    put_on(&mut world, uid, SUITS[1]);
    transport_is_out(&mut world, (s, uid), vec![]);
    read(&mut world, s, DEN_SLOT);
    let told = frames(&mut world, s);
    assert_eq!(told[0], (0x30BF, of(uid, &[11, 2])));
    let (x, y, z) = (976, -6, 1800);
    let region = 25000;
    send(
        &mut world,
        s,
        MovementRequest::ToLocation { region, x, y, z },
    );
    assert!(world.player(uid).unwrap().walk.is_some());
    frames(&mut world, s);
    use_scroll(&mut world, s);
    assert_eq!(frames(&mut world, s), [(0xB04C, vec![2, 0x5D, 0x18])]);
    let soldier = world.npcs().find(|(_, n)| n.ref_id == 2031).unwrap().0;
    let home = TeleportRequest {
        npc_unique_id: soldier,
        kind: 1,
        destination_id: None,
        extra: None,
    };
    send(&mut world, s, home);
    assert_eq!(frames(&mut world, s), [(0xB05A, vec![2, 0x14, 0x1C])]);

    steps(&mut world, 900);
    let told = frames(&mut world, s);
    let there = told.iter().find(|(opcode, _)| *opcode == 0x34B5);
    assert_eq!(there.unwrap().1, 24758u16.to_le_bytes());
    let uid = arrive(&mut world, s);
    assert!(world.cargo(uid).is_some());
}

/// The den's scroll is for who wears the suit of a thief.
#[test]
fn who_is_no_thief_reads_no_scroll_to_the_den() {
    let (mut world, s, uid) = entered();
    let refused = [(0xB04C, vec![2, 0x6A, 0x18])];
    read(&mut world, s, DEN_SLOT);
    assert_eq!(frames(&mut world, s), refused);
    put_on(&mut world, uid, SUITS[0]);
    read(&mut world, s, DEN_SLOT);
    assert_eq!(frames(&mut world, s), refused);
}

/// While the scroll works, a logout is refused with 0x0802, the original's
/// code for a character in a teleport [F OpenVSRO, 3fd41c714]. The cancel of a
/// logout is dropped.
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
    assert_eq!(frames(&mut world, s), []);
}

/// The cast gauge's 0x705B stops the scroll: `01` and scroll state 0, no
/// teleport after its time, and the scroll stays used. A second cancel finds
/// nothing working and is answered 6.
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
    world.receive(s, 0x705B, Bytes::new());
    assert_eq!(frames(&mut world, s), [(0xB05B, vec![2, 6, 0])]);
}

/// A death stops the scroll, which is told, and no teleport comes after its
/// time.
#[test]
fn a_death_stops_the_scroll() {
    let (mut world, s, uid) = entered();
    use_scroll(&mut world, s);
    assert!(kill(&mut world, uid));
    let told = frames(&mut world, s);
    assert!(told.contains(&(0x30BF, of(uid, &[11, 0]))));
    steps(&mut world, 900);
    assert!(!opcodes(&frames(&mut world, s)).contains(&0x34B5));
}

/// Who is dead uses nothing from its bag [F OpenVSRO, 3fd41c714].
#[test]
fn the_dead_use_no_scroll() {
    let (mut world, s, uid) = entered();
    assert!(kill(&mut world, uid));
    frames(&mut world, s);
    use_scroll(&mut world, s);
    assert_eq!(frames(&mut world, s), [(0xB04C, vec![2, 0x89, 0x18])]);
}

/// The reverse scroll works its 1000 ms, 30 steps, and takes its user to the place that its
/// client names: where it last returned from, or where it last died. It keeps no place for
/// the way [F OpenVSRO, e404152d5].
#[test]
fn a_reverse_scroll_takes_its_user_back_to_where_it_returned_from_or_died() {
    for (named, place) in [(2, RETURNED_FROM), (3, DIED_AT)] {
        let (mut world, s, uid) = entered();
        let character = &mut world.player_mut(uid).unwrap().character;
        character.returned_from = Some(RETURNED_FROM);
        character.died_at = Some(DIED_AT);
        read_reverse(&mut world, s, named);
        let used = [
            (0x30BF, of(uid, &[11, 1])),
            (0xB04C, vec![1, REVERSE_SLOT, 2, 0, 0xEC, 0x19]),
            (0x305C, of(uid, &REVERSE.to_le_bytes())),
        ];
        assert_eq!(frames(&mut world, s), used);
        steps(&mut world, 29);
        assert!(!opcodes(&frames(&mut world, s)).contains(&0x34B5));
        world.step();
        let left = frames(&mut world, s);
        assert_eq!(left.last().unwrap().1, place.region.to_le_bytes());
        let uid = arrive(&mut world, s);
        let character = &world.player(uid).unwrap().character;
        let there = (place.region, place.x, place.y, place.z);
        let at = character.position;
        assert_eq!((at.region, at.x, at.y, at.z), there);
        let kept = (character.returned_from, character.died_at);
        assert_eq!(kept, (Some(RETURNED_FROM), Some(DIED_AT)));
    }
}

/// A character that kept no such place is told so, and so is who is in a copy of a world or
/// has a transport out, or whose client names a place that the server does not know. The
/// scroll stays [F OpenVSRO, e404152d5].
#[test]
fn a_reverse_scroll_is_refused_without_a_place_to_go_back_to() {
    let (mut world, s, uid) = entered();
    let refused = |code: [u8; 2]| [(0xB04C, [&[2][..], &code[..]].concat())];
    read_reverse(&mut world, s, 2);
    assert_eq!(frames(&mut world, s), refused([0x85, 0x18]));
    read_reverse(&mut world, s, 3);
    assert_eq!(frames(&mut world, s), refused([0x86, 0x18]));

    let character = &mut world.player_mut(uid).unwrap().character;
    character.returned_from = Some(RETURNED_FROM);
    read_reverse(&mut world, s, 7);
    assert_eq!(frames(&mut world, s), refused([2, 0]));
    let nothing_named = ItemUseRequest::Simple {
        slot: REVERSE_SLOT,
        type_id: 0x19EC,
    };
    send(&mut world, s, Packet::ItemUseRequest(nothing_named));
    assert_eq!(frames(&mut world, s), refused([2, 0]));

    put_on(&mut world, uid, SUITS[0]);
    transport_is_out(&mut world, (s, uid), vec![]);
    read_reverse(&mut world, s, 2);
    assert_eq!(frames(&mut world, s), refused([0x5E, 0x18]));

    let character = &mut world.player_mut(uid).unwrap().character;
    character.position.layer = Layer::copy(2, 1);
    read_reverse(&mut world, s, 2);
    assert_eq!(frames(&mut world, s), refused([0xF5, 0x18]));
    let bag = &world.player(uid).unwrap().character.bag;
    let left = bag.iter().find(|item| item.slot == REVERSE_SLOT);
    assert_eq!(left.map(|item| item.count), Some(3));
}
