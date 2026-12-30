//! What the guild lets its master call of mercenaries, and what a store may take of its points.

use packets::agent::guild_leadership::GP_FOR_GOODS;
use packets::agent::guild_mercenary::{
    GuildMercenaryAbilityRequest, MERCENARY_ATTACK, MERCENARY_DEFENCE, MERCENARY_HEALTH,
    MERCENARY_HIT,
};
use sro_textdata::shops::ShopCurrency;

use super::*;

/// The guild has this level.
fn at_level(world: &mut World, level: u8) {
    roster::guild_mut(world, 1).level = level;
}

#[test]
fn a_master_may_call_as_many_mercenaries_as_the_level_of_its_guild_has() {
    let (mut world, [(_, hero), ..], _) = guild();
    for (level, expected) in [(1, Err(5)), (2, Err(5)), (3, Ok(1)), (4, Ok(3)), (5, Ok(6))] {
        at_level(&mut world, level);
        assert_eq!(world.mercenaries(hero), Some(expected), "level {level}");
    }
}

#[test]
fn the_master_of_a_union_may_call_more() {
    let (mut world, [(_, hero), ..], _) = guild();
    roster::guild_mut(&mut world, 1).union = Some(1);
    for (level, expected) in [(3, 1), (4, 5), (5, 10)] {
        at_level(&mut world, level);
        assert_eq!(world.mercenaries(hero), Some(Ok(expected)), "level {level}");
    }
}

/// Kiro is a member, and Rin is in no guild.
#[test]
fn who_is_no_master_may_call_none() {
    let (mut world, [_, (_, kiro), (_, rin)], _) = two();
    at_level(&mut world, 5);
    assert_eq!(world.mercenaries(kiro), Some(Err(0x18CB)));
    assert_eq!(world.mercenaries(rin), Some(Err(0x18CB)));
}

#[test]
fn a_store_takes_the_points_of_the_guild_of_its_master_alone() {
    let (mut world, [(hero_session, hero), (_, kiro), (_, rin)], _) = two();
    roster::guild_mut(&mut world, 1).points = 6000;
    let (may, pay) = world
        .purse(ShopCurrency::GuildPoints)
        .expect("the guild keeps them");
    assert_eq!(may(&world, kiro, 100), Err(0x18C4));
    assert_eq!(may(&world, rin, 100), Err(0x18C4));
    assert_eq!(may(&world, hero, 6001), Err(0x18C5));
    assert_eq!(may(&world, hero, 5000), Ok(()));
    told(&mut world, hero_session);
    pay(&mut world, hero, 5000);
    assert_eq!(roster::guild(&world, 1).points, 1000);
    assert_eq!(told(&mut world, hero_session).len(), 1, "the guild is told");
    let spent = &roster::guild(&world, 1).spent;
    let spent: Vec<_> = spent.iter().map(|s| (s.points, s.reason)).collect();
    assert_eq!(spent, [(5000, GP_FOR_GOODS)]);
}

/// 0x7259 from `session`, at `npc`: its mercenaries get `ability`, or lose all of them for 0.
fn strengthen(world: &mut World, session: SessionId, npc: u32, ability: u8) {
    let request = GuildMercenaryAbilityRequest {
        npc_unique_id: npc,
        ability,
    };
    send(world, session, request);
}

/// An ability costs the master 500,000 gold and the guild 50,000 points, and having none again
/// 10,000 of them.
#[test]
fn the_master_gives_the_mercenaries_two_abilities_and_takes_them_away() {
    let (mut world, [(hero, hero_uid), (kiro, _), _], npc) = two();
    at_level(&mut world, 4);
    roster::guild_mut(&mut world, 1).points = 110_000;
    world.player_mut(hero_uid).unwrap().character.gold = 1_500_001;
    let steps = [
        (MERCENARY_HIT, 4, 60_000u32, 1_000_001),
        (MERCENARY_DEFENCE, 5, 10_000, 500_001),
        (0, 0, 0, 1),
    ];
    for (ability, now, points, left) in steps {
        strengthen(&mut world, hero, npc, ability);
        let change = [&[5, 0x48][..], &points.to_le_bytes(), &[now]].concat();
        let change = (0x38F5, change);
        assert_eq!(told(&mut world, hero), [change.clone(), gold(left)]);
        assert_eq!(told(&mut world, kiro), [change]);
        assert_eq!(world.mercenary_abilities(hero_uid), now);
    }
}

/// Hero, the master, has too little gold, then too few points, then what it asks for already.
#[test]
fn who_cannot_strengthen_the_mercenaries_is_told_why() {
    let (mut world, [(hero, hero_uid), (kiro, _), (rin, _)], npc) = two();
    let refuses = |world: &mut World, session: SessionId, ability: u8, code: u16| {
        strengthen(world, session, npc, ability);
        let told = told(world, session);
        assert_eq!(told, [(0xB259, refusal(code))], "ability {ability}");
    };
    refuses(&mut world, kiro, MERCENARY_HIT, 3);
    for session in [kiro, rin] {
        select(&mut world, session, npc);
    }
    refuses(&mut world, rin, MERCENARY_HIT, 0x4C0D);
    refuses(&mut world, kiro, MERCENARY_HIT, 0x4C52);
    at_level(&mut world, 4);
    refuses(&mut world, kiro, MERCENARY_HIT, 0x4C1E);
    world.player_mut(hero_uid).unwrap().character.gold = 499_999;
    refuses(&mut world, hero, MERCENARY_HIT, 0x4C0C);
    world.player_mut(hero_uid).unwrap().character.gold = 500_000;
    refuses(&mut world, hero, MERCENARY_HIT, 0x4C32);
    roster::guild_mut(&mut world, 1).points = 50_000;
    let two = MERCENARY_HIT | MERCENARY_HEALTH;
    let cases = [
        (0, 0, 2),
        (0, 0x20, 2),
        (MERCENARY_HIT, MERCENARY_HIT, 2),
        (two, MERCENARY_HIT, 0x4C54),
        (two, MERCENARY_ATTACK, 2),
    ];
    for (has, ability, code) in cases {
        roster::guild_mut(&mut world, 1).mercenaries = has;
        refuses(&mut world, hero, ability, code);
        assert_eq!(roster::guild(&world, 1).mercenaries, has);
    }
    assert_eq!(roster::guild(&world, 1).points, 50_000);
}

#[test]
fn the_abilities_outlive_the_server() {
    let (mut world, ..) = guild();
    world.act(|world| roster::guild_mut(world, 1).mercenaries = MERCENARY_HEALTH);
    let world = restart(world);
    assert_eq!(roster::guild(&world, 1).mercenaries, MERCENARY_HEALTH);
}
