//! What the members of two guilds at war do to each other, and the gold of the winner.

use packets::agent::guild_war::{GuildWarPrizeRequest, GuildWarRewardRequest, GuildWarTerms};

use super::war::{at_war, news, peace, war, FREE};
use super::*;
use crate::features::testing::fight::{armed, attack, refused};
use crate::features::testing::transport::SUITS;
use crate::features::testing::{item_log_of, steps};
use crate::outfit::SUIT_SLOT;
use crate::persist::rows::Value;
use crate::registrar::Assault;
use crate::store::Item;
use crate::tick::STEPS_PER_SECOND;

type Cast = [(SessionId, u32); 3];

/// Hero kills Kiro, whom one blow is enough for and who has `exp` EXP.
fn blow(world: &mut World, [(hero, uid), (_, kiro), _]: Cast, exp: u64) {
    let own = &mut world.player_mut(uid).unwrap().character;
    *own = armed(own.clone());
    let other = &mut world.player_mut(kiro).unwrap().character;
    (other.hp, other.exp) = (1, exp);
    send(world, hero, attack(kiro));
    steps(world, STEPS_PER_SECOND);
}

/// 0x38F5: the member `member` killed (1) somebody in war 1 or was killed (2), for 100
/// points.
fn kill(side: u8, member: u8, other: &[u8]) -> (u16, Vec<u8>) {
    let head = [29, side, 1, 0, 0, 0, 100, 0, 0, 0, member, 0, 0, 0];
    (0x38F5, [&head[..], other].concat())
}

/// Both guilds hear of it. The members keep what they did, and the war its points.
#[test]
fn who_kills_an_enemy_brings_its_guild_points() {
    let (mut world, cast, _) = at_war(FREE);
    let [(hero, hero_uid), (kiro, kiro_uid), (_, rin_uid)] = cast;
    assert!(world.foes(hero_uid, kiro_uid) && world.foes(kiro_uid, hero_uid));
    assert!(!world.foes(hero_uid, rin_uid));
    blow(&mut world, cast, 2_000);
    assert_eq!(told(&mut world, hero), [kill(1, 1, &text("Kiro"))]);
    let frames = testing::frames(&mut world, kiro);
    assert!(frames.contains(&(0x3011, vec![5])));
    assert!(frames.contains(&kill(2, 2, &text("Hero"))));

    let mut world = restart(world);
    assert_eq!(war(&mut world).points, [100, 0]);
    let did = [1, 2].map(|number| {
        let member = &roster::guild(&world, number).members[0];
        (member.contribution, member.war_kills, member.war_deaths)
    });
    assert_eq!(did, [(100, 1, 0), (0, 0, 1)]);
}

/// Hero gains by Kiro as by a monster of level 20, and Kiro loses 0.4 % of what that
/// level takes [F OpenVSRO, e404152d5].
#[test]
fn a_death_in_a_war_costs_exp_and_brings_some() {
    let (mut world, cast, _) = at_war(FREE);
    blow(&mut world, cast, 2_000);
    let exp = [0, 1].map(|at: usize| world.player(cast[at].1).unwrap().character.exp);
    assert_eq!(exp, [512, 2_000 - 1_128]);
}

/// Kiro has no EXP to lose, and falls a level. Its guild hears of that.
#[test]
fn who_dies_without_exp_falls_a_level() {
    let (mut world, cast, _) = at_war(FREE);
    blow(&mut world, cast, 0);
    let [_, (kiro, uid), _] = cast;
    assert_eq!(world.player(uid).unwrap().character.level, 19);
    assert!(told(&mut world, kiro).contains(&change(2, 1, &[19])));
}

/// Kiro is in the suit of a job, whose alias it does not have yet.
#[test]
fn who_wears_a_suit_is_named_by_its_alias() {
    let (mut world, cast, _) = at_war(FREE);
    let worn = &mut world.player_mut(cast[1].1).unwrap().character.equipment;
    worn.push(Item::one(SUIT_SLOT, SUITS[0]));
    blow(&mut world, cast, 2_000);
    let nameless = [text(""), text("")].concat();
    assert_eq!(told(&mut world, cast[0].0), [kill(1, 1, &nameless)]);
}

/// Before Rin comes into Hero's guild the two may strike each other, and do each other no good.
/// Afterwards it is the other way round [F OpenVSRO, e404152d5].
#[test]
fn a_guild_at_war_keeps_together() {
    let (mut world, [(hero, uid), _, (rin, other)], _) = at_war(FREE);
    assert_eq!(world.assault(uid, other), Some(Assault::Aimed));
    assert!(world.shuns(uid, other));
    invite(&mut world, hero, other);
    answer(&mut world, rin, &[1, 1]);
    assert_eq!(refused(&mut world, hero, attack(other)), Some(0x3006));
    assert!(!world.shuns(uid, other));
}

#[test]
fn the_points_of_the_goal_win_a_war() {
    let terms = GuildWarTerms {
        goal: 1,
        stake: 1_000,
        ..FREE
    };
    let (mut world, cast, _) = at_war(terms);
    war(&mut world).points = [4_900, 9_000];
    blow(&mut world, cast, 2_000);
    let over = [
        kill(1, 1, &text("Kiro")),
        news(28, &[1, 0, 0, 0]),
        peace(1, 1),
        peace(1, 2),
    ];
    assert_eq!(told(&mut world, cast[0].0), over);
    assert_eq!(roster::guild(&world, 1).prize, 2_000);
    assert!(!world.foes(cast[0].1, cast[1].1));
}

/// Any member may ask what there is, and Hero, the master, has it all.
#[test]
fn the_master_fetches_what_its_guild_has_won() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], npc) = two();
    let ask = |world: &mut World, session| {
        let request = GuildWarRewardRequest { npc_unique_id: npc };
        send(world, session, request);
        told(world, session)
    };
    let fetch = |world: &mut World, session| {
        let request = GuildWarPrizeRequest { npc_unique_id: npc };
        send(world, session, request);
        told(world, session)
    };
    let refused = |opcode, code| vec![(opcode, refusal(code))];
    assert_eq!(ask(&mut world, kiro), refused(0xB114, 3));
    assert_eq!(fetch(&mut world, kiro), refused(0xB113, 3));
    for session in [kiro, rin] {
        select(&mut world, session, npc);
    }
    assert_eq!(ask(&mut world, rin), refused(0xB114, 0x4C0D));
    assert_eq!(ask(&mut world, kiro), refused(0xB114, 0x4C45));
    assert_eq!(fetch(&mut world, kiro), refused(0xB113, 0x4C1E));
    assert_eq!(fetch(&mut world, hero), refused(0xB113, 0x4C45));

    roster::guild_mut(&mut world, 1).prize = 2_000;
    let gold_there = (0xB114, vec![1, 0xD0, 7, 0, 0]);
    assert_eq!(ask(&mut world, kiro), [gold_there]);
    assert_eq!(fetch(&mut world, hero), [gold(102_000), (0xB113, vec![1])]);
    assert_eq!(fetch(&mut world, hero), refused(0xB113, 0x4C45));
    let fetched = [11, 1, 0, 0, 0, 2_000_u64].map(Value::from);
    assert_eq!(item_log_of(world, 1), [fetched.to_vec()]);
}
