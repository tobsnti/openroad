//! The guild's points, and the levels it pays for with them.

use packets::agent::guild::{GuildDonateRequest, GuildPromoteRequest};

use super::*;
use crate::features::progress::api::gain;
use crate::features::testing::{arrive, depart, enter};

/// 0x7258 from `session`: `amount` of its skill points are for the guild.
fn give(world: &mut World, session: SessionId, amount: u32) {
    send(world, session, GuildDonateRequest { amount });
}

/// 0x70FA from `session`: the next level, at `npc`.
pub(super) fn raise(world: &mut World, session: SessionId, npc: u32) {
    send(world, session, GuildPromoteRequest { npc_unique_id: npc });
}

/// The guild has `sum` points, all of them from `member`.
fn points(member: u8, sum: u8) -> [(u16, Vec<u8>); 2] {
    let guild = (0x38F5, vec![5, 8, sum, 0, 0, 0]);
    [guild, change(member, 8, &[sum, 0, 0, 0])]
}

/// Kiro has ten and gives four, and then five.
#[test]
fn a_member_gives_skill_points() {
    let (mut world, [(hero, _), (kiro, kiro_uid), _], _) = two();
    world.player_mut(kiro_uid).unwrap().character.skill_points = 10;
    for (amount, sum, left) in [(4, 4, 6), (5, 9, 1)] {
        give(&mut world, kiro, amount.into());
        let given = points(2, sum);
        assert_eq!(told(&mut world, hero), given);
        let paid = [
            (0x304E, vec![2, left, 0, 0, 0, 0]),
            (0xB258, vec![1, amount, 0, 0, 0]),
        ];
        assert_eq!(told(&mut world, kiro), [given, paid].concat());
    }
    let mut world = restart(world);
    let guild = roster::guild(&world, 1);
    assert_eq!((guild.points, guild.members[1].guild_points), (9, 9));
    let (_, kiro_uid) = enter(&mut world, "Kiro");
    assert_eq!(world.player(kiro_uid).unwrap().character.skill_points, 1);
}

/// Rin has no guild, and Kiro has no skill points and then more than a guild can
/// hold.
#[test]
fn a_gift_that_does_not_go_costs_nothing() {
    let (mut world, [_, (kiro, kiro_uid), (rin, _)], _) = two();
    let refuses = |world: &mut World, session: SessionId, amount: u32, code: u16| {
        give(world, session, amount);
        assert_eq!(told(world, session), [(0xB258, refusal(code))], "{amount}");
    };
    refuses(&mut world, rin, 1, 0x4C0D);
    refuses(&mut world, kiro, 0, 2);
    refuses(&mut world, kiro, 1, 0x4C32);
    world.player_mut(kiro_uid).unwrap().character.skill_points = u32::MAX;
    refuses(&mut world, kiro, i32::MAX as u32, 2);
    assert_eq!(
        world.player(kiro_uid).unwrap().character.skill_points,
        u32::MAX
    );
    assert_eq!(roster::guild(&world, 1).points, 0);
}

/// The character `uid` earns `points` skill points in a fight.
fn fight(world: &mut World, uid: u32, points: u32) {
    gain(world, uid, uid, 0, 400 * points).unwrap();
}

/// Kiro keeps all it earns. The guild has ten of it at once, the rest when Kiro
/// leaves the world, and nothing of a rest it was dead with.
#[test]
fn what_a_member_earns_its_guild_has_too() {
    let (mut world, [(hero, _), (kiro, kiro_uid), (_, rin_uid)], _) = two();
    fight(&mut world, rin_uid, 10);
    fight(&mut world, kiro_uid, 9);
    assert_eq!(told(&mut world, hero), []);
    fight(&mut world, kiro_uid, 1);
    assert_eq!(told(&mut world, hero), points(2, 10));
    fight(&mut world, kiro_uid, 3);
    assert_eq!(world.player(kiro_uid).unwrap().character.skill_points, 13);
    depart(&mut world, kiro_uid);
    assert_eq!(told(&mut world, hero), points(2, 13));

    let kiro_uid = arrive(&mut world, kiro);
    told(&mut world, hero);
    fight(&mut world, kiro_uid, 3);
    world.player_mut(kiro_uid).unwrap().character.hp = 0;
    world.disconnect(kiro);
    assert_eq!(told(&mut world, hero), [there(2, false)]);
}

/// The second level costs 3,000,000 gold and 5,400 points, and there is one more
/// of each.
#[test]
fn the_master_buys_the_next_level() {
    let (mut world, [(hero, hero_uid), (kiro, _), _], npc) = two();
    world.player_mut(hero_uid).unwrap().character.gold = 3_000_001;
    roster::guild_mut(&mut world, 1).points = 5_401;
    raise(&mut world, hero, npc);
    let risen = (0x38F5, vec![5, 0x0C, 2, 1, 0, 0, 0]);
    let to_hero = [risen.clone(), gold(1), (0xB0FA, vec![1])];
    assert_eq!(told(&mut world, hero), to_hero);
    assert_eq!(told(&mut world, kiro), [risen]);
    let world = restart(world);
    let guild = roster::guild(&world, 1);
    assert_eq!((guild.level, guild.points), (2, 1));
}

/// Hero, the master, has too little gold, then too few points, and at last the
/// guild is at the highest level.
#[test]
fn who_cannot_raise_the_level_is_told_why() {
    let (mut world, [(hero, hero_uid), (kiro, _), (rin, _)], npc) = two();
    let refuses = |world: &mut World, session: SessionId, code: u16| {
        raise(world, session, npc);
        assert_eq!(told(world, session), [(0xB0FA, refusal(code))]);
    };
    refuses(&mut world, kiro, 3);
    for session in [kiro, rin] {
        select(&mut world, session, npc);
    }
    refuses(&mut world, rin, 0x4C0D);
    refuses(&mut world, kiro, 0x4C1E);
    refuses(&mut world, hero, 0x4C31);
    world.player_mut(hero_uid).unwrap().character.gold = 3_000_000;
    refuses(&mut world, hero, 0x4C32);
    roster::guild_mut(&mut world, 1).level = 5;
    refuses(&mut world, hero, 0x4C21);
    assert_eq!(world.player(hero_uid).unwrap().character.gold, 3_000_000);
}
