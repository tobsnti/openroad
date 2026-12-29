//! The local channel and the whisper in-process: who hears a line, and who is
//! told that nobody does.

use bytes::Bytes;
use packets::agent::chat::WhisperBlockAction::{self, Block, Unblock};
use packets::agent::chat::{WhisperBlockRequest, WhisperBlockResponse};
use packets::agent::prelude::ChatRequest;

use super::blocked::Blocked;
use super::flood::Spoken;
use super::{announce, have_say};
use crate::features::testing::{
    character, empty_shard, enter, frames, loading, npc, npc_row, on_store, own_record, send,
    shard, steps, teleport,
};
use crate::refdata::RefData;
use crate::set_gm_level;
use crate::store::{AccountId, Character, Position};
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

/// The account says which of the two local types a line is, whichever the client
/// asked for [F OpenVSRO, e404152d5], and the answer names that one: the vSRO
/// server did so for 3 of 3 lines that a game master's client sent as 1
/// [V capture, peer vSRO]. A game master is never silenced.
#[test]
fn a_game_masters_line_is_marked() {
    let cast = vec![standing("Op"), standing("Kiro")];
    let (mut world, cast) = shard(RefData::default(), |_| {}, cast);
    let [(a, op), (b, kiro)] = cast[..] else {
        panic!("two characters");
    };
    world.act(|world| assert!(set_gm_level(world, op, 1)));
    let mut marked = heard(op, "Hallo");
    marked.1[0] = 3;
    for asked in [1, 3] {
        send(&mut world, a, line(asked, 5, None, "Hallo"));
        let ack = (0xB025, vec![0x01, 0x03, 0x05]);
        assert_eq!(frames(&mut world, a), [marked.clone(), ack]);
        assert_eq!(frames(&mut world, b), [marked.clone()]);

        send(&mut world, b, line(asked, 5, None, "Hallo"));
        let ack = (0xB025, vec![0x01, 0x01, 0x05]);
        assert_eq!(frames(&mut world, b), [heard(kiro, "Hallo"), ack]);
        frames(&mut world, a);
    }
    assert_eq!(chatter(&mut world, a, 1, 20), [true; 20]);
}

/// A notice reaches everyone in the game, wherever, and names nobody. Who is no
/// game master may not give one [F OpenVSRO, e404152d5]. The operator may.
#[test]
fn a_notice_is_a_game_masters() {
    let mut far = standing("Far");
    far.position.region += 2;
    let cast = vec![standing("Op"), far, standing("Late")];
    let mut world = empty_shard(RefData::default(), |_| {}, cast);
    let (a, op) = enter(&mut world, "Op");
    let (b, _) = enter(&mut world, "Far");
    let c = loading(&mut world, "Late");
    for session in [a, b, c] {
        frames(&mut world, session);
    }
    send(&mut world, b, line(7, 4, None, "Hallo"));
    let refused = (0xB025, vec![0x02, 0x08, 0x20, 0x07, 0x04]);
    assert_eq!(frames(&mut world, b), [refused]);
    assert!(frames(&mut world, a).is_empty());

    world.act(|world| assert!(set_gm_level(world, op, 1)));
    send(&mut world, a, line(7, 5, None, "Hallo"));
    let notice = (0x3026, b"\x07\x05\x00Hallo".to_vec());
    let ack = (0xB025, vec![0x01, 0x07, 0x05]);
    assert_eq!(frames(&mut world, a), [ack, notice.clone()]);
    assert_eq!(frames(&mut world, b), [notice.clone()]);
    world.act(|world| announce(world, "Hallo".to_owned()));
    for session in [a, b] {
        assert_eq!(frames(&mut world, session), [notice.clone()]);
    }
    assert!(frames(&mut world, c).is_empty());
}

/// An NPC says a text by its key, as type 13 with its unique id, to whoever sees it. Witness:
/// [F OpenVSRO, e404152d5: CGObjChar::SendProxyChat].
#[test]
fn an_npc_says_a_text_to_whoever_sees_it() {
    let mut refdata = RefData::default();
    let smith = npc_row(2003, "NPC_CH_SMITH");
    refdata.add_characters(&smith).unwrap();
    let place = "2003\t25000\t990.0\t0.0\t1419.0\r\n";
    refdata.add_npcs(place).unwrap();
    let mut far = standing("Far");
    far.position.region += 2;
    let (mut world, cast) = shard(refdata, |_| {}, vec![standing("Hero"), far]);
    let [(a, _), (b, _)] = cast[..] else {
        panic!("two characters");
    };
    let mut line = vec![0x0D];
    line.extend(npc(&world, 2003).to_le_bytes());
    line.extend(b"\x08\x00SN_HALLO");
    world.act(|world| {
        assert!(have_say(world, 2003, "SN_HALLO"));
        assert!(!have_say(world, 2005, "SN_HALLO"));
    });
    assert_eq!(frames(&mut world, a), [(0x3026, line)]);
    assert!(frames(&mut world, b).is_empty());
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

/// The client of `session` blocks or unblocks `name`: the result it is told, and
/// the name.
fn change(
    world: &mut World,
    session: SessionId,
    action: WhisperBlockAction,
    name: &str,
) -> (u8, Option<String>) {
    let name = name.to_owned();
    send(world, session, WhisperBlockRequest { action, name });
    let sent = frames(world, session);
    let [(0xB30D, body)] = &sent[..] else {
        panic!("one answer, not {sent:?}");
    };
    let answer = WhisperBlockResponse::try_from(Bytes::copy_from_slice(body)).unwrap();
    assert_eq!(answer.action, action);
    (answer.result, answer.name)
}

/// Kiro blocks Hero, who is told that its whisper was heard all the same
/// [F OpenVSRO, e404152d5]. Nothing else changes: Kiro hears what Hero says
/// nearby, and Hero what Kiro whispers. A name with other capitals is not Hero's.
#[test]
fn a_blocked_character_whispers_to_nobody() {
    let cast = vec![standing("Hero"), standing("Kiro")];
    let (mut world, cast) = shard(RefData::default(), |_| {}, cast);
    let [(a, hero), (b, _)] = cast[..] else {
        panic!("two characters");
    };
    let whisper = |world: &mut World, speaker, hearer| {
        send(world, speaker, line(2, 6, Some(hearer), "psst"));
        let heard = (0xB025, vec![0x01, 0x02, 0x06]);
        assert_eq!(frames(world, speaker), [heard]);
    };
    let done = (0, Some("Hero".to_owned()));
    assert_eq!(change(&mut world, b, Block, "Hero"), done);
    whisper(&mut world, a, "Kiro");
    assert!(frames(&mut world, b).is_empty());
    whisper(&mut world, b, "Hero");
    assert_eq!(frames(&mut world, a).len(), 1);
    send(&mut world, a, line(1, 5, None, "Hallo"));
    assert_eq!(frames(&mut world, b), [heard(hero, "Hallo")]);
    frames(&mut world, a);

    assert_eq!(change(&mut world, b, Unblock, "Hero"), done);
    change(&mut world, b, Block, "hero");
    whisper(&mut world, a, "Kiro");
    assert_eq!(frames(&mut world, b).len(), 1);
}

/// The codes and their order are the original's [F OpenVSRO, e404152d5]. A name
/// with other capitals is another name, and one with a NUL would be the same in
/// the store.
#[test]
fn what_cannot_be_blocked_or_unblocked() {
    let (mut world, cast) = shard(RefData::default(), |_| {}, vec![standing("Hero")]);
    let (a, _) = cast[0];
    let mut told = |action, name: &str| change(&mut world, a, action, name).0;
    assert_eq!(told(Unblock, "Kiro"), 2);
    assert_eq!(told(Block, "Kiro"), 0);
    assert_eq!(told(Block, "Kiro"), 1);
    assert_eq!(told(Block, "kiro"), 0);
    assert_eq!(told(Block, "Hero"), 2);
    assert_eq!(told(Block, "hero"), 0);
    for name in ["", "Kiro\0", &"x".repeat(128)] {
        assert_eq!(told(Block, name), 4, "{name:?}");
    }
    assert_eq!(told(Block, &"x".repeat(127)), 0);
    for more in 4..20 {
        assert_eq!(told(Block, &format!("Nobody{more}")), 0);
    }
    assert_eq!(told(Block, "Kiro"), 1);
    assert_eq!(told(Block, "Hero"), 3);
    assert_eq!(told(Block, &"x".repeat(128)), 3);
    assert_eq!(told(Unblock, "kiro"), 0);
    assert_eq!(told(Unblock, "kiro"), 2);
    assert_eq!(told(Block, "Abel"), 0);
}

/// By name, each character its own, and whatever became of the server.
#[test]
fn the_blocked_names_come_with_the_record() {
    let cast = vec![standing("Hero"), standing("Kiro")];
    let (mut world, cast) = shard(RefData::default(), |_| {}, cast);
    let (a, _) = cast[0];
    let blocked = |world: &mut World, session| {
        let sent = frames(world, session);
        let extras = own_record(world, &sent).extras;
        extras.unwrap().blocked_whispers
    };
    for name in ["Zed", "Kiro", "Abel"] {
        change(&mut world, a, Block, name);
    }
    change(&mut world, a, Unblock, "Zed");
    teleport(&mut world, a, 969.0, 1419.0);
    assert_eq!(blocked(&mut world, a), ["Abel", "Kiro"]);
    // The teleport gave Hero another uid. The names go by its id in the store.
    change(&mut world, a, Block, "Ines");

    let mut world = on_store(world.take_store(), RefData::default(), |_| {});
    let (a, b) = (loading(&mut world, "Hero"), loading(&mut world, "Kiro"));
    assert_eq!(blocked(&mut world, a), ["Abel", "Ines", "Kiro"]);
    assert!(blocked(&mut world, b).is_empty());
}

/// The store would refuse to erase Hero with a row left.
#[test]
fn an_erased_character_blocks_nobody() {
    let (mut world, cast) = shard(RefData::default(), |_| {}, vec![standing("Hero")]);
    let (a, uid) = cast[0];
    change(&mut world, a, Block, "Kiro");
    let character = world.player(uid).unwrap().character.clone();
    world.disconnect(a);
    world.act(|world| world.erase_character(AccountId(1), &character));
    let world = on_store(world.take_store(), RefData::default(), |_| {});
    assert_eq!(world.state::<Blocked>().0.iter().count(), 0);
}
