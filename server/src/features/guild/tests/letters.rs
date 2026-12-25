//! One letter to many (0x730C): whom a member may write to, and who gets it.

use packets::agent::letter::letter_group::{GUILD, UNION};
use packets::agent::letter::{
    LetterFailure, LetterGroupRequest, LetterGroupResponse, LetterListRequest, LetterReadRequest,
    LetterReadResponse, LONGEST_LETTER, MOST_LETTERS,
};

use super::*;
use crate::features::testing::{enter, wire};

/// [`two`], whose guild is at `level`.
fn at_level(level: u8) -> (World, [(SessionId, u32); 3]) {
    let (mut world, cast, _) = two();
    roster::guild_mut(&mut world, 1).level = level;
    (world, cast)
}

/// What `session` is told on 0x730C.
fn write(
    world: &mut World,
    session: SessionId,
    kind: u8,
    receivers: &[&str],
    text: &str,
) -> Vec<(u16, Vec<u8>)> {
    let receivers = receivers.iter().map(|name| name.to_string()).collect();
    let text = text.to_owned();
    let request = LetterGroupRequest {
        kind,
        receivers,
        text,
    };
    send(world, session, request);
    let mut frames = testing::frames(world, session);
    frames.retain(|(opcode, _)| *opcode == 0xB30C);
    frames
}

/// 0xB30C: all got the letter but these.
fn all_but(failed: &[(&str, u16)]) -> [(u16, Vec<u8>); 1] {
    let failure = |&(receiver, code): &(&str, u16)| LetterFailure {
        receiver: receiver.to_owned(),
        code,
    };
    let failed = failed.iter().map(failure).collect();
    [wire(LetterGroupResponse::Sent { failed })]
}

/// 0xB30C: nobody got it.
fn not_sent(code: u16) -> [(u16, Vec<u8>); 1] {
    [(0xB30C, refusal(code))]
}

/// How many letters the character of `session` has.
fn letters(world: &mut World, session: SessionId) -> u8 {
    send(world, session, LetterListRequest);
    let frames = testing::frames(world, session);
    let list = frames.iter().find(|(opcode, _)| *opcode == 0xB30B);
    list.expect("the list is sent").1[1]
}

/// Kiro is not in the game. Rin is not in the guild, and Hero is not told that
/// it gets nothing.
#[test]
fn a_letter_goes_to_members() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)]) = at_level(3);
    world.disconnect(kiro);
    let receivers = ["kiro", "Rin", "Hero"];
    let told = write(&mut world, hero, GUILD, &receivers, "To the gate!");
    assert_eq!(told, all_but(&[]));
    let (kiro, _) = enter(&mut world, "Kiro");
    for (session, count) in [(hero, 1), (kiro, 1), (rin, 0)] {
        assert_eq!(letters(&mut world, session), count);
    }
    send(&mut world, kiro, LetterReadRequest { index: 0 });
    let text = "To the gate!".to_owned();
    let read = wire(LetterReadResponse::Text { index: 0, text });
    assert_eq!(testing::frames(&mut world, kiro), [read]);
}

/// For the union any name does, and one that stands there twice gets two. The
/// answer has the others by the alphabet, each once: nobody is called Abel or
/// Zoe, and Kiro has all the letters it can have.
#[test]
fn the_answer_says_who_gets_no_letter() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)]) = at_level(4);
    let told = write(&mut world, hero, UNION, &["Kiro"; MOST_LETTERS], "Hi");
    assert_eq!(told, all_but(&[]));
    let receivers = ["Zoe", "Rin", "Kiro", "Zoe", "Abel"];
    let told = write(&mut world, hero, UNION, &receivers, "Hi");
    let failed = [("Abel", 0x640D), ("Kiro", 0x6414), ("Zoe", 0x640D)];
    assert_eq!(told, all_but(&failed));
    assert_eq!(letters(&mut world, kiro), 20);
    assert_eq!(letters(&mut world, rin), 1);
}

/// Rin has no guild. The members can be written to from level 3 on and the union
/// from level 4 on, and there is no third group.
#[test]
fn who_cannot_write_to_many_is_told_why() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)]) = at_level(1);
    let tries = [
        (5, rin, GUILD, 0x6416),
        (5, rin, UNION, 0x6416),
        (2, hero, GUILD, 0x6415),
        (3, hero, UNION, 0x6415),
        (5, hero, 3, 5),
    ];
    for (level, session, kind, code) in tries {
        roster::guild_mut(&mut world, 1).level = level;
        let told = write(&mut world, session, kind, &["Kiro"], "Hi");
        assert_eq!(told, not_sent(code));
    }
    assert_eq!(letters(&mut world, kiro), 0);
}

/// Of the first letter's receivers none is in the guild.
#[test]
fn a_letter_to_many_that_cannot_be_sent() {
    let (mut world, [(hero, _), (kiro, _), _]) = at_level(4);
    let too_long = "a".repeat(LONGEST_LETTER + 1);
    let tries = [
        (GUILD, vec!["Rin"], "Hi", 3),
        (UNION, vec![], "Hi", 3),
        (UNION, vec!["Kiro", ""], "Hi", 3),
        (GUILD, vec!["Kiro"], "", 0x6410),
        (GUILD, vec!["Kiro"], &too_long, 0x6410),
    ];
    for (kind, receivers, text, code) in tries {
        let told = write(&mut world, hero, kind, &receivers, text);
        assert_eq!(told, not_sent(code));
    }
    assert_eq!(letters(&mut world, kiro), 0);
}
