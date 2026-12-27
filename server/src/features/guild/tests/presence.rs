//! What a member and those around it are told while it comes and goes.

use packets::agent::chat::chat_type;
use packets::agent::party::PartyCreationRequest;
use packets::agent::prelude::ChatRequest;

use super::*;
use crate::features::testing::{enter, steps, teleport};

fn contains(body: &[u8], part: &[u8]) -> bool {
    body.windows(part.len()).any(|at| at == part)
}

/// Hero logs in: in the record it is not in the game yet, and then it is, as
/// in the captured logins of a master alone in its guild (`gf_guild`,
/// 2026-08-24) [V capture, peer vSRO: 16 of 16].
#[test]
fn a_member_that_logs_in_is_sent_its_guild() {
    let (mut world, [(hero, _), (kiro, _), _], _) = guild();
    world.disconnect(hero);
    let (hero, uid) = enter(&mut world, "Hero");
    let shown = tag(uid, true);
    let mut to_hero = stream(&[as_member(1, "Hero", true)]).to_vec();
    to_hero.extend([shown.clone(), there(1, true)]);
    assert_eq!(told(&mut world, hero), to_hero);
    assert_eq!(told(&mut world, kiro), [shown]);
}

/// A teleport gives Hero a new unique id, so its client is sent the record
/// again. It was in the game all along.
#[test]
fn a_member_that_teleports_is_sent_its_guild_again() {
    let (mut world, [(hero, _), ..], _) = guild();
    let uid = teleport(&mut world, hero, 969.0, 1419.0);
    let mut to_hero = stream(&[as_member(1, "Hero", false)]).to_vec();
    to_hero.push(tag(uid, true));
    assert_eq!(told(&mut world, hero), to_hero);
}

/// Who comes near a member is shown its guild in the spawn record (0x3015):
/// the name, the guild's number, no nickname and no crest, the number of its
/// union without a crest, and the two flags of the master, the peace before its
/// part in a siege.
#[test]
fn a_member_is_shown_with_its_guild() {
    let (mut world, [_, _, (rin, _)], _) = guild();
    roster::guild_mut(&mut world, 1).union = Some(9);
    world.disconnect(rin);
    let (rin, _) = enter(&mut world, "Rin");
    let name = [&text("OpenRoad")[..], &[1, 0, 0, 0]].concat();
    let union = [0, 0, 0, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0];
    let block = [&name[..], &union, &[1, 1]].concat();
    let frames = testing::frames(&mut world, rin);
    let with_guild = frames.iter().filter(|(_, body)| contains(body, &block));
    assert_eq!(with_guild.map(|f| f.0).collect::<Vec<_>>(), [0x3015]);
}

#[test]
fn the_members_hear_of_a_new_level() {
    let (mut world, [(hero, _), (kiro, kiro_uid), _], _) = two();
    world.player_mut(kiro_uid).unwrap().character.level = 21;
    steps(&mut world, 2);
    for session in [hero, kiro] {
        assert_eq!(told(&mut world, session), [change(2, 1, &[21])]);
    }
}

#[test]
fn the_members_hear_who_goes_out_of_the_game() {
    let (mut world, [(hero, _), (kiro, _), _], _) = two();
    world.disconnect(kiro);
    assert_eq!(told(&mut world, hero), [there(2, false)]);
}

/// Kiro's client gets the guild of Hero with the party's roster, and hears when
/// it is no more.
#[test]
fn a_party_is_told_the_guild_of_a_member() {
    let (mut world, [(hero, _), (kiro, kiro_uid), _], npc) = guild();
    let request = PartyCreationRequest {
        unique_id: kiro_uid,
        setup: 0,
    };
    send(&mut world, hero, request);
    answer(&mut world, kiro, &[1, 1]);
    let frames = testing::frames(&mut world, kiro);
    let roster = frames.iter().find(|(opcode, _)| *opcode == 0x3065);
    let roster = &roster.expect("Kiro is in a party").1;
    assert!(contains(roster, &text("OpenRoad")));

    disband(&mut world, hero, npc);
    steps(&mut world, 2);
    let frames = testing::frames(&mut world, kiro);
    assert!(frames.contains(&(0x3864, vec![6, 1, 0, 0, 0, 0x40, 0, 0])));
}

/// 0x7025 from `session`: `message` to the guild, the client's third line.
fn say(world: &mut World, session: SessionId, message: &str) {
    let line = ChatRequest {
        chat_type: chat_type::GUILD,
        chat_index: 3,
        receiver: None,
        message: message.to_owned(),
    };
    send(world, session, line);
}

/// The chat frames `session` was sent.
fn chat(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let mut frames = testing::frames(world, session);
    frames.retain(|(opcode, _)| [0xB025, 0x3026].contains(opcode));
    frames
}

/// Kiro's line reaches Hero and Kiro, whose client gets the acknowledgement
/// before it. Rin, who stands by, hears nothing.
#[test]
fn a_line_to_the_guild_is_heard_by_its_members() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], _) = two();
    say(&mut world, kiro, "Hallo");
    let line = (0x3026, b"\x05\x04\x00Kiro\x05\x00Hallo".to_vec());
    let to_kiro = [(0xB025, vec![1, 5, 3]), line.clone()];
    assert_eq!(chat(&mut world, kiro), to_kiro);
    assert_eq!(chat(&mut world, hero), [line]);
    assert_eq!(chat(&mut world, rin), []);
}

/// The code of a line without a union, for the one without a guild is not known
/// [U].
#[test]
fn a_line_without_a_guild_is_0x200b() {
    let (mut world, [_, (kiro, _), _], _) = guild();
    say(&mut world, kiro, "Hallo");
    let refused = (0xB025, vec![2, 0x0B, 0x20, 5, 3]);
    assert_eq!(chat(&mut world, kiro), [refused]);
}
