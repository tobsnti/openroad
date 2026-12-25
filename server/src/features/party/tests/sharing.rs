//! What the members of a party gain from a monster's death.

use packets::Packet;

use super::five_with;
use crate::features::combat::api::kill;
use crate::features::testing::fight::over;
use crate::features::testing::gold::add_piles;
use crate::features::testing::{found_party, row, teleport};
use crate::refdata::{RefData, PARTY};
use crate::world::{SessionId, World};

const PREY: u32 = 1933;

/// A normal monster of level 7 with 100 HP, which drops gold. Its 1013 EXP, and
/// as many SP-EXP, are what a level 10 character with a mastery at 10 gains
/// alone: neither level nor mastery adds or takes.
fn prey() -> RefData {
    let mut refdata = RefData::default();
    let monster = [(1, "1933"), (9, "1"), (10, "2"), (11, "1"), (12, "1")];
    let values = [(57, "7"), (59, "100"), (79, "1013")];
    refdata
        .add_characters(&row(105, &[&monster[..], &values[..]].concat()))
        .unwrap();
    let levels = "4\t100000\t1\t0\t0\t100\r\n10\t100000\t1\t0\t0\t100\r\n";
    refdata.add_levels(levels).unwrap();
    add_piles(&mut refdata);
    refdata.add_level_gold("7\t28\t59\r\n");
    refdata
}

/// The five, of which Hero and those at `others` are in a party with `setup`,
/// and the prey beside Hero.
fn hunt(setup: u8, others: &[usize]) -> (World, [(SessionId, u32); 5], u32) {
    let (mut world, cast) = five_with(prey());
    let mut members = vec![cast[0]];
    members.extend(others.iter().map(|&other| cast[other]));
    found_party(&mut world, &members, setup);
    let beside = world.player(cast[0].1).unwrap().character.position;
    let prey = world.place_monster(PREY, beside).unwrap();
    (world, cast, prey)
}

/// The monster `prey` dies of the damage each did, the last blow by the last;
/// the EXP and SP-EXP each of the five is told it gained.
fn dies(
    world: &mut World,
    cast: [(SessionId, u32); 5],
    prey: u32,
    damage: &[(usize, u32)],
) -> [Option<(i64, u64)>; 5] {
    let mut struck_last = 0;
    for &(who, damage) in damage {
        struck_last = cast[who].1;
        world.monster_mut(prey).unwrap().hurt(struck_last, damage);
    }
    world.killed(struck_last, prey);
    cast.map(|(session, _)| {
        let mut seen = over(world, session, 1).into_iter();
        seen.find_map(|(_, packet)| match packet {
            Packet::ReceiveExperience(gained) if gained.exp_origin == prey => {
                Some((gained.experience, gained.sp_exp))
            }
            _ => None,
        })
    })
}

/// Hero kills alone; Rin, as high, and Low, at level 4 without a mastery, were
/// near. The party's 1013 are 1013 for the first two and (717, 1673) for Low,
/// and three of them share by 10, 10 and 4 of 24 levels, with 20 % more.
#[test]
fn a_party_that_shares_gains_by_level_for_what_one_of_it_did() {
    let (mut world, cast, prey) = hunt(1, &[2, 3]);
    let gained = dies(&mut world, cast, prey, &[(0, 100)]);
    let (high, low) = (Some((506, 506)), Some((143, 334)));
    assert_eq!(gained, [high, None, high, low, None]);
}

/// Kiro is dead, and Low has gone 1048 units away from Hero, who kills with
/// Rin: the two share as if the party had no others.
#[test]
fn only_who_lives_and_is_near_the_killer_shares() {
    let (mut world, cast, prey) = hunt(1, &[1, 2, 3]);
    assert!(kill(&mut world, cast[1].1));
    teleport(&mut world, cast[3].0, 1900.0, 1900.0);
    let gained = dies(&mut world, cast, prey, &[(0, 60), (2, 40)]);
    let shared = Some((557, 557));
    assert_eq!(gained, [shared, None, shared, None, None]);
}

/// Three in a party that does not share: Hero and Rin did half of the damage
/// each and gain 6 % more than its 506, though Low, the third, is far away.
/// Low did nothing and gains nothing.
#[test]
fn a_party_that_does_not_share_gives_each_3_percent_for_each_other_member() {
    let (mut world, cast, prey) = hunt(0, &[2, 3]);
    teleport(&mut world, cast[3].0, 1900.0, 1900.0);
    let gained = dies(&mut world, cast, prey, &[(0, 50), (2, 50)]);
    let own = Some((536, 536));
    assert_eq!(gained, [own, None, own, None, None]);
}

/// A party monster gives 7.5 times the EXP: 7597 to Hero and (5379, 12551) to
/// Low. Its level 7 is the mean of the two; with Rin the mean is 8, and it gives
/// half. Who does not share goes by its own level.
#[test]
fn a_party_monster_gives_more_but_half_below_the_mean_level() {
    let gained = |setup, others: &[usize], damage: &[(usize, u32)]| {
        let (mut world, cast, prey) = hunt(setup, others);
        let monster = world.monster_mut(prey).unwrap();
        monster.data = monster.data.of_rarity(PARTY);
        dies(&mut world, cast, prey, damage)
    };
    let two = gained(1, &[3], &[(0, 1000)]);
    let whole = (Some((5969, 5969)), Some((1690, 3944)));
    assert_eq!(two, [whole.0, None, None, whole.1, None]);
    let three = gained(1, &[2, 3], &[(0, 1000)]);
    let half = (Some((1899, 1899)), Some((537, 1255)));
    assert_eq!(three, [half.0, None, half.0, half.1, None]);
    let each = gained(0, &[3], &[(0, 500), (3, 500)]);
    let own = (Some((1955, 1955)), Some((2769, 6463)));
    assert_eq!(each, [own.0, None, None, own.1, None]);
}

/// Hero does 30, Rin 25, and Far strikes last and does 45. The gold is Hero's,
/// where the 55 of the party count as one, and else Far's.
#[test]
fn the_gold_is_for_the_best_of_those_that_did_the_most() {
    let owner = |setup| {
        let (mut world, cast, prey) = hunt(setup, &[2]);
        world.fix_gold_drop(1000);
        dies(&mut world, cast, prey, &[(0, 30), (2, 25), (4, 45)]);
        let (_, pile) = world.ground_items().next().expect("a pile falls");
        pile.owner.expect("it is kept for one").jid
    };
    assert_eq!((owner(1), owner(0)), (1, 5));
}
