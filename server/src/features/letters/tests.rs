//! Letters in-process: who gets one, what the clients are told, and what a later
//! server has of them.

use std::sync::Arc;

use packets::agent::chat::{WhisperBlockAction, WhisperBlockRequest};
use packets::agent::friend::FriendUpdate;
use packets::agent::letter::{
    LetterDeleteRequest, LetterDeleteResponse, LetterEntry, LetterListRequest, LetterListResponse,
    LetterReadRequest, LetterReadResponse, LetterSendRequest, LetterSendResponse,
};
use packets::Packet;

use super::mailbox::{deliver, Letter, Letters};
use crate::clock::{server_time, unix_now};
use crate::features::testing::{
    arrive, character, depart, enter, frames, on_store, send, teleport, wire, MODEL,
};
use crate::refdata::RefData;
use crate::store::{AccountId, MemoryStore};
use crate::world::{SessionId, World};

type Frame = (u16, Vec<u8>);

/// Hero and Kiro are in the game, and Rin is not. Their ids in the store are 1
/// to 3 and their JIDs 2 to 4.
fn town() -> (World, SessionId, SessionId) {
    let mut store = MemoryStore::default();
    store.add_account("nobody", "", vec![]);
    for name in ["Hero", "Kiro", "Rin"] {
        store.add_account(name, "", vec![character(name, 969.0, 1419.0)]);
    }
    let mut world = on_store(Arc::new(store), RefData::default(), |_| {});
    let [hero, kiro] = ["Hero", "Kiro"].map(|name| enter(&mut world, name).0);
    for session in [hero, kiro] {
        world.take_frames(session);
    }
    (world, hero, kiro)
}

/// The next server, after this one ended without a logout.
fn restart(mut world: World) -> World {
    on_store(world.take_store(), RefData::default(), |_| {})
}

/// Kiro gets letters from Hero, one for each of these minutes.
fn letters(world: &mut World, minutes: std::ops::Range<u64>) {
    for minute in minutes {
        let letter = Letter {
            sender: "Hero".into(),
            ref_id: MODEL,
            sent: at(minute),
            text: format!("Letter {minute}"),
            is_read: false,
        };
        world.act(|world| deliver(world, 2, letter));
    }
}

fn at(minute: u64) -> u64 {
    1_800_000_000 + 60 * minute
}

/// The frames about letters `session` was sent.
fn told(world: &mut World, session: SessionId) -> Vec<Frame> {
    let mut frames = frames(world, session);
    let letters = [0xB30B, 0xB308, 0xB30A, 0xB309, 0x3B07];
    frames.retain(|(opcode, _)| letters.contains(opcode));
    frames
}

/// What `session` is told on `request`.
fn answer(world: &mut World, session: SessionId, request: impl Into<Packet>) -> Vec<Frame> {
    send(world, session, request);
    told(world, session)
}

fn write(world: &mut World, session: SessionId, receiver: &str, text: &str) -> Vec<Frame> {
    let (receiver, text) = (receiver.into(), text.into());
    answer(world, session, LetterSendRequest { receiver, text })
}

fn sent() -> Vec<Frame> {
    vec![wire(LetterSendResponse::Sent)]
}

fn not_sent(code: u16) -> Vec<Frame> {
    vec![wire(LetterSendResponse::Refused { code })]
}

/// 0x3B07 of the letter of this minute.
fn news(minute: u64) -> Frame {
    wire(FriendUpdate::Letter {
        sender: "Hero".into(),
        char_model: MODEL,
        sent: server_time(at(minute)),
    })
}

fn unread(count: u8) -> Frame {
    wire(FriendUpdate::UnreadLetters { count })
}

/// 0xB30B with the letters of these minutes, and whether each is read.
fn list(letters: &[(u64, bool)]) -> Vec<Frame> {
    let entry = |(minute, is_read): &(u64, bool)| LetterEntry {
        sender: "Hero".into(),
        char_model: MODEL,
        sent: server_time(at(*minute)),
        is_read: *is_read,
    };
    let letters = letters.iter().map(entry).collect();
    vec![wire(LetterListResponse::Letters { letters })]
}

/// 0xB308 with the letter of this minute.
fn text(index: u8, minute: u64) -> Vec<Frame> {
    let text = format!("Letter {minute}");
    vec![wire(LetterReadResponse::Text { index, text })]
}

/// Kiro hears of the letter when it comes, and its list has the same date. Its
/// name was written without the capital.
#[test]
fn a_letter_reaches_who_is_in_the_game() {
    let (mut world, hero, kiro) = town();
    let before = unix_now();
    assert_eq!(write(&mut world, hero, "kiro", "To the gate!"), sent());
    let letter = world.state::<Letters>().of(2).next().unwrap().clone();
    assert!((before..=unix_now()).contains(&letter.sent));
    let entry = LetterEntry {
        sender: "Hero".into(),
        char_model: MODEL,
        sent: server_time(letter.sent),
        is_read: false,
    };
    let news = FriendUpdate::Letter {
        sender: entry.sender.clone(),
        char_model: entry.char_model,
        sent: entry.sent,
    };
    assert_eq!(told(&mut world, kiro), [wire(news)]);
    let letters = vec![entry];
    assert_eq!(
        answer(&mut world, kiro, LetterListRequest),
        [wire(LetterListResponse::Letters { letters })]
    );
    let text = "To the gate!".into();
    assert_eq!(
        answer(&mut world, kiro, LetterReadRequest { index: 0 }),
        [wire(LetterReadResponse::Text { index: 0, text })]
    );
}

/// Rin comes into the game of a later server. A teleport is no login, and with
/// all letters read there is nothing to tell.
#[test]
fn a_letter_waits_for_who_is_not_there() {
    let (mut world, hero, _) = town();
    for text in ["One", "Two"] {
        assert_eq!(write(&mut world, hero, "Rin", text), sent());
    }
    let mut world = restart(world);
    for (index, count) in [(0, 2), (1, 1)] {
        let (rin, _) = enter(&mut world, "Rin");
        assert_eq!(told(&mut world, rin), [unread(count)]);
        teleport(&mut world, rin, 969.0, 1419.0);
        assert_eq!(told(&mut world, rin), []);
        answer(&mut world, rin, LetterReadRequest { index });
        world.disconnect(rin);
    }
    let (rin, _) = enter(&mut world, "Rin");
    assert_eq!(told(&mut world, rin), []);
}

#[test]
fn a_letter_is_read_once_its_text_was_asked_for() {
    let (mut world, _, kiro) = town();
    assert_eq!(answer(&mut world, kiro, LetterListRequest), list(&[]));
    letters(&mut world, 0..2);
    assert_eq!(told(&mut world, kiro), [news(0), news(1)]);
    let request = LetterReadRequest { index: 1 };
    assert_eq!(answer(&mut world, kiro, request), text(1, 1));
    let expected = list(&[(0, false), (1, true)]);
    assert_eq!(answer(&mut world, kiro, LetterListRequest), expected);
    let mut world = restart(world);
    let (kiro, _) = enter(&mut world, "Kiro");
    assert_eq!(told(&mut world, kiro), [unread(1)]);
    assert_eq!(answer(&mut world, kiro, LetterListRequest), expected);
}

/// The ones behind it move up, and the next one that comes is the last again.
#[test]
fn a_letter_is_deleted() {
    let (mut world, _, kiro) = town();
    letters(&mut world, 0..4);
    told(&mut world, kiro);
    let deleted = wire(LetterDeleteResponse::Deleted { index: 1 });
    let request = LetterDeleteRequest { index: 1 };
    assert_eq!(answer(&mut world, kiro, request), [deleted]);
    let request = LetterReadRequest { index: 1 };
    assert_eq!(answer(&mut world, kiro, request), text(1, 2));
    let mut world = restart(world);
    let (kiro, _) = enter(&mut world, "Kiro");
    letters(&mut world, 4..5);
    told(&mut world, kiro);
    let expected = list(&[(0, false), (2, true), (3, false), (4, false)]);
    assert_eq!(answer(&mut world, kiro, LetterListRequest), expected);
}

/// 20 places are there, and one letter.
#[test]
fn a_place_without_a_letter() {
    let (mut world, _, kiro) = town();
    letters(&mut world, 0..1);
    told(&mut world, kiro);
    for (index, code) in [(1, 0x6412), (19, 0x6412), (20, 0x6411), (255, 0x6411)] {
        let refused = wire(LetterReadResponse::Refused { code });
        let request = LetterReadRequest { index };
        assert_eq!(answer(&mut world, kiro, request), [refused]);
        let refused = wire(LetterDeleteResponse::Refused { code });
        let request = LetterDeleteRequest { index };
        assert_eq!(answer(&mut world, kiro, request), [refused]);
    }
    assert_eq!(
        answer(&mut world, kiro, LetterListRequest),
        list(&[(0, false)])
    );
}

/// The first thing that is wrong is what the sender hears of, and Kiro hears
/// nothing.
#[test]
fn a_letter_that_cannot_be_sent() {
    let (mut world, hero, kiro) = town();
    let (longest, longer) = ("x".repeat(1000), "x".repeat(1001));
    for (receiver, text, code) in [
        ("", "", 3),
        ("Nobody", "", 0x6410),
        ("Kiro", longer.as_str(), 0x6410),
        ("Nobody", longest.as_str(), 0x640D),
    ] {
        assert_eq!(write(&mut world, hero, receiver, text), not_sent(code));
    }
    assert_eq!(told(&mut world, kiro), []);
    letters(&mut world, 0..19);
    assert_eq!(write(&mut world, hero, "Kiro", &longest), sent());
    assert_eq!(told(&mut world, kiro).len(), 20);
    assert_eq!(write(&mut world, hero, "Kiro", "Hi"), not_sent(0x6414));
    assert_eq!(told(&mut world, kiro), []);
    answer(&mut world, kiro, LetterDeleteRequest { index: 0 });
    assert_eq!(write(&mut world, hero, "Kiro", "Hi"), sent());
}

/// Kiro keeps Hero from whispering to it, and from nothing else
/// [F OpenVSRO, e404152d5].
#[test]
fn a_blocked_character_can_still_write() {
    let (mut world, hero, kiro) = town();
    let (action, name) = (WhisperBlockAction::Block, "Hero".into());
    send(&mut world, kiro, WhisperBlockRequest { action, name });
    assert_eq!(write(&mut world, hero, "Kiro", "Sorry!"), sent());
    assert_eq!(told(&mut world, kiro).len(), 1);
}

/// A client that loads a place takes no frame, and has asked for its list
/// before. It is told afterwards of what came, and only once.
#[test]
fn a_letter_comes_during_a_teleport() {
    let (mut world, _, kiro) = town();
    letters(&mut world, 0..1);
    assert_eq!(told(&mut world, kiro), [news(0)]);
    let uid = world.uid(kiro).unwrap();
    depart(&mut world, uid);
    letters(&mut world, 1..3);
    assert_eq!(told(&mut world, kiro), []);
    let uid = arrive(&mut world, kiro);
    assert_eq!(told(&mut world, kiro), [news(1), news(2)]);
    depart(&mut world, uid);
    arrive(&mut world, kiro);
    assert_eq!(told(&mut world, kiro), []);
}

/// Kiro logs out on the way, and what comes next is a login like any other.
#[test]
fn a_teleport_that_never_ends() {
    let (mut world, _, kiro) = town();
    let uid = world.uid(kiro).unwrap();
    depart(&mut world, uid);
    letters(&mut world, 0..1);
    world.disconnect(kiro);
    let (kiro, _) = enter(&mut world, "Kiro");
    assert_eq!(told(&mut world, kiro), [unread(1)]);
}

/// The store would refuse to erase Kiro with a letter left. The one it wrote
/// stays with Hero, and nobody can write to it any more.
#[test]
fn an_erased_character() {
    let (mut world, hero, kiro) = town();
    letters(&mut world, 0..1);
    write(&mut world, kiro, "Hero", "Farewell");
    let uid = world.uid(kiro).unwrap();
    let character = world.player(uid).unwrap().character.clone();
    world.disconnect(kiro);
    world.act(|world| world.erase_character(AccountId(3), &character));
    told(&mut world, hero);
    assert_eq!(write(&mut world, hero, "Kiro", "Hi"), not_sent(0x640D));
    let mut world = restart(world);
    assert_eq!(world.state::<Letters>().of(2).count(), 0);
    let (hero, _) = enter(&mut world, "Hero");
    assert_eq!(told(&mut world, hero), [unread(1)]);
}
