//! What the fortress of Jangan brings the guild that holds it when the war is over. Hero is the
//! master of that guild, Kiro is in its union, and Zoe is in neither.

use super::build::{with_items, SCROLL};
use super::deeds::scrolls;
use super::rise::sides_in;
use super::structures::fortress;
use super::war::heard;
use super::*;
use crate::features::siege::war::end;
use crate::store::BAG_START;

/// `fortress` brings `count` of `value`, and the EXP of a monster of the level 20 is 10.
fn brings(fortress_id: u32, kind: u8, value: u32, count: u16) -> RefData {
    let mut refdata = with_items(fortress());
    refdata.add_levels("20\t282000\t53\t0\t0\t10\n").unwrap();
    let row = format!("1\t{fortress_id}\t{kind}\t{value}\t{count}\n");
    refdata.add_war_rewards([&row, "", ""]).unwrap();
    refdata
}

/// What they hear of it when the war ends.
fn hear(world: &mut World, cast: [(SessionId, u32); 3]) -> [Vec<SiegeUpdate>; 3] {
    assert!(end(world));
    let is_of_it = |update: &SiegeUpdate| {
        let is_full = matches!(update, SiegeUpdate::RewardDidNotFit { .. });
        is_full || *update == SiegeUpdate::Rewarded
    };
    cast.map(|(session, _)| {
        let mut heard = heard(world, session);
        heard.retain(is_of_it);
        heard
    })
}

#[test]
fn an_item_is_for_the_master_of_the_guild() {
    let (mut world, cast) = sides_in(brings(1, 1, SCROLL, 2));
    let told = hear(&mut world, cast);
    assert_eq!(told, [vec![SiegeUpdate::Rewarded], vec![], vec![]]);
    assert_eq!(cast.map(|who| scrolls(&world, who)), [2, 0, 0]);
}

#[test]
fn an_item_that_the_master_has_no_room_for_is_lost() {
    let (mut world, cast) = sides_in(brings(1, 1, SCROLL, 2));
    let hero = &mut world.player_mut(cast[0].1).unwrap().character;
    hero.inventory_size = BAG_START;
    let told = hear(&mut world, cast);
    let full = SiegeUpdate::RewardDidNotFit { other: 0 };
    let of_hero = vec![full, SiegeUpdate::Rewarded];
    assert_eq!(told, [of_hero, vec![], vec![]]);
    assert_eq!(cast.map(|who| scrolls(&world, who)), [0; 3]);
}

/// Four hundred make a skill point.
#[test]
fn sp_exp_is_for_everybody_of_the_union_in_the_fortress() {
    for (is_there, of_kiro) in [(true, (1, 200)), (false, (0, 0))] {
        let (mut world, cast) = sides_in(brings(1, 5, 60, 0));
        if !is_there {
            let in_town = rich("Kiro", 970.0).position;
            let kiro = world.player_mut(cast[1].1).unwrap();
            kiro.character.position = in_town;
        }
        let told = hear(&mut world, cast);
        let hears = || vec![SiegeUpdate::Rewarded];
        assert_eq!(told, [hears(), hears(), vec![]]);
        let points = cast.map(|(_, uid)| {
            let character = &world.player(uid).unwrap().character;
            (character.skill_points, character.skill_exp)
        });
        assert_eq!(points, [(1, 200), of_kiro, (0, 0)]);
    }
}

#[test]
fn a_fortress_brings_nothing_without_a_reward_or_a_guild() {
    for refdata in [fortress(), brings(6, 1, SCROLL, 2)] {
        let (mut world, cast) = sides_in(refdata);
        assert_eq!(hear(&mut world, cast), [vec![], vec![], vec![]]);
    }
}
