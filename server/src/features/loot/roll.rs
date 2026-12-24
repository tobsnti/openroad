//! What falls when a monster dies. Nothing else decides it, so the rule by the
//! original's drop tables takes the place of [`roll`] (decision 0029 E4).

use crate::refdata::MonsterRef;
use crate::world::World;

/// A normal monster drops gold in two throws, each a pile with chance one half
/// (decision 0021 E2). That follows the vSRO server over 164 kills of the
/// Mangnyang, the Yeoha and the Chakji [V capture, peer vSRO]: no pile in 53
/// (32 %), one in 68 (41 %), two in 43 (26 %), where two throws at one half
/// give 25, 50 and 25 %. By monster it differed, which this rule does not
/// follow [U]: the Mangnyang (level 1) dropped two piles in none of its 55
/// kills, and the Chakji (level 20) dropped none in 3 of its 42.
const THROWS: usize = 2;
const PILE_CHANCE: f32 = 0.5;

/// The piles of gold that `monster` drops, by the amount in each: one from
/// `levelgold.txt` at its level. A unique drops by another rule on the vSRO
/// server (the Tiger Woman 1 to 8 piles of 2850 to 5910 gold in each of 61
/// kills); that rule is not built, so only normal monsters drop gold yet.
pub(super) fn roll(world: &mut World, monster: &MonsterRef) -> Vec<u32> {
    let gold = world.refdata().gold_at(monster.level);
    let Some(gold) = gold.filter(|_| monster.rarity == 0) else {
        return Vec::new();
    };
    let fixed = world.gold_drop();
    let chance = world.chance();
    let piles = piles(chance, fixed);
    (0..piles).map(|_| chance.u32(gold.clone())).collect()
}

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

#[cfg(test)]
mod test {
    use super::*;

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
