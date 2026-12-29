//! What the points of the guild went for.

use packets::agent::guild_leadership::{
    GuildGpHistoryRequest, GuildGpHistoryResponse, GP_FOR_GOODS, GP_FOR_LEVEL,
};

use super::*;
use crate::features::guild::history::note;
use crate::features::testing::enter;

/// 0x7501 from `session` at `npc`, and the answer.
fn look_up(world: &mut World, session: SessionId, npc: u32) -> GuildGpHistoryResponse {
    let request = GuildGpHistoryRequest { npc_unique_id: npc };
    send(world, session, request);
    let (opcode, answer) = told(world, session).pop().expect("an answer");
    assert_eq!(opcode, 0xB501);
    Bytes::from(answer).try_into().unwrap()
}

/// Any member sees it, the last first, and after a restart too.
#[test]
fn the_members_see_what_the_points_went_for() {
    let (mut world, [(hero, hero_uid), ..], npc) = two();
    world.player_mut(hero_uid).unwrap().character.gold = 3_000_000;
    roster::guild_mut(&mut world, 1).points = 5_400;
    points::raise(&mut world, hero, npc);
    world.act(|world| note(world, 1, hero_uid, 1_000, GP_FOR_GOODS));

    let mut world = restart(world);
    let (kiro, _) = enter(&mut world, "Kiro");
    let npc = general(&world);
    select(&mut world, kiro, npc);
    let seen = look_up(&mut world, kiro, npc).entries.into_iter();
    let seen: Vec<_> = seen.map(|e| (e.gp, e.reason, e.member_name)).collect();
    let hero = |gp, reason| (gp, reason, "Hero".to_owned());
    assert_eq!(seen, [hero(1_000, GP_FOR_GOODS), hero(5_400, GP_FOR_LEVEL)]);
}

/// Of 101 the first is gone, and the last once it is older than 30 days.
#[test]
fn the_last_hundred_are_kept_for_30_days() {
    let (mut world, [(hero, hero_uid), ..], npc) = guild();
    for points in 1..=101 {
        note(&mut world, 1, hero_uid, points, GP_FOR_GOODS);
    }
    let ends = |world: &mut World| {
        let entries = look_up(world, hero, npc).entries;
        (entries.len(), entries[0].gp, entries.last().unwrap().gp)
    };
    assert_eq!(ends(&mut world), (100, 101, 2));
    roster::guild_mut(&mut world, 1).spent[99].at -= 30 * 24 * 60 * 60 + 1;
    assert_eq!(ends(&mut world), (99, 100, 2));
}

/// Rin is not at the NPC, and then in no guild.
#[test]
fn who_cannot_look_it_up_is_told_why() {
    let (mut world, [.., (rin, _)], npc) = two();
    let refused = |code| GuildGpHistoryResponse::of(Err(code));
    assert_eq!(look_up(&mut world, rin, npc), refused(3));
    select(&mut world, rin, npc);
    assert_eq!(look_up(&mut world, rin, npc), refused(0x4C0D));
}
