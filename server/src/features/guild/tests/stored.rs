//! What the store has of the guilds, for the next server.

use super::*;
use crate::features::testing::{enter, on_store};

/// The next server, after this one ended without a logout.
fn restart(mut world: World) -> World {
    on_store(world.take_store(), refdata(), |_| {})
}

/// The guild is there, and Hero has paid for it once.
#[test]
fn a_guild_outlives_the_server_with_what_it_cost() {
    let mut world = restart(two().0);
    let (hero, hero_uid) = enter(&mut world, "Hero");
    let members = [as_member(1, "Hero", true), as_member(2, "Kiro", true)];
    let mut to_hero = stream(&members).to_vec();
    to_hero.extend([tag(hero_uid, true), there(1, true)]);
    assert_eq!(told(&mut world, hero), to_hero);
    assert_eq!(world.player(hero_uid).unwrap().character.gold, 100_000);
}

/// Kiro is in no guild any more, and has the penalty.
#[test]
fn a_penalty_outlives_the_server() {
    let (mut world, [(hero, _), ..], _) = two();
    expel(&mut world, hero, "Kiro");
    let mut world = restart(world);
    let (hero, _) = enter(&mut world, "Hero");
    let (_, kiro_uid) = enter(&mut world, "Kiro");
    told(&mut world, hero);
    invite(&mut world, hero, kiro_uid);
    assert_eq!(told(&mut world, hero), [(0xB0F3, refusal(0x4C3D))]);
}

/// Its name is free again, its number is not.
#[test]
fn a_disbanded_guild_is_gone_for_good() {
    let (mut world, [(hero, _), ..], npc) = guild();
    disband(&mut world, hero, npc);
    let mut world = restart(world);
    let (kiro, _) = enter(&mut world, "Kiro");
    let npc = general(&world);
    talk(&mut world, kiro, npc);
    world.take_frames(kiro);
    found(&mut world, kiro, npc, "OpenRoad");
    let answer = &told(&mut world, kiro)[1];
    assert_eq!((answer.0, &answer.1[..5]), (0xB0F0, &[1, 2, 0, 0, 0][..]));
}
