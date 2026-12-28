//! The scrolls of experience and the items of events in-process: what the client
//! is told, what a kill gives while they run, what runs on while the character is
//! away, and what is not used.

use bytes::Bytes;
use packets::agent::item_param::{param_code, ItemParamEnded, ItemParamStarted};
use packets::agent::prelude::{ItemUseRequest, ItemUseResponse, ReceiveExperience};
use packets::Packet;

use super::running::Running;
use crate::features::testing::fight::{against, arena, attack, over, MANGNYANG};
use crate::features::testing::{
    character, enter, frames, on_store, opcodes, row, send, steps, teleport, wire,
};
use crate::refdata::RefData;
use crate::store::{AccountId, Character, Item};
use crate::world::{SessionId, World};

/// Rows of the user's itemdata: the scroll ITEM_ETC_100EXP_BASIC with the two items
/// it lists, which give 100 % more EXP and 100 % more SP-EXP for an hour; the items
/// ITEM_EVENT_30EXP and ITEM_EVENT_30SP, which give 30 % more EXP and 30 % more
/// SP-EXP for 20 minutes under the code of their own; ITEM_ETC_SECOND_HWAN_SCROLL_01,
/// whose first stream is a limit of use that this server does not carry out; and
/// ITEM_ETC_INCREASE_HWAN_TIME_01, whose code is not known here.
const SCROLL: u32 = 24167;
const EXP: u32 = 24169;
const SKILL_EXP: u32 = 24171;
const EVENT_EXP: u32 = 24488;
const EVENT_SP: u32 = 24489;
const LIMITED: u32 = 23944;
const BERSERK_TIME: u32 = 23938;

/// The code `thp`, the time of the berserk, which this server does not know.
const THP: u32 = u32::from_le_bytes(*b"thp\0");

/// The slots of the hero's bag.
const SLOTS: [u8; 5] = [13, 14, 15, 16, 17];

/// The type words of a scroll (3/3/13/14) and of an item with an effect (3/3/3/10).
const OF_SCROLL: u16 = 0x76EC;
const OF_EFFECT: u16 = 0x51EC;

/// A row of itemdata with the TypeIDs `kind` and the parameters from `Param1` on,
/// each with its description.
fn item_row(id: u32, name: &str, kind: [&str; 4], params: &[(&str, &str)]) -> String {
    let id = id.to_string();
    let named = [(0, "1"), (1, &*id), (2, name)];
    let kind = [(9, kind[0]), (10, kind[1]), (11, kind[2]), (12, kind[3])];
    let params = params.iter().enumerate();
    let params: Vec<(usize, &str)> = params
        .flat_map(|(n, (param, desc))| [(118 + 2 * n, *param), (119 + 2 * n, *desc)])
        .collect();
    row(161, &[&named[..], &kind, &params[..]].concat())
}

/// An item that gives `percent` more of the parameter `code` for `seconds`, and
/// asks the client for a sign.
fn effect_row(id: u32, name: &str, seconds: u32, code: u32, percent: u32) -> String {
    let (seconds, code, percent) = (seconds.to_string(), code.to_string(), percent.to_string());
    let params = [(&*seconds, ""), (&*code, ""), (&*percent, ""), ("1", "")];
    item_row(id, name, ["3", "3", "3", "10"], &params)
}

/// A scroll that names `streams` beside its `Param2`.
fn scroll_row(id: u32, name: &str, streams: &str) -> String {
    let params = [("3600", ""), ("1", streams)];
    item_row(id, name, ["3", "3", "13", "14"], &params)
}

fn data() -> RefData {
    let mut refdata = arena(MANGNYANG);
    let levels = "1\t118\t1\t0\t0\t24\r\n2\t470\t1\t0\t0\t47\r\n";
    refdata.add_levels(levels).unwrap();
    let listed = "[UIU1:ITEM_ETC_INTERNAL_100EXP_SCROLL],[UIU1:ITEM_ETC_INTERNAL_100SP_SCROLL]";
    let limited = "[UIL1:ITEM_ETC_SECOND_HWAN,A,3600,1],[UIU1:ITEM_ETC_INCREASE_HWAN_TIME_01]";
    let rows = [
        scroll_row(SCROLL, "ITEM_ETC_100EXP_BASIC", listed),
        effect_row(
            EXP,
            "ITEM_ETC_INTERNAL_100EXP_SCROLL",
            3600,
            param_code::EXP,
            100,
        ),
        effect_row(
            SKILL_EXP,
            "ITEM_ETC_INTERNAL_100SP_SCROLL",
            3600,
            param_code::SKILL_EXP,
            100,
        ),
        effect_row(EVENT_EXP, "ITEM_EVENT_30EXP", 1200, param_code::EXP, 30),
        effect_row(
            EVENT_SP,
            "ITEM_EVENT_30SP",
            1200,
            param_code::SKILL_EXP_EVENT,
            30,
        ),
        scroll_row(LIMITED, "ITEM_ETC_SECOND_HWAN_SCROLL_01", limited),
        effect_row(BERSERK_TIME, "ITEM_ETC_INCREASE_HWAN_TIME_01", 3600, THP, 5),
    ];
    for line in rows {
        refdata.add_items(&line).unwrap();
    }
    refdata
}

/// A hero of level 1 with two scrolls, two items of SP-EXP, one of EXP, and the two
/// that this server does not use, in the slots of [`SLOTS`].
fn hero() -> Character {
    let held = [
        (SCROLL, 2),
        (EVENT_SP, 2),
        (EVENT_EXP, 1),
        (LIMITED, 1),
        (BERSERK_TIME, 1),
    ];
    let bag = SLOTS.into_iter().zip(held);
    Character {
        level: 1,
        max_level: 1,
        bag: bag
            .map(|(slot, (item, count))| Item::new(slot, item, count))
            .collect(),
        ..character("Hero", 969.0, 1419.0)
    }
}

/// The hero uses the item in `slot`, which has the type word `type_id`; what it is
/// sent.
fn use_item(world: &mut World, session: SessionId, slot: u8, type_id: u16) -> Vec<(u16, Vec<u8>)> {
    send(world, session, ItemUseRequest::Simple { slot, type_id });
    frames(world, session)
}

fn started(unique_id: u32, ref_id: u32, code: u32, value: u32, seconds: i32) -> (u16, Vec<u8>) {
    wire(ItemParamStarted {
        unique_id,
        ref_id,
        code,
        value,
        seconds,
    })
}

fn ended(unique_id: u32, ref_id: u32, code: u32) -> (u16, Vec<u8>) {
    wire(ItemParamEnded {
        unique_id,
        ref_id,
        code,
    })
}

/// The frames of `sent` with this `opcode`.
fn with_opcode(sent: Vec<(u16, Vec<u8>)>, opcode: u16) -> Vec<(u16, Vec<u8>)> {
    sent.into_iter().filter(|(op, _)| *op == opcode).collect()
}

/// What `sent` tells the hero of effects that start.
fn starts(sent: Vec<(u16, Vec<u8>)>) -> Vec<ItemParamStarted> {
    let read = |(opcode, body): (u16, Vec<u8>)| match Packet::deserialize(opcode, Bytes::from(body))
    {
        Ok(Packet::ItemParamStarted(one)) => Some(one),
        _ => None,
    };
    with_opcode(sent, 0x325F)
        .into_iter()
        .filter_map(read)
        .collect()
}

/// The hero attacks the Mangnyang `mob` until it is dead; the EXP and the SP-EXP it
/// is given.
fn gained(world: &mut World, session: SessionId, mob: u32) -> (i64, u64) {
    send(world, session, attack(mob));
    let seen = over(world, session, 60 * 30).into_iter();
    let gains = seen.filter_map(|(_, packet)| match packet {
        Packet::ReceiveExperience(ReceiveExperience {
            experience, sp_exp, ..
        }) => Some((experience, sp_exp)),
        _ => None,
    });
    gains.last().expect("the kill gives EXP")
}

/// What runs on Hero, the first character of the store, is over by now.
fn lapse(world: &mut World) {
    world.act(|world| {
        let ends = world.state_mut::<Running>().0.get_mut(1);
        for end in ends.expect("something runs").0.values_mut() {
            *end = 1;
        }
    });
}

/// The scroll starts two effects, and the hero alone is told. A kill gives what they
/// add: 46 of 23 and 238 of 119. When they run out the hero is told, and the next
/// kill gives what it gave.
#[test]
fn a_scroll_raises_what_a_kill_gives_until_it_runs_out() {
    let (mut world, session, uid, mob) = against(data(), hero());
    let sent = use_item(&mut world, session, SLOTS[0], OF_SCROLL);
    assert_eq!(opcodes(&sent), [0xB04C, 0x305C, 0x325F, 0x325F]);
    let told = [
        started(uid, EXP, param_code::EXP, 100, 3600),
        started(uid, SKILL_EXP, param_code::SKILL_EXP, 100, 3600),
    ];
    assert_eq!(sent[2..], told);
    assert_eq!(gained(&mut world, session, mob), (46, 238));

    lapse(&mut world);
    steps(&mut world, 30);
    let told = [
        ended(uid, EXP, param_code::EXP),
        ended(uid, SKILL_EXP, param_code::SKILL_EXP),
    ];
    assert_eq!(with_opcode(frames(&mut world, session), 0x3261), told);
    let mob = world.monsters().next().expect("it came back").0;
    assert_eq!(gained(&mut world, session, mob), (23, 119));
}

/// While what the scroll gives runs, no second one is used, nor an item that gives
/// the same, but one that gives another thing is, and it adds to the SP-EXP: 130 %
/// of 119 more. A scroll with a stream that this server does not carry out and an
/// item whose code it does not know are not used. Nothing is lost.
#[test]
fn what_cannot_run_is_not_used() {
    let (mut world, session, uid, mob) = against(data(), hero());
    let refused = |code| {
        vec![wire(Packet::ItemUseResponse(ItemUseResponse::Error {
            code,
        }))]
    };
    let mut use_in = |slot, type_id| use_item(&mut world, session, slot, type_id);
    assert_eq!(use_in(SLOTS[3], OF_SCROLL), refused(0x183E));
    assert_eq!(use_in(SLOTS[4], OF_EFFECT), refused(0x183E));
    use_in(SLOTS[0], OF_SCROLL);
    assert_eq!(use_in(SLOTS[0], OF_SCROLL), refused(0x1894));
    assert_eq!(use_in(SLOTS[2], OF_EFFECT), refused(0x1894));
    let sent = use_in(SLOTS[1], OF_EFFECT);
    let told = [started(
        uid,
        EVENT_SP,
        param_code::SKILL_EXP_EVENT,
        30,
        1200,
    )];
    assert_eq!(sent[2..], told);
    assert_eq!(use_in(SLOTS[1], OF_EFFECT), refused(0x1894));

    let bag = &world.player(uid).unwrap().character.bag;
    let counts: Vec<u16> = bag.iter().map(|item| item.count).collect();
    assert_eq!(counts, [1, 1, 1, 1, 1]);
    assert_eq!(gained(&mut world, session, mob), (46, 273));
}

/// What runs is told again for the rest after a teleport and at the next login, also
/// after the server ended. What ran out while the hero was away is told to be over,
/// and nothing else.
#[test]
fn an_effect_runs_on_while_its_character_is_away() {
    let (mut world, session, _, _) = against(data(), hero());
    use_item(&mut world, session, SLOTS[0], OF_SCROLL);
    let uid = teleport(&mut world, session, 979.0, 1419.0);
    let told = starts(frames(&mut world, session));
    let items: Vec<(u32, u32)> = told.iter().map(|s| (s.unique_id, s.ref_id)).collect();
    assert_eq!(items, [(uid, EXP), (uid, SKILL_EXP)]);
    assert!(told.iter().all(|s| (3598..=3600).contains(&s.seconds)));

    world.disconnect(session);
    let mut world = on_store(world.take_store(), data(), |_| {});
    let (session, uid) = enter(&mut world, "Hero");
    let told = starts(frames(&mut world, session));
    assert_eq!(
        told.iter().map(|s| s.ref_id).collect::<Vec<_>>(),
        [EXP, SKILL_EXP]
    );
    assert!(told.iter().all(|s| s.unique_id == uid));

    lapse(&mut world);
    world.disconnect(session);
    let mut world = on_store(world.take_store(), data(), |_| {});
    let (session, uid) = enter(&mut world, "Hero");
    let sent = frames(&mut world, session);
    let told = [
        ended(uid, EXP, param_code::EXP),
        ended(uid, SKILL_EXP, param_code::SKILL_EXP),
    ];
    assert_eq!(with_opcode(sent.clone(), 0x3261), told);
    assert_eq!(starts(sent), []);
}

/// The store would refuse to erase it with a row left.
#[test]
fn an_erased_character_leaves_no_effect() {
    let (mut world, session, uid, _) = against(data(), hero());
    use_item(&mut world, session, SLOTS[0], OF_SCROLL);
    let character = world.player(uid).unwrap().character.clone();
    world.disconnect(session);
    world.act(|world| world.erase_character(AccountId(1), &character));
    let world = on_store(world.take_store(), data(), |_| {});
    assert_eq!(world.state::<Running>().0.iter().count(), 0);
}
