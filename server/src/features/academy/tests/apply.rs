//! Applying for an entry: the question to the leader of its academy, how it ends, and who may
//! not apply.

use packets::agent::academy_match::{AcademyMatchJoinRequest, AcademyMatchJoinResponse};

use super::board::{listed, put_up, take_down, APPRENTICES, GUARDIANS};
use super::*;
use crate::features::academy::penalty::impose;
use crate::features::testing::{depart, opcodes, steps};
use crate::tick::STEPS_PER_SECOND;

/// 0x747E from `session`: apply for the entry `number`.
fn apply(world: &mut World, session: SessionId, number: u32) {
    send(world, session, AcademyMatchJoinRequest { number });
}

/// 0x347F from `session`: `accept` to the application `request_id` of Kiro.
fn reply(world: &mut World, session: SessionId, request_id: u32, accept: u8) {
    let response = AcademyMatchJoinResponse {
        request_id,
        join_id: 2,
        accept,
    };
    send(world, session, response);
}

/// 0xB47E with how an application ended.
fn ended(answer: u8) -> (u16, Vec<u8>) {
    (0xB47E, vec![1, answer])
}

/// 0xB47E: nobody comes to an academy.
fn refused(code: u16) -> (u16, Vec<u8>) {
    (0xB47E, refusal(code))
}

/// Academy 1 has entry 1 for `seeks`, and Kiro applies. Its application is number 1.
fn applied(seeks: u8) -> (World, [(SessionId, u32); 3]) {
    let (mut world, cast, _) = alone();
    put_up(&mut world, cast[0].0, seeks);
    apply(&mut world, cast[1].0, 1);
    (world, cast)
}

/// Both hear the yes after the news of the academy.
#[test]
fn the_leader_lets_an_applicant_into_its_academy() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)]) = applied(APPRENTICES);
    let numbers = [1, 2, 1, 2].map(u32::to_le_bytes).concat();
    let who = [&[20, 20][..], &1907u32.to_le_bytes(), &text("Kiro")].concat();
    let question = (0x747E, [numbers, who].concat());
    assert_eq!(told(&mut world, hero), [question]);
    assert_eq!(told(&mut world, kiro), []);

    reply(&mut world, hero, 1, 1);
    let to_hero = told(&mut world, hero);
    assert_eq!(to_hero[0], update(2, &as_member(&world, 2, Seen::Away)));
    assert_eq!(to_hero.last(), Some(&ended(1)));
    let to_kiro = told(&mut world, kiro);
    assert_eq!((to_kiro[0].0, &to_kiro[0].1[..2]), (0x3C80, &[10, 1][..]));
    assert_eq!(to_kiro.last(), Some(&ended(1)));
    assert_eq!(listed(&mut world, rin), [1]);
}

/// Kiro takes the last place of an apprentice.
#[test]
fn an_entry_goes_when_there_is_no_room_for_whom_it_looks_for() {
    for (seeks, left) in [(APPRENTICES, 0), (APPRENTICES | GUARDIANS, 1)] {
        let (mut world, [(hero, _), _, (rin, _)]) = applied(seeks);
        fill(&mut world, ACADEMY_APPRENTICE, 4);
        reply(&mut world, hero, 1, 1);
        assert_eq!(listed(&mut world, rin).len(), left);
    }
}

#[test]
fn only_the_applicant_hears_a_no_or_that_no_answer_came() {
    let (mut world, [(hero, _), (kiro, _), _]) = applied(APPRENTICES);
    reply(&mut world, hero, 1, 0);
    assert_eq!(told(&mut world, kiro), [ended(0)]);

    apply(&mut world, kiro, 1);
    steps(&mut world, 15 * STEPS_PER_SECOND - 1);
    assert_eq!(told(&mut world, kiro), []);
    steps(&mut world, 1);
    assert_eq!(told(&mut world, kiro), [ended(2)]);
    reply(&mut world, hero, 2, 1);
    assert_eq!(told(&mut world, kiro), []);
    assert_eq!(opcodes(&told(&mut world, hero)), [0x747E, 0x747E]);
}

#[test]
fn only_the_leader_asked_answers() {
    let (mut world, [_, (kiro, _), (rin, _)]) = applied(APPRENTICES);
    for session in [kiro, rin] {
        reply(&mut world, session, 1, 1);
    }
    assert_eq!(told(&mut world, kiro), []);
}

/// Each by the first check that fails, in the original's order [F OpenVSRO, e404152d5].
#[test]
fn who_may_not_apply_is_told_why() {
    let (mut world, [(hero, hero_uid), (kiro, _), (rin, rin_uid)], _) = two();
    put_up(&mut world, hero, APPRENTICES);
    let refuses = |world: &mut World, session: SessionId, number: u32, code: u16| {
        world.take_frames(session);
        apply(world, session, number);
        assert_eq!(told(world, session), [refused(code)], "{code:#x}");
    };
    depart(&mut world, hero_uid);
    world.player_mut(rin_uid).unwrap().character.level = 39;
    refuses(&mut world, rin, 1, 0x680C);
    fill(&mut world, ACADEMY_APPRENTICE, 5);
    refuses(&mut world, rin, 1, 0x6828);
    world.player_mut(rin_uid).unwrap().character.level = 40;
    refuses(&mut world, rin, 1, 0x682A);
    fill(&mut world, ACADEMY_GUARDIAN, 2);
    refuses(&mut world, rin, 1, 0x6810);
    world.player_mut(rin_uid).unwrap().character.level = 60;
    refuses(&mut world, rin, 1, 3);
    refuses(&mut world, rin, 2, 0x6826);
    refuses(&mut world, kiro, 2, 0x6812);
    impose(&mut world, 3, Barred::Joining, DAY);
    refuses(&mut world, rin, 2, 0x681E);
}

/// An entry takes one application at a time, and a character has one at a time.
#[test]
fn an_entry_and_an_applicant_wait_for_the_answer() {
    let (mut world, [_, (kiro, _), (rin, rin_uid)]) = applied(APPRENTICES);
    world.player_mut(rin_uid).unwrap().character.level = 39;
    apply(&mut world, rin, 1);
    assert_eq!(told(&mut world, rin), [refused(0x6827)]);

    roster::found(&mut world, rin_uid);
    put_up(&mut world, rin, APPRENTICES);
    apply(&mut world, kiro, 2);
    assert_eq!(told(&mut world, kiro), [refused(2)]);
}

/// The entry is taken down, the academy is full, Kiro has its own.
#[test]
fn a_yes_may_come_too_late() {
    type Way = fn(&mut World, [(SessionId, u32); 3]);
    let ways: [(u16, Way); 3] = [
        (0x6826, |world, [(hero, _), ..]| {
            take_down(world, hero, 1);
        }),
        (0x6828, |world, _| fill(world, ACADEMY_APPRENTICE, 5)),
        (0x6812, |world, [_, (_, kiro_uid), _]| {
            roster::found(world, kiro_uid);
        }),
    ];
    for (code, way) in ways {
        let (mut world, cast) = applied(APPRENTICES);
        way(&mut world, cast);
        let [(hero, _), (kiro, _), _] = cast;
        reply(&mut world, hero, 1, 1);
        for session in [hero, kiro] {
            assert_eq!(told(&mut world, session).pop(), Some(refused(code)));
        }
    }
}

#[test]
fn a_yes_to_who_left_the_game_is_0x680d() {
    let (mut world, [(hero, _), (kiro, _), _]) = applied(APPRENTICES);
    world.disconnect(kiro);
    reply(&mut world, hero, 1, 1);
    assert_eq!(told(&mut world, hero).pop(), Some(refused(0x680D)));
}
