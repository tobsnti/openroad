//! Coming into an academy: the question, its answer, and who cannot be asked.

use packets::agent::academy::{ACADEMY_APPRENTICE, ACADEMY_GUARDIAN};
use packets::agent::prelude::{CloseTalkRequest, TalkRequest};

use super::*;
use crate::features::academy::penalty::impose;
use crate::features::academy::roster::Member;
use crate::features::testing::steps;

/// Members with the role `role` come in, until there are `room`.
fn fill(world: &mut World, role: u8, room: usize) {
    let members = &mut academy_mut(world, 1).members;
    let there = members.iter().filter(|m| m.role == role).count();
    let leader = members[0].clone();
    members.extend((there..room).map(|n| Member {
        character: 100 * u32::from(role) + n as u32,
        role,
        ..leader.clone()
    }));
}

/// Hero asks Kiro and hears nothing before the yes. Then Hero is told the new member, which
/// is not in the game in its record, where it is, and that it is there. Kiro is sent the
/// whole academy.
#[test]
fn a_yes_leads_into_the_academy() {
    let (mut world, [(hero, hero_uid), (kiro, kiro_uid), (rin, _)], _) = alone();
    invite(&mut world, hero, kiro_uid);
    assert_eq!(told(&mut world, hero), []);
    let question = [&[9][..], &hero_uid.to_le_bytes(), &text("Hero")].concat();
    assert_eq!(told(&mut world, kiro), [(0x3080, question)]);

    answer(&mut world, kiro, &[1, 1]);
    let to_hero = [
        update(2, &as_member(&world, 2, Seen::Away)),
        moved(2, "Kiro", 975),
        there(2, true),
    ];
    assert_eq!(told(&mut world, hero), to_hero);
    let members = [(1, Seen::There), (2, Seen::Coming)];
    let academy = record(
        &world,
        &members.map(|(id, seen)| as_member(&world, id, seen)),
    );
    let to_kiro = [update(10, &[&[1], &academy[..]].concat()), there(2, true)];
    assert_eq!(told(&mut world, kiro), to_kiro);
    assert_eq!(told(&mut world, rin), []);
}

/// Rin is at level 45, and a guardian in [`CAST`].
#[test]
fn who_comes_at_level_40_or_more_is_a_guardian() {
    let (mut world, [(hero, _), _, rin], _) = alone();
    comes(&mut world, hero, rin);
    let new = update(2, &as_member(&world, 3, Seen::Away));
    assert_eq!(told(&mut world, hero)[0], new);
}

/// The refusals, each by the first check that fails, in the original's order
/// [F OpenVSRO, e404152d5].
#[test]
fn who_cannot_be_asked_is_told_to_the_asker() {
    let (mut world, cast, npc) = two();
    let [(hero, hero_uid), (kiro, kiro_uid), (rin, rin_uid)] = cast;
    let refuses = |world: &mut World, asker: SessionId, target: u32, code: u16| {
        world.take_frames(asker);
        invite(world, asker, target);
        assert_eq!(told(world, asker), [(0xB472, refusal(code))], "{code:#x}");
    };
    refuses(&mut world, rin, kiro_uid, 3);
    refuses(&mut world, kiro, rin_uid, 0x6816);
    refuses(&mut world, hero, hero_uid, 3);
    refuses(&mut world, hero, 4711, 0);
    refuses(&mut world, hero, npc, 3);
    refuses(&mut world, hero, kiro_uid, 0x680F);

    world.player_mut(rin_uid).unwrap().character.position.x += 600.0;
    refuses(&mut world, hero, rin_uid, 4);
    world.player_mut(rin_uid).unwrap().character.position.x -= 600.0;
    world.player_mut(rin_uid).unwrap().dead = true;
    refuses(&mut world, hero, rin_uid, 3);
    world.player_mut(rin_uid).unwrap().dead = false;
    invite(&mut world, hero, rin_uid);
    refuses(&mut world, hero, rin_uid, 2);
    answer(&mut world, rin, &[1, 0]);

    let talk = TalkRequest {
        unique_id: npc,
        talk_flag: 3,
    };
    send(&mut world, rin, talk);
    refuses(&mut world, hero, rin_uid, 0x6806);
    send(&mut world, rin, CloseTalkRequest { unique_id: npc });

    world.player_mut(rin_uid).unwrap().character.level = 60;
    refuses(&mut world, hero, rin_uid, 3);
    select(&mut world, rin, npc);
    found(&mut world, rin, npc);
    world.player_mut(rin_uid).unwrap().character.level = 59;
    refuses(&mut world, hero, rin_uid, 0x6812);
    impose(&mut world, 3, Barred::Joining, DAY);
    refuses(&mut world, hero, rin_uid, 0x681E);
    fill(&mut world, ACADEMY_GUARDIAN, 2);
    refuses(&mut world, hero, rin_uid, 0x6810);
    fill(&mut world, ACADEMY_APPRENTICE, 5);
    refuses(&mut world, hero, kiro_uid, 0x6828);
    impose(&mut world, 1, Barred::Inviting, DAY);
    refuses(&mut world, hero, kiro_uid, 0x681F);
}

/// The no by the answer byte or by a code, no answer in 30 s, and what has changed by the
/// yes: the academy is full, Kiro has its own, Hero has none.
#[test]
fn without_a_yes_both_hear_why() {
    type Way = fn(&mut World, [(SessionId, u32); 3], u32);
    let ways: [(u16, Way); 6] = [
        (0x6811, |world, [_, (kiro, _), _], _| {
            answer(world, kiro, &[1, 0]);
        }),
        (0x6811, |world, [_, (kiro, _), _], _| {
            answer(world, kiro, &[2, 0x11, 0x68]);
        }),
        (0x680E, |world, _, _| steps(world, 900)),
        (0x6828, |world, [_, (kiro, _), _], _| {
            fill(world, ACADEMY_APPRENTICE, 5);
            answer(world, kiro, &[1, 1]);
        }),
        (0x6812, |world, [_, (kiro, kiro_uid), _], npc| {
            world.player_mut(kiro_uid).unwrap().character.level = 60;
            select(world, kiro, npc);
            found(world, kiro, npc);
            answer(world, kiro, &[1, 1]);
        }),
        (0x680B, |world, [(hero, _), (kiro, _), _], _| {
            days_go_by(world, 7);
            disband(world, hero);
            answer(world, kiro, &[1, 1]);
        }),
    ];
    for (code, way) in ways {
        let (mut world, cast, npc) = alone();
        let [(hero, _), (kiro, kiro_uid), _] = cast;
        invite(&mut world, hero, kiro_uid);
        way(&mut world, cast, npc);
        let to_hero = told(&mut world, hero).pop();
        assert_eq!(to_hero, Some((0xB472, refusal(code))));
        let to_kiro = told(&mut world, kiro).pop();
        assert_eq!(to_kiro, Some(update(10, &refusal(code))));
    }
}

#[test]
fn a_yes_to_who_left_the_game_is_0x680c() {
    let (mut world, [(hero, _), (kiro, kiro_uid), _], _) = alone();
    invite(&mut world, hero, kiro_uid);
    world.disconnect(hero);
    told(&mut world, kiro);
    answer(&mut world, kiro, &[1, 1]);
    let refused = update(10, &refusal(0x680C));
    assert_eq!(told(&mut world, kiro), [refused]);
}
