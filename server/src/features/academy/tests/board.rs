//! The board: its pages, who puts an entry up, changes it and takes it down, and when it goes
//! by itself.

use bytes::Bytes;
use packets::agent::academy_match::{
    AcademyMatchCreationRequest, AcademyMatchDeleteRequest, AcademyMatchEditedRequest,
    AcademyMatchEntry, AcademyMatchForm, AcademyMatchListPage, AcademyMatchListRequest,
    AcademyMatchListResponse,
};

use super::*;
use crate::features::academy::penalty::impose;
use crate::features::testing::{depart, teleport};
use crate::outfit::SUIT_SLOT;
use crate::store::Item;

pub(super) const APPRENTICES: u8 = 1;
pub(super) const GUARDIANS: u8 = 2;

fn form(number: u32, seeks: u8, title: &str) -> AcademyMatchForm {
    AcademyMatchForm {
        number,
        academy_id: 0,
        seeks,
        title: title.to_owned(),
    }
}

/// 0x747A from `session`: an entry that looks for `seeks`. The body of its answer.
pub(super) fn put_up(world: &mut World, session: SessionId, seeks: u8) -> Vec<u8> {
    let entry = form(0, seeks, "Come");
    send(world, session, AcademyMatchCreationRequest { entry });
    answer_of(world, session, 0xB47A)
}

/// 0x747B from `session`: the entry `number` looks for `seeks` now. The body of its answer.
fn change(world: &mut World, session: SessionId, number: u32, seeks: u8) -> Vec<u8> {
    let entry = form(number, seeks, "Go");
    send(world, session, AcademyMatchEditedRequest { entry });
    answer_of(world, session, 0xB47B)
}

/// 0x747C from `session`: take the entry `number` down. The body of its answer.
pub(super) fn take_down(world: &mut World, session: SessionId, number: u32) -> Vec<u8> {
    send(world, session, AcademyMatchDeleteRequest { number });
    answer_of(world, session, 0xB47C)
}

/// The body of the last frame `session` was sent, an `opcode`.
fn answer_of(world: &mut World, session: SessionId, opcode: u16) -> Vec<u8> {
    let last = testing::frames(world, session).pop().expect("an answer");
    assert_eq!(last.0, opcode);
    last.1
}

fn page(world: &mut World, session: SessionId, page: u8) -> AcademyMatchListPage {
    send(world, session, AcademyMatchListRequest { page });
    let body = answer_of(world, session, 0xB47D);
    let answer = AcademyMatchListResponse::try_from(Bytes::from(body)).unwrap();
    answer.page.expect("the list is never refused")
}

/// The numbers of the entries on the first page as `session` sees it.
pub(super) fn listed(world: &mut World, session: SessionId) -> Vec<u32> {
    let entries = page(world, session, 0).entries.into_iter();
    entries.map(|listed| listed.entry.number).collect()
}

/// [V capture, peer vSRO].
#[test]
fn without_an_entry_the_list_is_empty() {
    let (mut world, [(hero, _), ..], _) = alone();
    for page in [0, 3] {
        send(&mut world, hero, AcademyMatchListRequest { page });
        assert_eq!(answer_of(&mut world, hero, 0xB47D), [1, 0, 0, 0]);
    }
}

/// The members have it on top, and again in its place.
#[test]
fn an_entry_tells_of_its_academy() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], _) = two();
    let before = unix_now() as u32;
    let told = put_up(&mut world, hero, GUARDIANS);
    let entry = b"\x01\0\0\0\x01\0\0\0\x02\x04\0Come";
    assert_eq!(told, [&[1], &entry[..], &[0; 4]].concat());

    let seen = page(&mut world, rin, 0);
    let registered_at = seen.entries[0].registered_at;
    assert!((before..=unix_now() as u32).contains(&registered_at));
    let entry = AcademyMatchEntry {
        entry: AcademyMatchForm {
            academy_id: 1,
            ..form(1, GUARDIANS, "Come")
        },
        registered_at,
        level: 60,
        highest_level: 60,
        leader_ref_id: 1907,
        leader: "Hero".to_owned(),
        graduates: 0,
        honor_rank: 5,
        guardians: 0,
        apprentices: 1,
    };
    let expected = AcademyMatchListPage {
        page_count: 1,
        page_index: 0,
        entries: vec![entry.clone()],
    };
    assert_eq!(seen, expected);
    for member in [hero, kiro] {
        let entries = page(&mut world, member, 0).entries;
        assert_eq!(entries, [entry.clone(), entry.clone()]);
    }
}

#[test]
fn a_page_has_99_entries_and_the_own_one_on_top() {
    let cast = (1..=101).map(|n| character(&format!("P{n}"), 900.0, 1419.0));
    let (mut world, cast) = shard(RefData::default(), |_| {}, cast.collect());
    for (session, uid) in &cast[..100] {
        roster::found(&mut world, *uid);
        put_up(&mut world, *session, APPRENTICES);
    }
    let mut numbers = |session, index| {
        let page = page(&mut world, session, index);
        let numbers: Vec<u32> = page.entries.iter().map(|e| e.entry.number).collect();
        (page.page_count, page.page_index, numbers)
    };
    let first: Vec<u32> = (1..=99).collect();
    let (nobody, last) = (cast[100].0, cast[99].0);
    assert_eq!(numbers(nobody, 0), (2, 0, first.clone()));
    assert_eq!(numbers(nobody, 1), (2, 1, vec![100]));
    assert_eq!(numbers(nobody, 2), (2, 0, first.clone()));
    assert_eq!(numbers(last, 1), (2, 1, vec![100, 100]));
    assert_eq!(numbers(last, 0), (2, 0, [&[100], &first[..]].concat()));
}

#[test]
fn who_may_not_put_up_an_entry_is_told_why() {
    let (mut world, [(hero, hero_uid), (kiro, _), (rin, _)], _) = two();
    assert_eq!(put_up(&mut world, rin, APPRENTICES), refusal(0x6824));
    assert_eq!(put_up(&mut world, kiro, APPRENTICES), refusal(0x6816));
    impose(&mut world, 1, Barred::Inviting, DAY);
    assert_eq!(put_up(&mut world, hero, APPRENTICES), refusal(0x681F));
    let suit = Item::one(SUIT_SLOT, 1);
    let hero_there = world.player_mut(hero_uid).unwrap();
    hero_there.character.equipment.push(suit);
    assert_eq!(put_up(&mut world, hero, APPRENTICES), refusal(0x6823));
}

#[test]
fn an_academy_looks_only_for_whom_it_has_room() {
    let (mut world, [(hero, _), ..], _) = alone();
    fill(&mut world, ACADEMY_GUARDIAN, 2);
    for seeks in [GUARDIANS, APPRENTICES | GUARDIANS] {
        assert_eq!(put_up(&mut world, hero, seeks), refusal(0x6810));
    }
    assert_eq!(put_up(&mut world, hero, APPRENTICES)[0], 1);
    assert_eq!(put_up(&mut world, hero, APPRENTICES), refusal(0x6825));
    take_down(&mut world, hero, 1);
    fill(&mut world, ACADEMY_APPRENTICE, 5);
    assert_eq!(put_up(&mut world, hero, APPRENTICES), refusal(0x6828));
}

/// It may look for a role that is full then.
#[test]
fn the_leader_changes_its_entry_and_takes_it_down() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], _) = two();
    assert_eq!(change(&mut world, hero, 1, GUARDIANS), refusal(0x6826));
    put_up(&mut world, hero, APPRENTICES);
    fill(&mut world, ACADEMY_GUARDIAN, 2);
    let changed = b"\x01\x01\0\0\0\x01\0\0\0\x02\x02\0Go";
    assert_eq!(change(&mut world, hero, 1, GUARDIANS), changed);
    let listed_now = page(&mut world, rin, 0).entries.remove(0).entry;
    assert_eq!((listed_now.seeks, &*listed_now.title), (GUARDIANS, "Go"));

    assert_eq!(change(&mut world, hero, 2, GUARDIANS), refusal(2));
    assert_eq!(take_down(&mut world, hero, 2), refusal(2));
    for (session, code) in [(kiro, 0x6816), (rin, 0x6824)] {
        assert_eq!(change(&mut world, session, 1, GUARDIANS), refusal(code));
        assert_eq!(take_down(&mut world, session, 1), refusal(code));
    }
    assert_eq!(take_down(&mut world, hero, 1), [1, 1, 0, 0, 0]);
    assert!(listed(&mut world, rin).is_empty());
    assert_eq!(take_down(&mut world, hero, 1), refusal(2));
}

/// The client asks for neither.
#[test]
fn an_entry_without_a_title_or_a_role_is_dropped() {
    let (mut world, [(hero, _), ..], _) = alone();
    let long = "x".repeat(201);
    for (seeks, title) in [
        (APPRENTICES, ""),
        (APPRENTICES, &*long),
        (0, "Come"),
        (5, "Come"),
    ] {
        let entry = form(0, seeks, title);
        send(&mut world, hero, AcademyMatchCreationRequest { entry });
        assert_eq!(testing::frames(&mut world, hero), []);
    }
    assert!(listed(&mut world, hero).is_empty());
}

/// A leader on its way to another place has not left the game.
#[test]
fn an_entry_goes_with_its_academy_and_with_its_leader() {
    let (mut world, [(hero, _), _, (rin, _)], _) = two();
    put_up(&mut world, hero, APPRENTICES);
    let uid = teleport(&mut world, hero, 969.0, 1419.0);
    assert_eq!(listed(&mut world, rin), [1]);
    days_go_by(&mut world, 7);
    disband(&mut world, hero);
    assert!(listed(&mut world, rin).is_empty());

    roster::found(&mut world, uid);
    put_up(&mut world, hero, APPRENTICES);
    depart(&mut world, uid);
    assert_eq!(listed(&mut world, rin), [2]);
    world.disconnect(hero);
    assert!(listed(&mut world, rin).is_empty());
}

/// The client says to delete the entry first.
#[test]
fn nobody_is_thrown_out_while_an_entry_is_up() {
    let (mut world, [(hero, _), ..], _) = two();
    days_go_by(&mut world, 1);
    put_up(&mut world, hero, GUARDIANS);
    expel(&mut world, hero, "Kiro");
    assert_eq!(told(&mut world, hero), [(0xB473, refusal(0x6829))]);
    take_down(&mut world, hero, 1);
    expel(&mut world, hero, "Kiro");
    assert_eq!(told(&mut world, hero), [gone(2, 2), (0xB473, vec![1])]);
}
