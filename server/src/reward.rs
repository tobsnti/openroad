//! What a kill gives. Each player that hurt the monster gains EXP and SP-EXP
//! for its share of the damage, by the original server's formula (re-team
//! reading of its GameServer, studio decision 0025 E7) [V original server],
//! and a party that shares its EXP gains as one ([`party::who_gains`]). The
//! killer gets the monster's gold on the ground ([`drop_gold`]). The formula
//! gives 143 of the 147 captured EXP frames exactly, six of them in a party;
//! of the others, three are death penalties, and one may belong to a second
//! character in a parallel session, whose kill it fits [V capture, peer vSRO].
//! The frame names the monster as the origin (142 of 142 EXP frames after a
//! kill) [V capture, peer vSRO].

use std::cmp::Reverse;
use std::f32::consts::TAU;
use std::ops::RangeInclusive;

use crate::features::party::api as party;
use crate::features::progress::api as progress;
use crate::monster::Monster;
use crate::placed::GroundItem;
use crate::refdata::MonsterRef;
use crate::registrar::Registrar;
use crate::sight;
use crate::store::Position;
use crate::tick::STEPS_PER_SECOND;
use crate::walk::{in_region, in_world, Point};
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.on_kill(|world, _, uid| killed(world, uid));
}

/// Monster `uid` died: who hurt it gains its EXP and SP-EXP, and it drops its
/// gold for the killer. That is not who struck last, but who did the most
/// damage in the group that did the most [F OpenVSRO, 3fd41c714]. A group's
/// share is its damage, at most the monster's HP, over that HP, at least a
/// millionth [V original server].
fn killed(world: &mut World, uid: u32) {
    let Some(monster) = world.monster(uid) else {
        return;
    };
    let Some(data) = world.refdata().monster(monster.ref_id) else {
        return;
    };
    let groups = groups(world, &monster.hurt_by);
    let Some(killer) = groups.first().and_then(|group| world.player(group.best)) else {
        return;
    };
    let (owner, at) = (killer.character.id, killer.character.position);
    let mut gains = Vec::new();
    for group in groups {
        let share = (group.damage.min(data.max_hp) as f32 / data.max_hp as f32).clamp(1e-6, 1.0);
        for (gainer, factor) in party::who_gains(world, group.best, at) {
            let Some(c) = world.player(gainer).map(|p| &p.character) else {
                continue;
            };
            let mob_exp = world.refdata().levels().mob_exp(c.level).unwrap_or(0);
            let (exp, sp_exp) = exp_and_sp(&data, share, c.level, &c.masteries, mob_exp);
            gains.push((gainer, times(exp, factor), times(sp_exp, factor)));
        }
    }
    // Only now, for a level-up would change the shares of the others.
    for (gainer, exp, sp_exp) in gains {
        progress::gain(world, gainer, uid, exp, sp_exp);
    }
    drop_gold(world, uid, owner);
}

/// Who hurt a monster and is rewarded as one: a player, or all of a party that
/// shares its EXP.
struct Group {
    party: Option<u32>,
    damage: u32,
    /// The one that did the most of it, by its unique id, and how much.
    best: u32,
    most: u32,
}

/// The groups of the players in `hurt_by` that are still in the game, the one
/// that did the most damage first. Of equal ones that is who hurt the monster
/// first [U]; the original leaves it to chance [F OpenVSRO, 3fd41c714].
fn groups(world: &World, hurt_by: &[(u32, u32)]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for &(uid, damage) in hurt_by {
        if world.player(uid).is_none() {
            continue;
        }
        let party = party::shares_exp_in(world, uid);
        let mut known = groups.iter_mut();
        match known.find(|group| party.is_some() && group.party == party) {
            Some(group) => {
                group.damage += damage;
                if damage > group.most {
                    (group.best, group.most) = (uid, damage);
                }
            }
            None => groups.push(Group {
                party,
                damage,
                best: uid,
                most: damage,
            }),
        }
    }
    groups.sort_by_key(|group| Reverse(group.damage));
    groups
}

/// A gain by a party's `factor`. It counts on the truncated gain and is
/// truncated again [V capture, peer vSRO: 6 of 6]. A small share still leaves
/// 1, as the least a kill gives alone [U].
fn times(gain: u32, factor: f32) -> u32 {
    let share = (f64::from(gain) * f64::from(factor)) as u32;
    share.max(gain.min(1))
}

/// The EXP and SP-EXP a character of `level` with `masteries` gains for a
/// `share` of the monster ([`killed`]). `mob_exp` is column 5 of the
/// character's level in leveldata; without it there is no SP-EXP. The
/// original server's pieces [V original server]:
/// - EXP: ExpToGive times the rarity's factor, the share, the level factors
///   and the mastery factor for EXP; at least 1.
/// - SP-EXP: ExpToGive times 100 times the rarity's factor over `mob_exp`,
///   times the share, the level factors and the mastery factor for SP; at
///   least 1.
///
/// The original also counts its EXP rate, items and events that add, and the
/// play time; this server has none of them. It keeps the original's
/// single-precision values where it stores them.
fn exp_and_sp(
    monster: &MonsterRef,
    share: f32,
    level: u8,
    masteries: &[(u32, u8)],
    mob_exp: u32,
) -> (u32, u32) {
    let rarity = rarity_factor(monster.rarity);
    let (below, above) = level_factors(level, monster.level);
    let (for_exp, for_sp) = mastery_factors(level, masteries);
    let share = f64::from(share);
    let base = (f64::from(rarity) * f64::from(monster.exp)) as f32;
    let exp = f64::from(base) * share * f64::from(below) * f64::from(for_exp) * f64::from(above);
    let sp_exp = match mob_exp {
        0 => 0,
        _ => {
            let sp = f64::from(monster.exp) * (f64::from(rarity) * 100.0) / f64::from(mob_exp)
                * share
                * f64::from(below)
                * f64::from(for_sp)
                * f64::from(above);
            (sp as f32).max(1.0) as u32
        }
    };
    ((exp as u32).max(1), sp_exp)
}

/// The factor of a monster's rarity, its low four bits: a champion gives
/// twice, a giant 15 times, a unique as a normal monster. A party monster
/// (high bits 1) gives 7.5 times and half below the character's level; this
/// server places none.
fn rarity_factor(rarity: u8) -> f32 {
    match rarity & 0xf {
        1 => 2.0,
        4 => 15.0,
        5 => 60.0,
        6 => 4.0,
        7 => 30.0,
        _ => 1.0,
    }
}

/// The two factors of the gap from the character's level to the monster's.
/// The first takes off: 0.9 for a monster 4 to 6 levels below, from 7 below
/// 0.15 less per level, from 11 above 0.02 less per level, never under 0.1.
/// The second adds 3 % for each level above 2 below the character, at most
/// 13 of them.
fn level_factors(level: u8, monster: u8) -> (f32, f32) {
    let gap = i32::from(monster) - i32::from(level);
    let below = match gap {
        -3..=10 => 1.0,
        11.. => 1.0 - (gap - 10) as f32 * 0.02,
        -6..=-4 => 0.9,
        _ => 1.0 - (-gap - 3) as f32 * 0.15,
    };
    let below = if below < 0.1 { 0.1 } else { below.min(1.0) };
    let above = match gap {
        -2.. => (f64::from((gap + 3).min(13)) * f64::from(0.03f32) + 1.0) as f32,
        _ => 1.0,
    };
    (below, above.clamp(1.0, 4.0))
}

/// The factors of the highest mastery level against the character's level,
/// for EXP and for SP: 10 % per level of the gap, one way for each, between
/// 0.1 and 1.9; none from mastery level 121. The original takes the highest
/// level of a list of the character's; that the list is its masteries, the
/// captured kills below bear out [V capture, peer vSRO].
fn mastery_factors(level: u8, masteries: &[(u32, u8)]) -> (f32, f32) {
    let mastery = masteries.iter().map(|m| m.1).max().unwrap_or(0);
    if mastery > 120 {
        return (1.0, 1.0);
    }
    let gap = f64::from(level) - f64::from(mastery);
    let factor = |gap: f64| ((1.0 - gap * f64::from(0.1f32)) as f32).clamp(0.1, 1.9);
    (factor(gap), factor(-gap))
}

/// A normal monster drops gold in two throws, each a pile with chance one half
/// (decision 0021 E2). That follows the vSRO server over 164 kills of the
/// Mangnyang, the Yeoha and the Chakji [V capture, peer vSRO]: no pile in 53
/// (32 %), one in 68 (41 %), two in 43 (26 %), where two throws at one half
/// give 25, 50 and 25 %. By monster it differed, which this rule does not
/// follow [U]: the Mangnyang (level 1) dropped two piles in none of its 55
/// kills, and the Chakji (level 20) dropped none in 3 of its 42.
const THROWS: usize = 2;
const PILE_CHANCE: f32 = 0.5;

/// A pile lands 10 to 30 units from the monster, in any direction and with any
/// heading, as 2189 of 2248 drops of the vSRO server did (median 19.4 units)
/// [V capture, peer vSRO].
const SCATTER: RangeInclusive<f32> = 10.0..=30.0;

/// How many piles one kill drops. The bench may fix the chance
/// (`BENCH_GOLD_DROP_PERMILLE`, bench contract); then one throw at that chance
/// replaces the two, so that a test kill drops at most one pile (lead,
/// 2026-11-21).
fn piles(chance: &mut fastrand::Rng, fixed: Option<u16>) -> usize {
    match fixed {
        Some(permille) => usize::from(chance.u16(0..1000) < permille),
        None => (0..THROWS).filter(|_| chance.f32() < PILE_CHANCE).count(),
    }
}

/// Monster `uid` died, killed for the character with the id `owner`: a normal
/// monster drops its piles of gold, each holding an amount from
/// `levelgold.txt` at the monster's level, and the clients that see where a
/// pile lands are shown it. A unique drops by another rule on the vSRO server
/// (the Tiger Woman 1 to 8 piles of 2850 to 5910 gold in each of 61 kills);
/// that rule is not built, so only normal monsters drop gold yet.
fn drop_gold(world: &mut World, uid: u32, owner: u32) {
    let Some(&Monster {
        ref_id,
        position: at,
        ..
    }) = world.monster(uid)
    else {
        return;
    };
    let data = world.refdata().monster(ref_id);
    let Some(data) = data.filter(|m| m.rarity == 0) else {
        return;
    };
    let Some(gold) = world.refdata().gold_at(data.level) else {
        return;
    };
    let here = in_world(at);
    let fixed = world.gold_drop();
    for _ in 0..piles(world.chance(), fixed) {
        let amount = world.chance().u32(gold.clone());
        let Some((ref_id, decay_ms)) = world.refdata().gold_pile(amount) else {
            continue;
        };
        let chance = world.chance();
        let (angle, distance) = (chance.f32() * TAU, scatter(chance.f32()));
        let spot = Point {
            x: here.x + distance * angle.cos(),
            y: here.y,
            z: here.z + distance * angle.sin(),
        };
        let (region, local) = in_region(spot);
        let item = GroundItem {
            ref_id,
            amount,
            position: Position {
                region,
                x: local.x,
                y: local.y,
                z: local.z,
                heading: world.chance().u16(..),
            },
            owner,
            dropper: uid,
            decays: world.steps() + u64::from(decay_ms) * STEPS_PER_SECOND / 1000,
        };
        let pile = world.place_ground_item(item);
        sight::item_dropped(world, pile);
    }
}

/// The distance of a pile from its monster for a roll in 0..1.
fn scatter(roll: f32) -> f32 {
    SCATTER.start() + roll * (SCATTER.end() - SCATTER.start())
}

#[cfg(test)]
mod test {
    use super::*;

    fn monster(exp: u32, level: u8, rarity: u8) -> MonsterRef {
        MonsterRef {
            max_hp: 1,
            rarity,
            level,
            exp,
            ..MonsterRef::default()
        }
    }

    /// A Chinese character's masteries (257 to 259, 273 to 276) at `levels`,
    /// as 0x3013 lists them.
    fn chinese(levels: [u8; 7]) -> Vec<(u32, u8)> {
        [257, 258, 259, 273, 274, 275, 276]
            .into_iter()
            .zip(levels)
            .collect()
    }

    /// Kills alone on the vSRO server and what its 0x3056 gave, with the
    /// monster from the spawn before and the level and masteries from the
    /// 0x3013 before [V capture, peer vSRO]; column 5 from `leveldata.txt:1`,
    /// `:5`, `:8`, `:21` and `:31`.
    #[test]
    fn a_kill_gives_what_the_vsro_server_gave() {
        let (mangnyang, champion) = (monster(24, 1, 0), monster(24, 1, 1));
        let (none, fives, sevens) = (
            chinese([0; 7]),
            chinese([5, 0, 0, 0, 0, 5, 0]),
            chinese([7, 0, 0, 0, 5, 7, 0]),
        );
        // `packet_dump/0x3056.log:19`: level 1, no mastery
        assert_eq!(exp_and_sp(&mangnyang, 1.0, 1, &none, 24), (23, 119));
        // `0x3056.log:34`: MOB_CH_YEOHA_CLON, 5 levels above
        let yeoha = monster(235, 10, 0);
        assert_eq!(exp_and_sp(&yeoha, 1.0, 5, &fives, 118), (291, 246));
        // `admin4/0x3056.log:1`: a champion 7 levels below
        assert_eq!(exp_and_sp(&champion, 1.0, 8, &sevens, 188), (17, 11));
        // `admin6/0x3056.log:7`: a champion MOB_CH_CHAKJI, no mastery at 21
        let chakji = monster(470, 20, 1);
        assert_eq!(exp_and_sp(&chakji, 1.0, 21, &none, 498), (99, 380));
        // `0x3056.log:51`: 30 levels below, both floors and the least of 1
        assert_eq!(exp_and_sp(&mangnyang, 1.0, 31, &sevens, 884), (1, 1));
    }

    /// Level gaps that no capture reaches, for a level 10 character with
    /// mastery 10 (column 5 of level 10 is 235): 20 above (2 % less per level
    /// past 10, the bonus at its 13 levels), 11 above (the first level less)
    /// and 5 below (0.9, no bonus). The values are the re-team's model of the
    /// formula, which gives the captures above exactly.
    #[test]
    fn the_level_gap_follows_the_formula() {
        let at = |level| exp_and_sp(&monster(1000, level, 0), 1.0, 10, &[(257, 10)], 235);
        let got = [at(30), at(21), at(5)];
        assert_eq!(got, [(1112, 473), (1362, 579), (899, 382)]);
    }

    /// Champions killed in a party of three that did not share its EXP
    /// [V capture, peer vSRO]: a Chakji by a level 21 character without
    /// masteries (`admin6/0x3056.log:8`) and a Yeoha by a level 17 one with a
    /// mastery at 17 (`gui/0x3056.log:1`). Alone they give 99 and 380, and 187
    /// and 46.
    #[test]
    fn a_partys_factor_counts_on_the_truncated_gain() {
        let of_three = |gain| times(gain, 1.06);
        assert_eq!([99, 380].map(of_three), [104, 402]);
        assert_eq!([187, 46].map(of_three), [198, 48]);
        assert_eq!((times(1, 0.55), times(0, 0.55)), (1, 0));
    }

    /// The YEOHA_CLON kill above, for half of the damage.
    #[test]
    fn half_the_damage_gives_about_half() {
        let fives = chinese([5, 0, 0, 0, 0, 5, 0]);
        assert_eq!(
            exp_and_sp(&monster(235, 10, 0), 0.5, 5, &fives, 118),
            (145, 123)
        );
    }

    /// Over 10,000 kills the share of none, one and two piles is a quarter, a
    /// half and a quarter, within one percent.
    #[test]
    fn two_throws_at_one_half() {
        let mut chance = fastrand::Rng::with_seed(19);
        let mut count = [0u32; 3];
        for _ in 0..10_000 {
            count[piles(&mut chance, None)] += 1;
        }
        let near = |n: u32, share: u32| n.abs_diff(share * 100) <= 100;
        assert!(
            near(count[0], 25) && near(count[1], 50) && near(count[2], 25),
            "{count:?}"
        );
    }

    /// With the bench's chance fixed, one throw: at 1000 a pile every time, at
    /// 0 never, at 250 in a quarter of 10,000 kills, within one percent; never
    /// two.
    #[test]
    fn one_throw_at_a_fixed_chance() {
        let mut chance = fastrand::Rng::with_seed(19);
        let mut count = |permille| {
            let mut count = [0u32; 3];
            for _ in 0..10_000 {
                count[piles(&mut chance, Some(permille))] += 1;
            }
            count
        };
        assert_eq!((count(1000), count(0)), ([0, 10_000, 0], [10_000, 0, 0]));
        let quarter = count(250);
        assert!(
            quarter[1].abs_diff(2500) <= 100 && quarter[2] == 0,
            "{quarter:?}"
        );
    }
}
