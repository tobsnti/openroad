//! The board: its pages, who puts an entry up, changes it and takes it down,
//! and what becomes of it.

use packets::agent::party::{
    PartyLeave, PartyMatchCreationRequest, PartyMatchDeleteRequest, PartyMatchEditedRequest,
    PartyMatchEntry, PartyMatchListPage, PartyMatchListRequest, PartyMatchListResponse,
    PARTY_PURPOSE_HUNTING, PARTY_PURPOSE_QUEST, PARTY_PURPOSE_THIEF, PARTY_PURPOSE_TRADER,
};

use super::*;
use crate::clock::unix_now;
use crate::features::testing::{row, steps, teleport};
use crate::tick::STEPS_PER_SECOND;

/// 0x7069 from `session`: an entry for levels 5 to 20. The body of its answer.
pub(super) fn put_up(world: &mut World, session: SessionId, setup: u8, purpose: u8) -> Vec<u8> {
    let request = PartyMatchCreationRequest {
        party_number: 0,
        unknown: 0,
        setup,
        purpose,
        level_min: 5,
        level_max: 20,
        title: String::from("Come"),
    };
    send(world, session, request);
    answer_of(world, session, 0xB069)
}

/// 0x706A from `session`: the entry `number` now for levels 6 to 30. The body
/// of its answer.
fn change(world: &mut World, session: SessionId, number: u32, setup: u8, purpose: u8) -> Vec<u8> {
    let request = PartyMatchEditedRequest {
        party_number: number,
        unknown: 0,
        setup,
        purpose,
        level_min: 6,
        level_max: 30,
        title: String::from("Go"),
    };
    send(world, session, request);
    answer_of(world, session, 0xB06A)
}

/// 0x706B from `session`: take the entry `number` down. The body of its answer.
pub(super) fn take_down(world: &mut World, session: SessionId, number: u32) -> Vec<u8> {
    send(world, session, PartyMatchDeleteRequest { number });
    answer_of(world, session, 0xB06B)
}

/// The body of the last frame `session` was sent, an `opcode`.
fn answer_of(world: &mut World, session: SessionId, opcode: u16) -> Vec<u8> {
    let last = testing::frames(world, session).pop().expect("an answer");
    assert_eq!(last.0, opcode);
    last.1
}

/// `02` and the code.
pub(super) fn refusal(code: u16) -> Vec<u8> {
    let [low, high] = code.to_le_bytes();
    vec![2, low, high]
}

fn page(world: &mut World, session: SessionId, page_index: u8) -> PartyMatchListPage {
    send(world, session, PartyMatchListRequest { page_index });
    let body = answer_of(world, session, 0xB06C);
    let answer = PartyMatchListResponse::try_from(Bytes::from(body)).unwrap();
    answer.page.expect("the list is never refused")
}

/// The first page as `session` sees it: number, leader and members.
pub(super) fn listed(world: &mut World, session: SessionId) -> Vec<(u32, String, u8)> {
    let entries = page(world, session, 0).parties.into_iter();
    entries
        .map(|e| (e.number, e.master_name, e.member_count))
        .collect()
}

/// [V capture, peer vSRO: 2 of 2 of page 0].
#[test]
fn without_an_entry_the_list_is_empty() {
    let (mut world, [(hero, _), ..]) = five();
    for page_index in [0, 3] {
        send(&mut world, hero, PartyMatchListRequest { page_index });
        assert_eq!(answer_of(&mut world, hero, 0xB06C), [1, 0, 0, 0]);
    }
}

/// Its own entry comes first and again in its place [V capture, peer vSRO].
#[test]
fn a_character_without_a_party_puts_up_an_entry() {
    let (mut world, [(hero, _), (kiro, _), ..]) = five();
    let before = unix_now() as u32;
    let told = put_up(&mut world, hero, 7, PARTY_PURPOSE_QUEST);
    let entry = b"\x01\0\0\0\0\0\0\0\x07\x01\x05\x14\x04\0Come";
    assert_eq!(told, [&[1], &entry[..]].concat());

    let others = page(&mut world, kiro, 0);
    let registered_at = others.parties[0].registered_at;
    assert!((before..=unix_now() as u32).contains(&registered_at));
    let entry = PartyMatchEntry {
        number: 1,
        registered_at,
        master_name: String::from("Hero"),
        race_type: 0,
        member_count: 1,
        setup: 7,
        purpose: PARTY_PURPOSE_QUEST,
        level_min: 5,
        level_max: 20,
        title: String::from("Come"),
    };
    let expected = PartyMatchListPage {
        page_count: 1,
        page_index: 0,
        party_count: 1,
        parties: vec![entry.clone()],
    };
    assert_eq!(others, expected);
    let expected = PartyMatchListPage {
        party_count: 2,
        parties: vec![entry.clone(), entry],
        ..expected
    };
    assert_eq!(page(&mut world, hero, 0), expected);
}

/// 24 entries, the last one of a character from Europe.
#[test]
fn a_page_has_23_entries_and_the_own_one_on_top() {
    const EUROPEAN: u32 = 14717;
    let mut refdata = RefData::default();
    let speeds = [(46, "16"), (47, "50")];
    let model = [(1, "14717"), (9, "1"), (10, "1"), (14, "1")];
    refdata
        .add_characters(&row(105, &[&model[..], &speeds[..]].concat()))
        .unwrap();
    let mut cast: Vec<Character> = (1..=25)
        .map(|n| character(&format!("P{n}"), 900.0 + n as f32, 1419.0))
        .collect();
    cast[23].ref_id = EUROPEAN;
    let (mut world, cast) = shard(refdata, |_| {}, cast);
    for (session, _) in &cast[..24] {
        put_up(&mut world, *session, 7, PARTY_PURPOSE_HUNTING);
    }
    let mut numbers = |of: usize, page_index| {
        let page = page(&mut world, cast[of].0, page_index);
        assert_eq!(page.page_count, 2);
        let countries = page.parties.iter().filter(|e| e.race_type == 1);
        assert!(countries.map(|e| e.number).all(|number| number == 24));
        let numbers: Vec<u32> = page.parties.iter().map(|e| e.number).collect();
        (page.page_index, numbers)
    };
    let first: Vec<u32> = (1..=23).collect();
    assert_eq!(numbers(24, 0), (0, first.clone()));
    assert_eq!(numbers(24, 1), (1, vec![24]));
    assert_eq!(numbers(24, 2), (0, first.clone()));
    assert_eq!(numbers(23, 0), (0, [&[24], &first[..]].concat()));
    assert_eq!(numbers(23, 1), (1, vec![24, 24]));
}

#[test]
fn who_may_not_put_up_an_entry_is_told_why() {
    let (mut world, cast) = three();
    let [(hero, _), (kiro, _), (_, _), (low, _), (far, _)] = cast;
    let mut put_up = |session, setup, purpose| put_up(&mut world, session, setup, purpose);
    assert_eq!(put_up(kiro, 7, PARTY_PURPOSE_HUNTING), refusal(0x2C1D));
    assert_eq!(put_up(low, 7, PARTY_PURPOSE_HUNTING), refusal(0x2C0A));
    assert_eq!(put_up(far, 7, PARTY_PURPOSE_TRADER), refusal(0x2C23));
    assert_eq!(put_up(hero, 7, PARTY_PURPOSE_THIEF), refusal(0x2C23));
    assert_eq!(put_up(hero, 3, PARTY_PURPOSE_HUNTING), refusal(0x2C20));
    assert_eq!(put_up(far, 3, PARTY_PURPOSE_HUNTING)[0], 1);
    assert_eq!(put_up(far, 3, PARTY_PURPOSE_HUNTING), refusal(0x2C24));
    assert_eq!(put_up(hero, 7, PARTY_PURPOSE_HUNTING)[0], 1);
    assert_eq!(put_up(hero, 7, PARTY_PURPOSE_HUNTING), refusal(0x2C1B));
}

#[test]
fn while_a_party_is_founded_neither_side_puts_up_an_entry() {
    let (mut world, [(hero, _), (kiro, kiro_uid), ..]) = five();
    ask(&mut world, hero, kiro_uid);
    for session in [hero, kiro] {
        let told = put_up(&mut world, session, 7, PARTY_PURPOSE_HUNTING);
        assert_eq!(told, refusal(0x2C24));
    }
}

/// Without shared experience a party is full with four.
#[test]
fn a_full_party_puts_up_no_entry() {
    let (mut world, cast) = five();
    let [(hero, _), (kiro, kiro_uid), (rin, rin_uid), (low, low_uid), _] = cast;
    ask_with(&mut world, hero, kiro_uid, 0);
    answer(&mut world, kiro, &[1, 1]);
    for (session, uid) in [(rin, rin_uid), (low, low_uid)] {
        invite(&mut world, hero, uid);
        answer(&mut world, session, &[1, 1]);
    }
    let told = put_up(&mut world, hero, 0, PARTY_PURPOSE_HUNTING);
    assert_eq!(told, refusal(0x2C08));
}

/// Party 1 has entry 1 and Far, alone, entry 2.
#[test]
fn only_the_leader_changes_an_entry() {
    let (mut world, cast) = three();
    let [(hero, _), (kiro, _), _, (low, _), (far, _)] = cast;
    put_up(&mut world, hero, 7, PARTY_PURPOSE_HUNTING);
    put_up(&mut world, far, 7, PARTY_PURPOSE_HUNTING);
    let mut change =
        |session, number, setup, purpose| change(&mut world, session, number, setup, purpose);
    assert_eq!(change(kiro, 1, 7, PARTY_PURPOSE_QUEST), refusal(0x2C1D));
    assert_eq!(change(low, 1, 7, PARTY_PURPOSE_QUEST), refusal(0x2C1C));
    assert_eq!(change(hero, 2, 7, PARTY_PURPOSE_QUEST), refusal(0x2C1D));
    assert_eq!(change(hero, 3, 7, PARTY_PURPOSE_QUEST), refusal(0x2C1C));
    assert_eq!(change(hero, 1, 7, PARTY_PURPOSE_THIEF), refusal(0x2C23));
    assert_eq!(change(hero, 1, 3, PARTY_PURPOSE_QUEST), refusal(5));
    let entry = b"\x01\0\0\0\x01\0\0\0\x07\x01\x06\x1E\x02\0Go";
    let told = change(hero, 1, 7, PARTY_PURPOSE_QUEST);
    assert_eq!(told, [&[1], &entry[..]].concat());

    let titles = page(&mut world, low, 0).parties.into_iter();
    let titles: Vec<String> = titles.map(|e| e.title).collect();
    assert_eq!(titles, ["Go", "Come"]);
}

#[test]
fn only_the_leader_takes_an_entry_down() {
    let (mut world, cast) = three();
    let [(hero, _), (kiro, _), _, (low, _), (far, _)] = cast;
    put_up(&mut world, hero, 7, PARTY_PURPOSE_HUNTING);
    put_up(&mut world, far, 7, PARTY_PURPOSE_HUNTING);
    assert_eq!(take_down(&mut world, kiro, 1), refusal(0x2C1D));
    assert_eq!(take_down(&mut world, low, 1), refusal(0x2C1C));
    assert_eq!(take_down(&mut world, hero, 2), refusal(0x2C1D));
    assert_eq!(take_down(&mut world, hero, 1), [1, 1, 0, 0, 0]);
    assert_eq!(take_down(&mut world, hero, 1), refusal(0x2C1C));
    assert_eq!(listed(&mut world, low), [(2, String::from("Far"), 1)]);
}

/// The next in the list leads, and changes the entry. With the party the entry
/// is gone [F OpenVSRO, 3fd41c714].
#[test]
fn a_partys_entry_stays_with_the_party() {
    let (mut world, cast) = three();
    let [(hero, _), (kiro, _), (rin, _), (low, _), _] = cast;
    put_up(&mut world, hero, 7, PARTY_PURPOSE_HUNTING);
    let entry = (1, String::from("Hero"), 3);
    assert_eq!(listed(&mut world, low), std::slice::from_ref(&entry));
    assert_eq!(listed(&mut world, rin), [entry.clone(), entry]);

    send(&mut world, hero, PartyLeave);
    assert_eq!(listed(&mut world, low), [(1, String::from("Kiro"), 2)]);
    assert_eq!(change(&mut world, kiro, 1, 7, PARTY_PURPOSE_QUEST)[0], 1);

    send(&mut world, rin, PartyLeave);
    assert_eq!(listed(&mut world, low), []);
    assert_eq!(put_up(&mut world, kiro, 7, PARTY_PURPOSE_HUNTING)[0], 1);
    assert_eq!(listed(&mut world, low), [(2, String::from("Kiro"), 1)]);
}

/// The founding asks for the setup of the entry, or both are told 0x2C20
/// [F OpenVSRO, 3fd41c714].
#[test]
fn who_founds_a_party_brings_its_entry_along() {
    let (mut world, [(hero, _), (kiro, kiro_uid), (rin, _), ..]) = five();
    put_up(&mut world, hero, 7, PARTY_PURPOSE_HUNTING);
    ask_with(&mut world, hero, kiro_uid, 3);
    party(&mut world, kiro);
    answer(&mut world, kiro, &[1, 1]);
    assert_eq!(party(&mut world, hero), [(0xB060, refusal(0x2C20))]);
    assert_eq!(party(&mut world, kiro), [(0xB067, refusal(0x2C20))]);

    found(&mut world, (hero, kiro), kiro_uid);
    assert_eq!(listed(&mut world, rin), [(1, String::from("Hero"), 2)]);
    let told = change(&mut world, hero, 1, 7, PARTY_PURPOSE_HUNTING);
    assert_eq!(told[..9], [1, 1, 0, 0, 0, 1, 0, 0, 0]);
}

#[test]
fn who_has_an_entry_is_not_asked_into_a_party() {
    let (mut world, cast) = five();
    let [(hero, _), (kiro, kiro_uid), (rin, rin_uid), ..] = cast;
    put_up(&mut world, rin, 7, PARTY_PURPOSE_HUNTING);
    ask(&mut world, hero, rin_uid);
    assert_eq!(party(&mut world, hero), [(0xB060, refusal(0x2C25))]);
    found(&mut world, (hero, kiro), kiro_uid);
    invite(&mut world, hero, rin_uid);
    assert_eq!(party(&mut world, hero), [(0xB062, refusal(0x2C25))]);
}

#[test]
fn an_entry_goes_with_the_session_and_not_with_a_teleport() {
    let (mut world, [(hero, _), (kiro, _), (rin, _), ..]) = five();
    put_up(&mut world, hero, 7, PARTY_PURPOSE_HUNTING);
    put_up(&mut world, kiro, 7, PARTY_PURPOSE_HUNTING);
    let uid = teleport(&mut world, hero, 969.0, 1419.0);
    assert_eq!(take_down(&mut world, hero, 1)[0], 1);
    put_up(&mut world, hero, 7, PARTY_PURPOSE_HUNTING);
    let entries = [(2, String::from("Kiro"), 1), (3, String::from("Hero"), 1)];
    assert_eq!(listed(&mut world, rin), entries);

    depart(&mut world, uid);
    assert_eq!(listed(&mut world, rin), entries);
    world.disconnect(hero);
    assert_eq!(listed(&mut world, rin), entries[..1]);
    world.disconnect(kiro);
    assert_eq!(listed(&mut world, rin), []);
}

/// [F OpenVSRO, 3fd41c714]
#[test]
fn an_entry_stays_an_hour_after_its_last_change() {
    const HOUR: u64 = 60 * 60 * STEPS_PER_SECOND;
    let (mut world, [(hero, _), (kiro, _), ..]) = five();
    put_up(&mut world, hero, 7, PARTY_PURPOSE_HUNTING);
    steps(&mut world, HOUR - 1);
    change(&mut world, hero, 1, 7, PARTY_PURPOSE_HUNTING);
    steps(&mut world, HOUR - 1);
    assert_eq!(listed(&mut world, kiro), [(1, String::from("Hero"), 1)]);
    steps(&mut world, 1);
    assert_eq!(listed(&mut world, kiro), []);
}

/// A page of the longest titles fits a frame.
#[test]
fn a_title_is_1024_bytes_at_most() {
    let (mut world, [(hero, _), ..]) = five();
    let entry = |len| PartyMatchCreationRequest {
        party_number: 0,
        unknown: 0,
        setup: 7,
        purpose: PARTY_PURPOSE_HUNTING,
        level_min: 1,
        level_max: 100,
        title: "a".repeat(len),
    };
    send(&mut world, hero, entry(1025));
    assert_eq!(world.take_events(), [not_handled(hero, 0x7069, 1039)]);
    assert_eq!(testing::frames(&mut world, hero), []);
    send(&mut world, hero, entry(1024));
    assert_eq!(answer_of(&mut world, hero, 0xB069)[0], 1);
}
