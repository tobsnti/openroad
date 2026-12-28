//! Applying for an entry: the question to its leader, how it ends, and who may
//! not apply.

use packets::agent::party::{PartyLeave, PartyMatchJoinRequest, PartyMatchJoinResponse};

use super::board::{listed, put_up, take_down};
use super::*;
use crate::features::testing::steps;
use crate::tick::STEPS_PER_SECOND;

/// 0x706D from `session`: apply for the entry `number`.
pub(super) fn apply(world: &mut World, session: SessionId, number: u32) {
    send(world, session, PartyMatchJoinRequest { number });
}

/// 0x306E from `session`: `accept` to the application `request_id` of the
/// character with the JID `join_id`.
fn reply(world: &mut World, session: SessionId, (request_id, join_id): (u32, u32), accept: u8) {
    let response = PartyMatchJoinResponse {
        request_id,
        join_id,
        accept,
    };
    send(world, session, response);
}

/// 0xB06D with how an application ended.
fn ended(result: u8) -> (u16, Vec<u8>) {
    (0xB06D, vec![1, result, 0])
}

/// Far, whose record the leader is shown.
fn far() -> Vec<u8> {
    record(5, "Far", 0xAA, [1570, 0, 1419], [0, 0])
}

/// Party 1 has entry 1 for levels 5 to 20, and Far applies. Its application is
/// number 1.
fn applied() -> (World, [(SessionId, u32); 5]) {
    let (mut world, cast) = three();
    let [(hero, _), _, _, _, (far, _)] = cast;
    put_up(&mut world, hero, 7, 0);
    apply(&mut world, far, 1);
    (world, cast)
}

/// Both hear the yes before the party's news [F OpenVSRO, 3fd41c714].
#[test]
fn the_leader_lets_an_applicant_into_its_party() {
    let (mut world, cast) = applied();
    let [(hero, _), (kiro, _), (rin, _), _, (session, _)] = cast;
    let mut question = vec![1, 0, 0, 0, 5, 0, 0, 0, 1, 0, 0, 0];
    question.extend([0; 8]);
    question.push(4);
    question.extend(far());
    assert_eq!(party(&mut world, hero), [(0x706D, question)]);
    assert_eq!(party(&mut world, session), []);

    reply(&mut world, hero, (1, 5), 1);
    let came = (0x3864, [&[2], &far()[..]].concat());
    assert_eq!(party(&mut world, hero), [ended(1), came.clone()]);
    for member in [kiro, rin] {
        assert_eq!(party(&mut world, member), std::slice::from_ref(&came));
    }
    let told = party(&mut world, session);
    assert_eq!(told[..2], [ended(1), (0xB067, vec![1, 5, 0, 0, 0])]);
    assert_eq!((told.len(), told[2].0, told[2].1[10]), (3, 0x3065, 4));
    assert_eq!(listed(&mut world, session)[0], (1, String::from("Hero"), 4));
}

/// It is founded with the setup of the entry, which becomes the party's.
#[test]
fn a_leader_alone_founds_a_party_with_the_applicant() {
    let (mut world, [(hero, _), (kiro, _), (rin, _), ..]) = five();
    put_up(&mut world, hero, 5, 0);
    apply(&mut world, kiro, 1);
    party(&mut world, hero);
    reply(&mut world, hero, (1, 2), 1);
    let told = party(&mut world, hero);
    assert_eq!(told[..2], [ended(1), (0xB060, vec![1, 1, 0, 0, 0])]);
    let told = party(&mut world, kiro);
    assert_eq!(told[..2], [ended(1), (0xB067, vec![1, 2, 0, 0, 0])]);
    assert_eq!(told[2].1[..11], [0xFF, 1, 0, 0, 0, 1, 0, 0, 0, 5, 2]);
    assert_eq!(listed(&mut world, rin), [(1, String::from("Hero"), 2)]);
}

/// The leader's client says itself with a 2 that its player let the question
/// pass. The leader hears of neither end [F OpenVSRO, e404152d5].
#[test]
fn only_the_applicant_hears_a_no_and_that_no_answer_came() {
    let (mut world, cast) = applied();
    let [(hero, _), _, _, _, (far, _)] = cast;
    for (number, accept) in [(1, 0), (2, 2)] {
        assert_eq!(party(&mut world, hero).len(), 1);
        reply(&mut world, hero, (number, 5), accept);
        assert_eq!(party(&mut world, far), [ended(accept)]);
        assert_eq!(party(&mut world, hero), []);
        apply(&mut world, far, 1);
    }
    party(&mut world, hero);
    steps(&mut world, 15 * STEPS_PER_SECOND - 1);
    assert_eq!(party(&mut world, far), []);
    steps(&mut world, 1);
    assert_eq!(party(&mut world, far), [ended(2)]);
    assert_eq!(party(&mut world, hero), []);
    reply(&mut world, hero, (3, 5), 1);
    assert_eq!(world.take_events(), [not_handled(hero, 0x306E, 9)]);
}

/// Another byte than the three is dropped, and the leader may still answer.
#[test]
fn an_answer_that_is_none_leaves_the_question_open() {
    let (mut world, cast) = applied();
    let [(hero, _), _, _, _, (far, _)] = cast;
    reply(&mut world, hero, (1, 5), 3);
    assert_eq!(world.take_events(), [not_handled(hero, 0x306E, 9)]);
    assert_eq!(party(&mut world, far), []);
    reply(&mut world, hero, (1, 5), 1);
    assert_eq!(party(&mut world, far)[0], ended(1));
}

#[test]
fn only_the_leader_asked_answers() {
    let (mut world, cast) = applied();
    let [_, (kiro, _), _, _, (far, _)] = cast;
    for session in [kiro, far] {
        reply(&mut world, session, (1, 5), 1);
        assert_eq!(world.take_events(), [not_handled(session, 0x306E, 9)]);
    }
    assert_eq!(party(&mut world, far), []);
}

#[test]
fn who_may_not_apply_is_told_why() {
    let (mut world, cast) = three();
    let [(hero, hero_uid), (kiro, _), _, (low, _), (far, _)] = cast;
    put_up(&mut world, hero, 7, 0);
    let told = |world: &mut World, session, number| {
        apply(world, session, number);
        party(world, session)
    };
    let refused = |code| [(0xB06D, refusal(code))];
    assert_eq!(told(&mut world, kiro, 1), refused(0x2C12));
    assert_eq!(told(&mut world, low, 1), refused(0x2C1E));
    assert_eq!(told(&mut world, far, 2), refused(0x2C1C));
    depart(&mut world, hero_uid);
    assert_eq!(told(&mut world, far, 1), refused(0x2C0E));
    put_up(&mut world, far, 7, 0);
    assert_eq!(told(&mut world, far, 1), refused(0x2C25));
}

/// One application at a time, for the entry as for the applicant, who is also
/// asked into no party meanwhile.
#[test]
fn an_applicant_is_busy_and_so_is_the_entry() {
    let (mut world, [(hero, _), (kiro, kiro_uid), (rin, _), _, (far, _)]) = five();
    for session in [hero, far] {
        put_up(&mut world, session, 7, 0);
    }
    apply(&mut world, kiro, 1);
    for (session, number) in [(kiro, 2), (rin, 1)] {
        apply(&mut world, session, number);
        assert_eq!(party(&mut world, session), [(0xB06D, refusal(0x2C1F))]);
    }
    ask(&mut world, rin, kiro_uid);
    assert_eq!(party(&mut world, rin), [(0xB060, refusal(0x2C1F))]);
}

#[test]
fn a_yes_may_come_too_late() {
    let (mut world, cast) = applied();
    let [(hero, _), (kiro, _), _, _, (far, _)] = cast;
    take_down(&mut world, hero, 1);
    reply(&mut world, hero, (1, 5), 1);
    for session in [hero, far] {
        assert_eq!(
            party(&mut world, session).pop(),
            Some((0xB06D, refusal(0x2C1C)))
        );
    }

    put_up(&mut world, hero, 7, 0);
    apply(&mut world, far, 2);
    send(&mut world, hero, PartyLeave);
    reply(&mut world, hero, (2, 5), 1);
    assert_eq!(party(&mut world, far), [(0xB06D, refusal(0x2C1C))]);

    apply(&mut world, far, 2);
    world.disconnect(far);
    reply(&mut world, kiro, (3, 5), 1);
    assert_eq!(
        party(&mut world, kiro).pop(),
        Some((0xB06D, refusal(0x2C0F)))
    );
}
