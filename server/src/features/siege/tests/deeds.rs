//! What it brings to bring down towers, gates, guards and characters in the war for the fortress
//! of Jangan.

use super::build::{with_items, SCROLL};
use super::guards::{posts, with_guards, GUARD};
use super::ranks::slays;
use super::rise::sides_in;
use super::structures::{fortress, inside, structure, GATE, TOWER};
use super::war::{comes_to_war, fells, war_in};
use super::*;
use crate::features::siege::deeds::brought_down;
use crate::features::siege::structures::repair;
use crate::features::siege::war::end;
use crate::features::testing::found_party;

/// The EXP of a monster is 10 for the level 20 and 8 for 15. A tower brings three times as much
/// SP-EXP, a guard twice and the first character four times, and every second gate a scroll.
fn rewarded(refdata: RefData) -> RefData {
    let mut refdata = with_items(refdata);
    let levels = [("10", "5"), ("15", "8"), ("20", "10")];
    let levels = levels.map(|(level, exp)| format!("{level}\t282000\t53\t0\t0\t{exp}\n"));
    refdata.add_levels(&levels.concat()).unwrap();
    let deeds = "1\t1\tDESTROY_GUARD_TOWER\t1\t1\t0\n\
                 1\t2\tDESTROY_GATE\t2\t2\t0\n\
                 1\t3\tKILL_GUARD\t6\t1\t0\n\
                 1\t4\tKILL_PLAYER\t7\t1\t1\n";
    let bring = format!("1\t1\t2\t0\t3\n1\t2\t1\t{SCROLL}\t1\n1\t3\t2\t0\t2\n1\t4\t2\t0\t4\n");
    refdata.add_war_rewards(["", deeds, &bring]).unwrap();
    refdata
}

fn sp_exp(world: &World, (_, uid): (SessionId, u32)) -> u32 {
    world.player(uid).unwrap().character.skill_exp
}

pub(super) fn scrolls(world: &World, (_, uid): (SessionId, u32)) -> u16 {
    let bag = &world.player(uid).unwrap().character.bag;
    let scrolls = bag.iter().filter(|item| item.ref_id == SCROLL);
    scrolls.map(|item| item.count).sum()
}

#[test]
fn every_tower_and_guard_brings_sp_exp() {
    let (mut world, cast) = siege_in(rewarded(with_guards()));
    posts(&mut world, cast[0], 1, inside(953.0));
    let [_, kiro, zoe, _] = comes_to_war(&mut world, cast);
    let [tower, guard] = [TOWER, GUARD].map(|id| structure(&world, id));
    fells(&mut world, zoe.0, guard);
    assert_eq!(sp_exp(&world, zoe), 20);
    fells(&mut world, kiro.0, tower);
    assert_eq!(sp_exp(&world, kiro), 30);
    repair(&mut world, tower);
    fells(&mut world, kiro.0, tower);
    assert_eq!([kiro, zoe].map(|who| sp_exp(&world, who)), [60, 20]);
}

/// Zoe has the last hit every time.
#[test]
fn a_deed_is_of_who_did_the_most_to_what_fell() {
    let (mut world, [hero, kiro, zoe, _]) = war_in(rewarded(fortress()));
    let tower = structure(&world, TOWER);
    let gone = 1;
    for (hurt, whose) in [
        ([(kiro.1, 6), (zoe.1, 5)], kiro),
        ([(kiro.1, 5), (zoe.1, 5)], kiro),
        ([(kiro.1, 5), (zoe.1, 6)], zoe),
        ([(gone, 6), (kiro.1, 5)], zoe),
    ] {
        let before = sp_exp(&world, whose);
        world.monster_mut(tower).unwrap().hurt_by = hurt.into();
        brought_down(&mut world, zoe.1, tower);
        assert_eq!(sp_exp(&world, whose), before + 30, "{hurt:?}");
    }
    world.struck(kiro.1, hero.1, 5000);
    slays(&mut world, zoe.0, hero.1);
    assert_eq!([kiro, zoe].map(|who| sp_exp(&world, who)), [100, 60]);
}

#[test]
fn a_deed_of_many_is_done_with_the_last_of_them() {
    let (mut world, [hero, ..]) = war_in(rewarded(fortress()));
    let gate = structure(&world, GATE);
    let mut one_more = || {
        brought_down(&mut world, hero.1, gate);
        scrolls(&world, hero)
    };
    assert_eq!([(); 5].map(|()| one_more()), [0, 1, 1, 2, 2]);
    assert!(end(&mut world));
    let mut one_more = || {
        brought_down(&mut world, hero.1, gate);
        scrolls(&world, hero)
    };
    assert_eq!([(); 2].map(|()| one_more()), [2, 3], "the war after it");
}

#[test]
fn a_deed_whose_count_goes_on_is_done_once() {
    let (mut world, [hero, kiro, zoe]) = sides_in(rewarded(fortress()));
    for who in [hero, kiro] {
        slays(&mut world, zoe.0, who.1);
        assert_eq!(sp_exp(&world, zoe), 40);
    }
}

/// Kiro has the level 10.
#[test]
fn a_party_shares_what_a_deed_brings() {
    let (mut world, cast) = sides_in(rewarded(fortress()));
    let [hero, kiro, _] = cast;
    found_party(&mut world, &[hero, kiro], 0);
    world.player_mut(kiro.1).unwrap().character.level = 10;
    let [tower, gate] = [TOWER, GATE].map(|id| structure(&world, id));
    for uid in [tower, gate, gate] {
        brought_down(&mut world, hero.1, uid);
    }
    let have = |world: &World| cast.map(|who| (sp_exp(world, who), scrolls(world, who)));
    assert_eq!(have(&world), [(12, 1), (12, 1), (0, 0)]);
    world.player_mut(kiro.1).unwrap().dead = true;
    brought_down(&mut world, hero.1, tower);
    assert_eq!(have(&world), [(24, 1), (12, 1), (0, 0)]);
}
