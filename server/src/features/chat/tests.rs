//! The local channel and the whisper in-process: who hears a line, and who is
//! told that nobody does.

use bytes::Bytes;
use packets::agent::prelude::ChatRequest;

use super::flood::Spoken;
use crate::features::testing::{
    character, empty_shard, enter, frames, loading, send, shard, steps, teleport,
};
use crate::refdata::RefData;
use crate::store::{Character, Position};
use crate::tick::STEPS_PER_SECOND;
use crate::transport::MAX_BODY;
use crate::world::{SessionId, World};

fn standing(name: &str) -> Character {
    character(name, 969.0, 1419.0)
}

fn line(chat_type: u8, chat_index: u8, receiver: Option<&str>, message: &str) -> ChatRequest {
    ChatRequest {
        chat_type,
        chat_index,
        receiver: receiver.map(str::to_owned),
        message: message.to_owned(),
    }
}

/// 0x3026 for `text` of the character `uid` in the local channel.
fn heard(uid: u32, text: &str) -> (u16, Vec<u8>) {
    let mut body = vec![0x01];
    body.extend(uid.to_le_bytes());
    body.extend((text.len() as u16).to_le_bytes());
    body.extend(text.as_bytes());
    (0x3026, body)
}

/// A line said in the local channel reaches the speaker and whoever sees it,
/// as 0x3026 with the speaker's id, and the speaker then gets the
/// acknowledgement with its index; a character out of sight hears nothing.
#[test]
fn a_line_said_is_heard_by_whoever_sees_the_speaker() {
    let mut far = standing("Far");
    far.position = Position {
        region: far.position.region + 2,
        ..far.position
    };
    let cast = vec![standing("Hero"), standing("Kiro"), far];
    let (mut world, cast) = shard(RefData::default(), |_| {}, cast);
    let [(a, hero), (b, _), (c, _)] = cast[..] else {
        panic!("three characters");
    };
    send(&mut world, a, line(1, 5, None, "Hallo"));
    let ack = (0xB025, vec![0x01, 0x01, 0x05]);
    assert_eq!(frames(&mut world, a), [heard(hero, "Hallo"), ack]);
    assert_eq!(frames(&mut world, b), [heard(hero, "Hallo")]);
    assert!(frames(&mut world, c).is_empty());
}

/// Of a long line 128 characters are passed on, and "..." behind them
/// [F OpenVSRO, e404152d5]. The longest a frame can bring ended the world for
/// everybody once: its 0x3026 is longer than the request and fitted no frame.
#[test]
fn a_long_line_is_cut() {
    let (mut world, cast) = shard(RefData::default(), |_| {}, vec![standing("Hero")]);
    let (a, hero) = cast[0];
    let mut said = |text: &str| {
        send(&mut world, a, line(1, 5, None, text));
        frames(&mut world, a).swap_remove(0)
    };
    let whole = "ä".repeat(128);
    assert_eq!(said(&whole), heard(hero, &whole));
    let longest = "ä".repeat((MAX_BODY - 4) / 2);
    assert_eq!(said(&longest), heard(hero, &format!("{whole}...")));
}

/// A whisper reaches the one it names, wherever that is, with the speaker's
/// name, and the speaker only gets the acknowledgement
/// [V capture, peer vSRO: 4 of 4]. Nobody else hears it, near the speaker or
/// near the one it names.
#[test]
fn a_whisper_reaches_the_one_it_names() {
    let mut far = standing("Far");
    far.position.region += 2;
    let cast = vec![standing("Hero"), standing("Kiro"), far];
    let (mut world, cast) = shard(RefData::default(), |_| {}, cast);
    let [(a, _), (b, _), (c, _)] = cast[..] else {
        panic!("three characters");
    };
    let psst = (0x3026, b"\x02\x04\x00Hero\x04\x00psst".to_vec());
    for (name, named, other) in [("Far", c, b), ("Kiro", b, c)] {
        send(&mut world, a, line(2, 6, Some(name), "psst"));
        assert_eq!(frames(&mut world, a), [(0xB025, vec![0x01, 0x02, 0x06])]);
        assert_eq!(frames(&mut world, named), [psst.clone()]);
        assert!(frames(&mut world, other).is_empty());
    }
}

/// A whisper nobody hears: the speaker is told that there is no such character
/// in the game, by its exact name, or that it said nothing. One to itself
/// succeeds [F OpenVSRO, e404152d5].
#[test]
fn a_whisper_that_reaches_nobody() {
    let cast = vec![standing("Hero"), standing("Kiro"), standing("Late")];
    let mut world = empty_shard(RefData::default(), |_| {}, cast);
    let (a, _) = enter(&mut world, "Hero");
    let (b, _) = enter(&mut world, "Kiro");
    let c = loading(&mut world, "Late");
    for session in [a, b, c] {
        frames(&mut world, session);
    }
    let not_found = vec![0x02, 0x03, 0x00, 0x02, 0x06];
    for (name, text, answer) in [
        ("Nobody", "psst", not_found.clone()),
        ("kiro", "psst", not_found.clone()),
        ("Late", "psst", not_found),
        ("Kiro", "", vec![0x02, 0x07, 0x20, 0x02, 0x06]),
        ("Hero", "psst", vec![0x01, 0x02, 0x06]),
    ] {
        send(&mut world, a, line(2, 6, Some(name), text));
        assert_eq!(frames(&mut world, a), [(0xB025, answer)], "{name}: {text}");
    }
    assert!(frames(&mut world, b).is_empty());
    assert!(frames(&mut world, c).is_empty());
}

/// Says a line in the local channel every `apart` steps, `lines` in all: which
/// of them were heard.
fn chatter(world: &mut World, session: SessionId, apart: u64, lines: usize) -> Vec<bool> {
    let mut heard = Vec::new();
    for _ in 0..lines {
        send(world, session, line(1, 5, None, "Hallo"));
        let sent = frames(world, session);
        heard.push(sent.iter().any(|(opcode, _)| *opcode == 0x3026));
        steps(world, apart);
    }
    heard
}

/// The fourth line within 4 s is not heard, nor is any other for 10 s. The
/// first is answered with 0x302D and the time, the others with 0x200D
/// [F OpenVSRO, e404152d5]. A whisper is heard all the same. After that the
/// lines are counted anew: the sixth within 10 s is one too many as well.
#[test]
fn who_floods_the_local_channel_is_silenced() {
    let cast = vec![standing("Hero"), standing("Kiro")];
    let (mut world, cast) = shard(RefData::default(), |_| {}, cast);
    let [(a, _), (b, _)] = cast[..] else {
        panic!("two characters");
    };
    assert_eq!(chatter(&mut world, a, 40, 3), [true; 3]);
    frames(&mut world, b);
    send(&mut world, a, line(1, 5, None, "Hallo"));
    assert_eq!(frames(&mut world, a), [(0x302D, vec![10])]);
    steps(&mut world, 10 * STEPS_PER_SECOND - 1);
    send(&mut world, a, line(1, 6, None, "Hallo"));
    let silenced = (0xB025, vec![0x02, 0x0D, 0x20, 0x01, 0x06]);
    assert_eq!(frames(&mut world, a), [silenced]);
    assert!(frames(&mut world, b).is_empty());
    send(&mut world, a, line(2, 7, Some("Kiro"), "psst"));
    assert_eq!(frames(&mut world, b).len(), 1);
    frames(&mut world, a);
    steps(&mut world, 1);
    let heard = chatter(&mut world, a, 60, 6);
    assert_eq!(heard, [true, true, true, true, true, false]);
}

/// Who takes a little longer for four lines, or for six, is never silenced,
/// but no less so for it once it begins to flood.
#[test]
fn who_takes_its_time_is_heard() {
    let cast = vec![standing("Hero"), standing("Kiro")];
    let (mut world, cast) = shard(RefData::default(), |_| {}, cast);
    let [(a, _), (b, _)] = cast[..] else {
        panic!("two characters");
    };
    assert_eq!(chatter(&mut world, a, 41, 4), [true; 4]);
    assert_eq!(chatter(&mut world, b, 61, 20), [true; 20]);
    assert_eq!(chatter(&mut world, b, 1, 4), [true, true, true, false]);
}

/// What a character said is forgotten when it leaves.
#[test]
fn who_leaves_starts_anew() {
    let (mut world, cast) = shard(RefData::default(), |_| {}, vec![standing("Hero")]);
    let (a, _) = cast[0];
    chatter(&mut world, a, 1, 4);
    teleport(&mut world, a, 969.0, 1419.0);
    assert!(world.state::<Spoken>().0.is_empty());
    frames(&mut world, a);
    assert_eq!(chatter(&mut world, a, 1, 1), [true]);
}

/// A client loading the world crashes on a chat frame before its own 0x3012
/// [V original handler], so a line said nearby while it loads does not reach
/// it, neither then nor once it is in the game.
#[test]
fn a_client_loading_the_world_does_not_hear_a_line() {
    let cast = vec![standing("Hero"), standing("Kiro")];
    let mut world = empty_shard(RefData::default(), |_| {}, cast);
    let (a, _) = enter(&mut world, "Hero");
    let b = loading(&mut world, "Kiro");
    frames(&mut world, b);
    send(&mut world, a, line(1, 1, None, "Hallo"));
    assert!(frames(&mut world, b).is_empty());
    world.receive(b, 0x3012, Bytes::new());
    let sent = frames(&mut world, b);
    assert!(sent.iter().any(|(opcode, _)| *opcode == 0x3015), "Hero");
    assert!(sent.iter().all(|(opcode, _)| *opcode != 0x3026), "no chat");
}
