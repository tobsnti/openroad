//! Graduating: who may, by itself or because the leader has it, and what the academy gets.

use packets::agent::academy::{AcademyForcedGraduationRequest, AcademyGraduateRequest};

use super::*;

/// 0x7475 from `session`: graduate, and think `rating` of the academy.
fn graduate(world: &mut World, session: SessionId, rating: u8) {
    send(world, session, AcademyGraduateRequest { rating });
}

/// 0x7476 from `session`: have `name` graduate.
fn send_off(world: &mut World, session: SessionId, name: &str) {
    let request = AcademyForcedGraduationRequest {
        member_name: name.to_owned(),
    };
    send(world, session, request);
}

/// The highest level the member with the id `id` has had.
fn has_been(world: &mut World, id: u32, level: u8) {
    let mut members = academy_mut(world, 1).members.iter_mut();
    let member = members.find(|m| m.character == id).expect("a member");
    member.who.max_level = level;
}

/// 0x3C80 type 4: `member` graduates, because it wants to or because the leader does.
fn graduated(member: u8, by_itself: bool) -> (u16, Vec<u8>) {
    update(4, &[member, 0, 0, 0, by_itself.into()])
}

/// 0x3C80 type 5 with the honor points of `member`.
fn honor(member: u8, points: u8) -> (u16, Vec<u8>) {
    update(5, &[member, 0, 0, 0, 3, points, 0, 0, 0])
}

/// How many graduated from academy 1, and the points for what they thought of it.
fn merits(world: &World) -> (u32, i32) {
    let academy = academy(world, 1);
    (academy.graduates, academy.rating)
}

/// Kiro came with level 20: Hero gets the 20 levels to 40 as honor, and Rin, a guardian, a
/// tenth of it. Kiro gets 2000000 EXP, and need not wait before it joins another academy.
/// The next server knows all of it.
#[test]
fn a_beginner_that_graduates_is_an_honor_to_its_academy() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)]) = three();
    has_been(&mut world, 2, 40);
    graduate(&mut world, kiro, 4);
    let exp = [&[0; 4][..], &2_000_000u64.to_le_bytes(), &[0; 9]].concat();
    let to_kiro = [graduated(2, true), (0x3056, exp), (0xB475, vec![1])];
    assert_eq!(told(&mut world, kiro), to_kiro);
    let to_the_others = [graduated(2, true), honor(1, 20), honor(3, 2)];
    for session in [hero, rin] {
        assert_eq!(told(&mut world, session), to_the_others);
    }
    assert_eq!(days_left(&world, 2, Barred::Joining), 0);

    let world = restart(world);
    assert_eq!(merits(&world), (1, 5));
    let members = academy(&world, 1).members.iter();
    let honors: Vec<u32> = members.map(|member| member.honor_points).collect();
    assert_eq!(honors, [20, 2]);
}

#[test]
fn a_bad_opinion_takes_points_away() {
    for (rating, points) in [(0, -3), (1, -1), (2, 1), (3, 3)] {
        let (mut world, [_, (kiro, _), _]) = three();
        has_been(&mut world, 2, 40);
        graduate(&mut world, kiro, rating);
        assert_eq!(merits(&world), (1, points));
    }
}

/// Kiro came with level 31, which is no beginner's. Rin is a guardian, whose opinion nobody
/// asks and who is not counted.
#[test]
fn who_came_with_a_higher_level_brings_no_honor() {
    for (id, level, opinion, count) in [(2, 40, 4, 1), (3, 60, 9, 0)] {
        let (mut world, cast) = three();
        academy_mut(&mut world, 1).members[1].joined_at_level = 31;
        has_been(&mut world, id.into(), level);
        let (session, _) = cast[usize::from(id) - 1];
        graduate(&mut world, session, opinion);
        let to_it = [graduated(id, true), (0xB475, vec![1])];
        assert_eq!(told(&mut world, session), to_it);
        assert_eq!(told(&mut world, cast[0].0), [graduated(id, true)]);
        assert_eq!(merits(&world), (count, 0));
    }
}

/// Hero leads. An apprentice needs level 40, and a guardian 60. The opinions go up to 4.
#[test]
fn who_cannot_graduate_is_told_why() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)]) = three();
    let refuses = |world: &mut World, session: SessionId, rating: u8, code: u16| {
        graduate(world, session, rating);
        assert_eq!(told(world, session), [(0xB475, refusal(code))]);
    };
    has_been(&mut world, 2, 39);
    has_been(&mut world, 3, 59);
    refuses(&mut world, hero, 4, 5);
    refuses(&mut world, kiro, 4, 0x681A);
    refuses(&mut world, rin, 0, 0x681A);
    has_been(&mut world, 2, 40);
    refuses(&mut world, kiro, 5, 5);
    graduate(&mut world, kiro, 4);
    world.take_frames(kiro);
    refuses(&mut world, kiro, 4, 0x680B);
}

/// Hero has Kiro graduate from level 41 on. Kiro gets no EXP, and the academy a point.
#[test]
fn the_leader_has_a_member_graduate() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)]) = three();
    let refuses = |world: &mut World, session: SessionId, name: &str, code: u16| {
        send_off(world, session, name);
        assert_eq!(told(world, session), [(0xB476, refusal(code))]);
    };
    has_been(&mut world, 2, 40);
    has_been(&mut world, 3, 60);
    refuses(&mut world, rin, "Kiro", 0x6816);
    refuses(&mut world, hero, "Nobody", 0x6815);
    refuses(&mut world, hero, "Hero", 5);
    refuses(&mut world, hero, "Kiro", 0x6822);
    refuses(&mut world, hero, "Rin", 0x6822);

    has_been(&mut world, 2, 41);
    send_off(&mut world, hero, "Kiro");
    let gone = graduated(2, false);
    let answer = (0xB476, vec![1]);
    let to_hero = [gone.clone(), honor(1, 20), honor(3, 2), answer];
    assert_eq!(told(&mut world, hero), to_hero);
    assert_eq!(told(&mut world, kiro), [gone]);
    assert_eq!(merits(&world), (1, 1));
    refuses(&mut world, kiro, "Rin", 0x680B);
}
