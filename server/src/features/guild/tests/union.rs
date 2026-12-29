//! Guild unions: which guild comes in, which goes, and who hears of it.

use packets::agent::chat::chat_type;
use packets::agent::guild_union::{UnionExpelRequest, UnionInviteRequest, UnionLeaveRequest};

use super::master::hand_over;
use super::points::raise;
use super::*;
use crate::features::guild::roster::Guilds;
use crate::features::testing::enter;

/// Hero, Kiro and Rin, the first `count` of them, are each the master of a guild at
/// level 2: 1, `OpenRoad`, 2, `Wolves`, and 3, `Ravens`.
pub(super) fn masters(count: usize) -> (World, [(SessionId, u32); 3], u32) {
    let (mut world, cast, npc) = guild();
    for (at, name) in ["OpenRoad", "Wolves", "Ravens"].into_iter().enumerate() {
        if (1..count).contains(&at) {
            select(&mut world, cast[at].0, npc);
            found(&mut world, cast[at].0, npc, name);
        }
    }
    for number in 1..=count {
        roster::guild_mut(&mut world, number as u32).level = 2;
    }
    drop_frames(&mut world, &cast);
    (world, cast, npc)
}

/// The guild of the first of `cast` has those of the others in its union.
fn ally(world: &mut World, cast: &[(SessionId, u32)]) {
    for &(session, uid) in &cast[1..] {
        ask(world, cast[0].0, uid);
        answer(world, session, &[1, 1]);
    }
    drop_frames(world, cast);
}

/// [`masters`] of three guilds, with the first `count` in a union.
pub(super) fn union_of(count: usize) -> (World, [(SessionId, u32); 3], u32) {
    let (mut world, cast, npc) = masters(3);
    ally(&mut world, &cast[..count]);
    (world, cast, npc)
}

/// 0x70FB from `session`: ask the guild of the character `target` into the
/// union.
fn ask(world: &mut World, session: SessionId, target: u32) {
    let request = UnionInviteRequest {
        target_unique_id: target,
    };
    send(world, session, request);
}

/// Guild `number` as a union has it: at level 2, with its master alone.
fn in_union(number: u8) -> Vec<u8> {
    let (name, master) = match number {
        1 => ("OpenRoad", "Hero"),
        2 => ("Wolves", "Kiro"),
        _ => ("Ravens", "Rin"),
    };
    let head = [&[number, 0, 0, 0][..], &text(name), &[2]].concat();
    [&head[..], &text(master), &1907u32.to_le_bytes(), &[1]].concat()
}

/// 0x3102: the union that guild 1 is the master of, with these guilds.
fn union(numbers: &[u8]) -> (u16, Vec<u8>) {
    let head = [1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, numbers.len() as u8];
    let guilds = numbers.iter().flat_map(|number| in_union(*number));
    (0x3102, head.into_iter().chain(guilds).collect())
}

/// 0x38F5 type 18: guild `number` left (1) or was thrown out (2).
fn lost(reason: u8, number: u8) -> (u16, Vec<u8>) {
    (0x38F5, vec![18, reason, number, 0, 0, 0])
}

/// 0x38F5 type 18: the union is no more.
fn dissolved() -> (u16, Vec<u8>) {
    (0x38F5, vec![18, 3])
}

/// Nobody founds a union. Who asked gets no answer but the union.
#[test]
fn the_first_yes_makes_a_union() {
    let (mut world, [(hero, hero_uid), (kiro, kiro_uid), (rin, _)], _) = masters(3);
    ask(&mut world, hero, kiro_uid);
    let question = [&[6][..], &hero_uid.to_le_bytes()].concat();
    assert_eq!(told(&mut world, kiro), [(0x3080, question)]);
    answer(&mut world, kiro, &[1, 1]);
    assert_eq!(told(&mut world, hero), [union(&[1, 2])]);
    assert_eq!(told(&mut world, kiro), [union(&[1, 2])]);
    assert_eq!(told(&mut world, rin), []);
}

/// The new guild gets the whole union, the others get the new guild.
#[test]
fn one_more_guild_comes_in() {
    let (mut world, [(hero, _), (kiro, _), (rin, rin_uid)], _) = union_of(2);
    ask(&mut world, hero, rin_uid);
    told(&mut world, rin);
    answer(&mut world, rin, &[1, 1]);
    let joined = (0x38F5, [&[13][..], &in_union(3)].concat());
    assert_eq!(told(&mut world, hero), [joined.clone()]);
    assert_eq!(told(&mut world, kiro), [joined]);
    assert_eq!(told(&mut world, rin), [union(&[1, 2, 3])]);
}

/// All hear it, the guild that goes too. With the last but one the union ends.
#[test]
fn a_guild_leaves_its_union() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], _) = union_of(3);
    let yes = (0xB0FC, vec![1]);
    send(&mut world, rin, UnionLeaveRequest);
    assert_eq!(told(&mut world, rin), [lost(1, 3), yes.clone()]);
    assert_eq!(told(&mut world, kiro), [lost(1, 3)]);
    assert_eq!(told(&mut world, hero), [lost(1, 3)]);
    send(&mut world, kiro, UnionLeaveRequest);
    assert_eq!(told(&mut world, kiro), [dissolved(), yes]);
    assert_eq!(told(&mut world, hero), [dissolved()]);
    assert_eq!(told(&mut world, rin), []);
}

/// It may throw itself out, which is no different [F OpenVSRO, 3fd41c714].
#[test]
fn a_union_ends_with_its_master_guild() {
    for expels in [false, true] {
        let (mut world, [(hero, _), (kiro, _), (rin, _)], _) = union_of(3);
        let yes = if expels {
            send(&mut world, hero, UnionExpelRequest { guild_id: 1 });
            (0xB0FD, vec![1])
        } else {
            send(&mut world, hero, UnionLeaveRequest);
            (0xB0FC, vec![1])
        };
        assert_eq!(told(&mut world, hero), [dissolved(), yes]);
        assert_eq!(told(&mut world, kiro), [dissolved()]);
        assert_eq!(told(&mut world, rin), [dissolved()]);
    }
}

#[test]
fn the_master_throws_a_guild_out() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], _) = union_of(3);
    send(&mut world, hero, UnionExpelRequest { guild_id: 2 });
    assert_eq!(told(&mut world, hero), [lost(2, 2), (0xB0FD, vec![1])]);
    assert_eq!(told(&mut world, kiro), [lost(2, 2)]);
    assert_eq!(told(&mut world, rin), [lost(2, 2)]);
}

#[track_caller]
fn not_asked(world: &mut World, session: SessionId, target: u32, code: u16) {
    ask(world, session, target);
    let refused = (0xB0FB, refusal(code));
    assert_eq!(told(world, session), [refused], "{code:#06X}");
}

#[test]
fn who_cannot_ask_a_guild_in_is_told_why() {
    let (mut world, [(hero, hero_uid), (kiro, kiro_uid), (rin, rin_uid)], npc) = two();
    not_asked(&mut world, rin, hero_uid, 0x4C0D);
    not_asked(&mut world, kiro, rin_uid, 0x4C1E);
    not_asked(&mut world, hero, rin_uid, 0x4C2A);
    roster::guild_mut(&mut world, 1).level = 2;
    not_asked(&mut world, hero, npc, 3);
    not_asked(&mut world, hero, rin_uid, 0x4C25);
    not_asked(&mut world, hero, kiro_uid, 0x4C26);

    let (mut world, [(hero, hero_uid), (kiro, kiro_uid), (rin, rin_uid)], _) = union_of(2);
    not_asked(&mut world, kiro, rin_uid, 0x4C1E);
    not_asked(&mut world, rin, hero_uid, 0x4C28);
    not_asked(&mut world, hero, kiro_uid, 0x4C28);
    roster::guild_mut(&mut world, 3).level = 1;
    not_asked(&mut world, hero, rin_uid, 0x4C2B);
    roster::guild_mut(&mut world, 3).level = 2;
    roster::guild_mut(&mut world, 3).members[0].class = GUILD_CLASS_MEMBER;
    not_asked(&mut world, hero, rin_uid, 0x4C24);
    world.player_mut(rin_uid).unwrap().dead = true;
    not_asked(&mut world, hero, rin_uid, 3);
}

/// A no, a guild that came into another union before its yes, and a ninth guild.
#[test]
fn who_asked_hears_why_nothing_came_of_it() {
    let (mut world, [(hero, _), (kiro, kiro_uid), _], _) = masters(3);
    let answered = |world: &mut World, body: &[u8]| {
        ask(world, hero, kiro_uid);
        answer(world, kiro, body);
        told(world, hero)
    };
    // The client says no with the code 0.
    for no in [&[1, 0][..], &[2, 0, 0]] {
        assert_eq!(answered(&mut world, no), [(0xB0FB, refusal(0x4C2E))]);
    }

    let first = roster::guild(&world, 1).clone();
    for number in 11..=17 {
        let mut other = first.clone();
        other.name = format!("Guild{number}");
        other.members[0].member_id = number;
        other.union = Some(1);
        world.state_mut::<Guilds>().open.insert(number, other);
    }
    roster::guild_mut(&mut world, 1).union = Some(1);
    assert_eq!(answered(&mut world, &[1, 1]), [(0xB0FB, refusal(0x4C29))]);

    ask(&mut world, hero, kiro_uid);
    roster::guild_mut(&mut world, 2).union = Some(3);
    answer(&mut world, kiro, &[1, 1]);
    assert_eq!(told(&mut world, hero), [(0xB0FB, refusal(0x4C28))]);
}

#[test]
fn who_cannot_leave_or_throw_out_is_told_why() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], _) = two();
    for (session, code) in [(rin, 0x4C0D), (kiro, 0x4C1E), (hero, 0x4C2F)] {
        send(&mut world, session, UnionLeaveRequest);
        send(&mut world, session, UnionExpelRequest { guild_id: 1 });
        let refused = [(0xB0FC, refusal(code)), (0xB0FD, refusal(code))];
        assert_eq!(told(&mut world, session), refused);
    }
    let (mut world, [(hero, _), (kiro, _), _], _) = union_of(2);
    for (session, code) in [(kiro, 0x4C1E), (hero, 0x4C30)] {
        send(&mut world, session, UnionExpelRequest { guild_id: 3 });
        assert_eq!(told(&mut world, session), [(0xB0FD, refusal(code))]);
    }
}

/// Hero hears how many are in the guild of Kiro, who its master is, and its level.
/// The clients of its own members see to that themselves.
#[test]
fn a_union_hears_what_is_new_of_its_guilds() {
    let (mut world, cast, npc) = masters(2);
    let [(hero, _), (kiro, _), (rin, rin_uid)] = cast;
    ally(&mut world, &cast[..2]);
    let hears = |world: &mut World, mask: u8, value: &[u8]| {
        let news = [&[14, mask, 2, 0, 0, 0][..], value].concat();
        let mut frames = told(world, hero);
        frames.retain(|(opcode, _)| *opcode == 0x38F5);
        assert_eq!(frames, [(0x38F5, news)]);
    };
    invite(&mut world, kiro, rin_uid);
    answer(&mut world, rin, &[1, 1]);
    hears(&mut world, 8, &[2]);
    hand_over(&mut world, kiro, npc, 3);
    let master = [&text("Rin")[..], &1907u32.to_le_bytes()].concat();
    hears(&mut world, 4, &master);
    expel(&mut world, rin, "Kiro");
    hears(&mut world, 8, &[1]);
    roster::guild_mut(&mut world, 2).points = 50_400;
    world.player_mut(rin_uid).unwrap().character.gold = 9_000_000;
    select(&mut world, rin, npc);
    raise(&mut world, rin, npc);
    hears(&mut world, 2, &[3]);
}

/// It hears of its union first, then of its own end.
#[test]
fn a_guild_that_ends_leaves_its_union() {
    let (mut world, [(hero, _), (kiro, _), (rin, rin_uid)], npc) = union_of(3);
    disband(&mut world, rin, npc);
    assert_eq!(told(&mut world, rin)[..2], [lost(1, 3), (0x38F5, vec![1])]);
    let out_of_guild = (0x3100, rin_uid.to_le_bytes().to_vec());
    for other in [hero, kiro] {
        assert_eq!(told(&mut world, other), [lost(1, 3), out_of_guild.clone()]);
    }
}

/// The union outlives the server. A login brings it behind the guild, and who
/// sees the member is told its number.
#[test]
fn a_login_brings_the_union() {
    let (world, ..) = union_of(2);
    let mut world = restart(world);
    let (kiro, _) = enter(&mut world, "Kiro");
    let frames = told(&mut world, kiro);
    assert_eq!(frames[2].0, 0x34B4);
    assert_eq!(frames[3], union(&[1, 2]));
    let (opcode, tag) = &frames[4];
    assert_eq!(
        (*opcode, &tag[tag.len() - 10..]),
        (0x30FF, &[1, 0, 0, 0, 0, 0, 0, 0, 1, 1][..])
    );
}

/// Rin's guild is in no union.
#[test]
fn a_line_to_the_union_is_heard_by_its_guilds() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], _) = union_of(2);
    say(&mut world, kiro, chat_type::UNION, "Hallo");
    let line = (0x3026, b"\x0B\x04\x00Kiro\x05\x00Hallo".to_vec());
    let to_kiro = [(0xB025, vec![1, 11, 3]), line.clone()];
    assert_eq!(chat(&mut world, kiro), to_kiro);
    assert_eq!(chat(&mut world, hero), [line]);
    assert_eq!(chat(&mut world, rin), []);
}

/// Rin is in no guild, the guild of Hero is in no union, and Kiro has no right for
/// it.
#[test]
fn who_cannot_talk_to_the_union_is_told_why() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], _) = two();
    let refuses = |world: &mut World, session: SessionId, code: u8| {
        say(world, session, chat_type::UNION, "Hallo");
        let refused = (0xB025, vec![2, code, 0x20, 11, 3]);
        assert_eq!(chat(world, session), [refused]);
    };
    refuses(&mut world, rin, 0x0B);
    refuses(&mut world, hero, 0x0C);
    roster::guild_mut(&mut world, 1).union = Some(1);
    refuses(&mut world, kiro, 0x0E);
}
