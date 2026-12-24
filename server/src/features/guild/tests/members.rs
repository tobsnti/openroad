//! Coming into a guild and going: by the member itself, or thrown out.

use packets::agent::guild::{
    GuildKickRequest, GuildLeaveRequest, GuildMember, GuildPermissions,
};

use super::*;
use crate::features::guild::roster;
use crate::features::testing::{arrive, depart, enter, steps};

/// 0x70F2 from `session`: leave the guild, with `npc` near.
fn leave(world: &mut World, session: SessionId, npc: u32) {
    let request = GuildLeaveRequest { npc_unique_id: npc };
    send(world, session, request);
}

/// 0x70F4 from `session`: throw `name` out.
fn expel(world: &mut World, session: SessionId, name: &str) {
    let member_name = name.to_owned();
    send(world, session, GuildKickRequest { member_name });
}

/// The guild gets members until it is full, at 15.
fn fill(world: &mut World) {
    let members = &mut roster::guild_mut(world, 1).members;
    for member_id in 101..=115 - members.len() as u32 {
        let member = members[0].clone();
        members.push(GuildMember {
            member_id,
            ..member
        });
    }
}

fn refusal(code: u16) -> Vec<u8> {
    [&[2][..], &code.to_le_bytes()].concat()
}

/// Hero asks Kiro and hears nothing before the yes. Then Hero is told the new
/// member, which is not in the game in its record, and that it is; Kiro is told
/// as if it had logged in, and all see its guild.
#[test]
fn a_yes_leads_into_the_guild() {
    let (mut world, [(hero, hero_uid), (kiro, kiro_uid), (rin, _)], _) = guild();
    invite(&mut world, hero, kiro_uid);
    assert_eq!(told(&mut world, hero), []);
    let question = [&[5][..], &hero_uid.to_le_bytes()].concat();
    assert_eq!(told(&mut world, kiro), [(0x3080, question)]);

    answer(&mut world, kiro, &[1, 1]);
    let new = as_member(2, "Kiro", true);
    let joined = [&[2][..], &new].concat();
    let shown = tag(kiro_uid, false);
    let to_hero = [(0x38F5, joined), shown.clone(), there(2, true)];
    assert_eq!(told(&mut world, hero), to_hero);
    let mut to_kiro = stream(&[as_member(1, "Hero", false), new]).to_vec();
    to_kiro.extend([shown.clone(), there(2, true)]);
    assert_eq!(told(&mut world, kiro), to_kiro);
    assert_eq!(told(&mut world, rin), [shown]);
}

/// The refusals, each by the first check that fails, in the original's order
/// [F OpenVSRO, 3fd41c714].
#[test]
fn who_cannot_be_asked_is_told_to_the_asker() {
    let (mut world, cast, npc) = two();
    let [(hero, hero_uid), (kiro, kiro_uid), (rin, rin_uid)] = cast;
    let refuses = |world: &mut World, asker: SessionId, target: u32, code: u16| {
        world.take_frames(asker);
        invite(world, asker, target);
        assert_eq!(told(world, asker), [(0xB0F3, refusal(code))], "{code:#x}");
    };
    refuses(&mut world, kiro, rin_uid, 0x4C1E);
    invite(&mut world, hero, hero_uid);
    assert_eq!(told(&mut world, hero), []);
    refuses(&mut world, hero, 4711, 0);
    refuses(&mut world, hero, npc, 3);
    refuses(&mut world, hero, kiro_uid, 0x4C12);

    world.player_mut(rin_uid).unwrap().character.position.x += 600.0;
    refuses(&mut world, hero, rin_uid, 4);
    world.player_mut(rin_uid).unwrap().character.position.x -= 600.0;
    world.player_mut(rin_uid).unwrap().dead = true;
    refuses(&mut world, hero, rin_uid, 3);
    world.player_mut(rin_uid).unwrap().dead = false;
    invite(&mut world, hero, rin_uid);
    refuses(&mut world, hero, rin_uid, 2);
    answer(&mut world, rin, &[1, 0]);

    talk(&mut world, rin, npc);
    refuses(&mut world, hero, rin_uid, 0x4C06);
    found(&mut world, rin, npc, "Another");
    close_talk(&mut world, rin, npc);
    refuses(&mut world, hero, rin_uid, 0x4C17);
    talk(&mut world, rin, npc);
    disband(&mut world, rin, npc);
    close_talk(&mut world, rin, npc);
    refuses(&mut world, hero, rin_uid, 0x4C3D);
    fill(&mut world);
    refuses(&mut world, hero, rin_uid, 0x4C13);
}

/// The client's no, a no by the answer byte, no answer in 30 s, and what has
/// changed by the yes: the guild is full, Kiro has its own, Hero has none.
#[test]
fn without_a_yes_both_hear_why() {
    type Way = fn(&mut World, [(SessionId, u32); 3], u32);
    let ways: [(u16, Way); 6] = [
        (0x4C16, |world, [_, (kiro, _), _], _| {
            answer(world, kiro, &[2, 0x16, 0x4C]);
        }),
        (0x4C16, |world, [_, (kiro, _), _], _| {
            answer(world, kiro, &[1, 0]);
        }),
        (0x4C10, |world, _, _| steps(world, 900)),
        (0x4C13, |world, [_, (kiro, _), _], _| {
            fill(world);
            answer(world, kiro, &[1, 1]);
        }),
        (0x4C17, |world, [_, (kiro, _), _], npc| {
            talk(world, kiro, npc);
            found(world, kiro, npc, "Another");
            answer(world, kiro, &[1, 1]);
        }),
        (0x0002, |world, [(hero, _), (kiro, _), _], npc| {
            disband(world, hero, npc);
            answer(world, kiro, &[1, 1]);
        }),
    ];
    for (code, way) in ways {
        let (mut world, cast, npc) = guild();
        let [(hero, _), (kiro, kiro_uid), _] = cast;
        invite(&mut world, hero, kiro_uid);
        way(&mut world, cast, npc);
        let to_hero = told(&mut world, hero).pop();
        assert_eq!(to_hero, Some((0xB0F3, refusal(code))));
        let to_kiro = told(&mut world, kiro).pop();
        assert_eq!(to_kiro, Some((0xB0F8, refusal(code))));
    }
}

#[test]
fn a_yes_to_who_left_the_game_is_0x4c0e() {
    let (mut world, [(hero, _), (kiro, kiro_uid), _], _) = guild();
    invite(&mut world, hero, kiro_uid);
    world.disconnect(hero);
    told(&mut world, kiro);
    answer(&mut world, kiro, &[1, 1]);
    assert_eq!(told(&mut world, kiro), [(0xB0F8, refusal(0x4C0E))]);
}

/// All members hear that Kiro goes, and Kiro too, before its answer. For three
/// days it is asked into no guild.
#[test]
fn a_member_leaves_at_an_npc() {
    let (mut world, [(hero, _), (kiro, kiro_uid), _], npc) = two();
    leave(&mut world, kiro, npc);
    let gone = [(0x38F5, vec![3, 2, 0, 0, 0, 1]), untag(kiro_uid)];
    assert_eq!(told(&mut world, hero), gone);
    let to_kiro = [&gone[..], &[(0xB0F2, vec![1])]].concat();
    assert_eq!(told(&mut world, kiro), to_kiro);
    invite(&mut world, hero, kiro_uid);
    assert_eq!(told(&mut world, hero), [(0xB0F3, refusal(0x4C3D))]);
}

/// There is no such NPC, Hero is the master, and Rin has no guild.
#[test]
fn who_cannot_leave_stays() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], npc) = two();
    leave(&mut world, kiro, 4711);
    assert_eq!(told(&mut world, kiro), [(0xB0F2, refusal(3))]);
    for session in [hero, rin] {
        leave(&mut world, session, npc);
        assert_eq!(told(&mut world, session), []);
    }
}

/// Kiro is thrown out while it is not in the game. The next time it comes, it
/// has no guild.
#[test]
fn a_member_is_expelled_in_its_absence() {
    let (mut world, [(hero, _), (kiro, _), _], _) = two();
    world.disconnect(kiro);
    told(&mut world, hero);
    expel(&mut world, hero, "Kiro");
    let to_hero = [(0x38F5, vec![3, 2, 0, 0, 0, 2]), (0xB0F4, vec![1])];
    assert_eq!(told(&mut world, hero), to_hero);
    let (kiro, _) = enter(&mut world, "Kiro");
    assert_eq!(told(&mut world, kiro), []);
}

/// Kiro is thrown out while its client loads the place it teleports to. It is
/// told nothing there, and hears it when it is back.
#[test]
fn a_member_expelled_on_its_way_hears_it_there() {
    let (mut world, [(hero, _), (kiro, kiro_uid), _], _) = two();
    depart(&mut world, kiro_uid);
    expel(&mut world, hero, "Kiro");
    assert_eq!(told(&mut world, kiro), []);
    arrive(&mut world, kiro);
    let gone = (0x38F5, vec![3, 2, 0, 0, 0, 2]);
    assert_eq!(told(&mut world, kiro), [gone]);
}

/// Kiro has no right to, and with it cannot throw out the master. Hero cannot
/// throw itself out, and nobody of that name gets no answer.
#[test]
fn who_may_not_expel_is_told_why() {
    let (mut world, [(hero, _), (kiro, _), _], _) = two();
    let refuses = |world: &mut World, who: SessionId, name: &str, code: u16| {
        expel(world, who, name);
        assert_eq!(told(world, who), [(0xB0F4, refusal(code))]);
    };
    refuses(&mut world, kiro, "Hero", 0x4C1E);
    let kiros = &mut roster::guild_mut(&mut world, 1).members[1];
    kiros.permissions = GuildPermissions::KICK;
    refuses(&mut world, kiro, "Hero", 0x4C1F);
    refuses(&mut world, hero, "Hero", 0x4C36);
    expel(&mut world, hero, "Rin");
    assert_eq!(told(&mut world, hero), []);
}
