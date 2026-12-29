//! What the guild lets its master call of mercenaries, and what a store may take of its points.

use packets::agent::guild_leadership::GP_FOR_GOODS;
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
