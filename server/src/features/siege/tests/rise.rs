//! Where whoever dies in the war for the fortress of Jangan comes back to. Hero's guild holds
//! it, Kiro's is of its union, and Zoe's attacks.

use packets::agent::ingame::{CharacterDied, GetUpRequest};

use super::applications::{allies, crowd_in, rises};
use super::build::{builds, with_items, CAMP, CAMP_PLACE};
use super::structures::{fortress, inside, structure, BUILT_POST, INSIDE, OUTSIDE, REVIVAL, TOWER};
use super::*;
use crate::features::combat::api::{kill, strike};
use crate::features::siege::war::{begin, end};
use crate::features::testing::fight::untouchable_for;
use crate::features::testing::{steps, REGION};
use crate::refdata::AttackSkill;
use crate::tick::STEPS_PER_SECOND;
use crate::values;
use crate::walk::distance;

/// All three are in the fortress, five seconds after a war of an hour has begun.
pub(super) fn sides() -> (World, [(SessionId, u32); 3]) {
    sides_in(with_items(fortress()))
}

pub(super) fn sides_in(refdata: RefData) -> (World, [(SessionId, u32); 3]) {
    let (mut world, cast) = crowd_in(refdata);
    let [hero, kiro, zoe] = [cast[0], cast[1], cast[2]];
    for (who, guild) in [(hero, "Reds"), (kiro, "Blues"), (zoe, "Greens")] {
        founds(&mut world, who.0, guild);
        rises(&mut world, who);
    }
    allies(&mut world, hero.0, kiro);
    assert!(give(&mut world, 1, hero.1));
    for (_, uid) in [kiro, zoe] {
        assert!(apply(&mut world, 1, uid));
    }
    assert!(begin(&mut world, 60));
    steps(&mut world, 5 * STEPS_PER_SECOND);
    let cast = [hero, kiro, zoe].map(|who| (who.0, goes_in(&mut world, who)));
    (world, cast)
}

fn asks(world: &mut World, session: SessionId) {
    let option = GetUpRequest::RETURN_TO_TOWN;
    send(world, session, GetUpRequest { option });
}

/// The character dies and is on its way back as soon as it may be.
fn falls(world: &mut World, (session, uid): (SessionId, u32)) {
    assert!(kill(world, uid));
    steps(world, 15 * STEPS_PER_SECOND);
    asks(world, session);
}

/// The character dies and comes back: its new unique id, and where it is.
fn comes_back(world: &mut World, who: (SessionId, u32)) -> (u32, Position) {
    falls(world, who);
    let uid = arrive(world, who.0);
    (uid, world.player(uid).unwrap().character.position)
}

#[test]
fn each_side_comes_back_by_its_own_gate() {
    let (mut world, cast) = sides();
    let ways = cast.map(|who| comes_back(&mut world, who).1);
    let gates = [
        (REVIVAL, 795.0, 1407.0),
        (INSIDE, 812.0, 677.0),
        (OUTSIDE, 465.0, 363.0),
    ];
    assert_eq!(ways.map(|at| (at.region, at.x, at.z)), gates);
}

/// The place for the post is the fifth of the places in the fortress.
#[test]
fn a_guild_with_a_command_post_comes_back_around_it() {
    let (mut world, [_, _, zoe]) = sides();
    builds(&mut world, zoe, CAMP, (1, CAMP_PLACE));
    let (uid, at) = comes_back(&mut world, zoe);
    let far = distance(inside(954.0), at);
    assert!((249.0..251.0).contains(&far), "{far}");
    let post = structure(&world, BUILT_POST);
    world.monster_mut(post).unwrap().hp = 0;
    world.structure_struck(uid, post, 1);
    let (_, at) = comes_back(&mut world, (zoe.0, uid));
    assert_eq!(at.region, OUTSIDE);
}

/// Kiro asks a step too early, and not again.
#[test]
fn the_dead_of_a_war_lie_for_fifteen_seconds_and_for_three_minutes_at_most() {
    let (mut world, [_, kiro, _]) = sides();
    assert!(kill(&mut world, kiro.1));
    let lies = |world: &World| world.uid(kiro.0).is_ok();
    steps(&mut world, 15 * STEPS_PER_SECOND - 1);
    asks(&mut world, kiro.0);
    steps(&mut world, 165 * STEPS_PER_SECOND);
    assert!(lies(&world));
    world.step();
    assert!(!lies(&world));
    let uid = arrive(&mut world, kiro.0);
    let kiro = &world.player(uid).unwrap().character;
    let (max_hp, _) = values::maxima(kiro, &world.boosts(uid));
    assert_eq!((kiro.position.region, kiro.hp), (INSIDE, max_hp));
}

/// In peace the tower would be a monster.
#[test]
fn who_a_tower_kills_in_a_war_dies_of_the_war() {
    let (mut world, [_, _, zoe]) = sides();
    let tower = structure(&world, TOWER);
    let blow = AttackSkill {
        hits: 1,
        percent: 100,
        adds: (1e6, 1e6),
        ..AttackSkill::default()
    };
    strike(&mut world, tower, zoe.1, blow);
    let died = (0x3011, vec![CharacterDied::FORTRESS_WAR]);
    assert!(frames(&mut world, zoe.0).contains(&died));
}

#[test]
fn who_comes_back_into_a_fortress_is_untouchable_for_eleven_seconds() {
    let (mut world, [hero, ..]) = sides();
    falls(&mut world, hero);
    let lasts = untouchable_for(&mut world, hero.0);
    assert_eq!(lasts, 11 * STEPS_PER_SECOND);
}

/// Zoe lies in the fortress when the war ends.
#[test]
fn the_dead_that_are_put_out_of_a_fortress_get_up() {
    let (mut world, [_, _, zoe]) = sides();
    assert!(kill(&mut world, zoe.1));
    assert!(end(&mut world));
    let uid = arrive(&mut world, zoe.0);
    let zoe = world.player(uid).unwrap();
    let (max_hp, _) = values::maxima(&zoe.character, &world.boosts(uid));
    let at = zoe.character.position.region;
    assert_eq!((at, zoe.dead, zoe.character.hp), (REGION, false, max_hp));
}
