//! The local channel in-process: who hears a line.

use bytes::Bytes;
use packets::agent::prelude::ChatRequest;

use crate::features::testing::{character, empty_shard, enter, frames, loading, send, shard};
use crate::refdata::RefData;
use crate::store::{Character, Position};
use crate::transport::MAX_BODY;
use crate::world::{Event, Reason};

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

/// A line said in the local channel reaches the speaker and whoever sees it,
/// as 0x3026 with the speaker's id, and the speaker then gets the
/// acknowledgement with its index; a character out of sight hears nothing,
/// and a whisper is not handled yet.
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
    let mut said = vec![0x01];
    said.extend(hero.to_le_bytes());
    said.extend(b"\x05\x00Hallo");
    let heard = (0x3026, said);
    let ack = (0xB025, vec![0x01, 0x01, 0x05]);
    assert_eq!(frames(&mut world, a), [heard.clone(), ack]);
    assert_eq!(frames(&mut world, b), [heard]);
    assert!(frames(&mut world, c).is_empty());

    send(&mut world, a, line(2, 6, Some("Kiro"), "psst"));
    assert!(frames(&mut world, b).is_empty());
    let rejected = world.take_events();
    assert!(
        matches!(
            rejected[..],
            [Event::Rejected {
                opcode: 0x7025,
                reason: Reason::NotHandled,
                ..
            }]
        ),
        "{rejected:?}"
    );
}

/// The longest line a frame can bring is refused. Its 0x3026 is three bytes
/// longer than the request and fits no frame, which ended the world for
/// everybody.
#[test]
fn a_line_too_long_to_pass_on_is_refused() {
    let cast = vec![standing("Hero"), standing("Kiro")];
    let (mut world, cast) = shard(RefData::default(), |_| {}, cast);
    let [(a, _), (b, _)] = cast[..] else {
        panic!("two characters");
    };
    send(&mut world, a, line(1, 5, None, &"a".repeat(MAX_BODY - 4)));
    assert!(frames(&mut world, a).is_empty());
    assert!(frames(&mut world, b).is_empty());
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
