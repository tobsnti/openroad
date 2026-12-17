//! The damage of an attack on a monster, by the rules of the original
//! server (re-team reading of its GameServer, 2026-12-16) [V original server],
//! which 7,304 captured hits of 18 sessions on five monsters bear out
//! [V capture, peer vSRO].
//!
//! A hit lands between the attacker's least and most physical attack, where a
//! roll in percent says. The roll centres on the hit chance, half of HR over
//! the monster's parry plus the level lead, kept between 10 and 90, and strays
//! to either side by the least of three draws, so it seldom strays far. The
//! monster's absorption divides that attack and its defence takes off; the
//! attack's share, the passive skills' 'dru', a critical, the level lead and
//! the STR balance multiply what is left. Every step stays in single
//! precision, as in the original.
//!
//! A monster with a BR blocks with that chance, drawn as a critical is: after
//! the critical, from a counter of its own. A blocked hit deals nothing.
//!
//! Not modelled yet: imbues, the target's part of the critical chance, and
//! magical attacks, which this reckons as physical.

use fastrand::Rng;

use crate::refdata::{AttackSkill, MonsterRef, RefData};
use crate::store::Character;
use crate::values;

/// The original's draws are `rand()`, 0 to 32767.
const RAND_MAX: u32 = 32767;

/// Each level above the monster's adds 3 % to the hit chance and to the
/// damage, 30 % at most.
const LEAD_PER_LEVEL: f32 = 0.03;
const LEAD_MOST: f32 = 0.3;

/// The most a hit deals, what its three bytes on the wire hold.
const MOST: f32 = 16_777_215.0;

/// What a character brings to a hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Hitter {
    /// The physical attack, least and most, not truncated.
    pub attack: (f32, f32),
    pub hit: f32,
    pub strength: f32,
    /// The level and the highest level as they are now: the original counts
    /// a level-up at once, before the next 0x3013 tells it.
    pub level: u8,
    pub max_level: u8,
    /// The attack's share and the passive skills' 'dru', in percent.
    pub percent: f32,
    pub bonus: f32,
    /// The chance of a critical ([`comes_up`]).
    pub critical: i32,
}

/// What `c` brings to a hit with `skill`. The skill's adds join its attack,
/// and the skill's mastery grows both; for a basic attack, which adds
/// nothing, that is the weapon's mastery, as in 0x303D [V original server].
/// Its chance of a critical is the CHR of its items if the attack's 'att'
/// kind has 4 (the melee and the bow basic attacks; the staff's and the
/// wand's have not), 0 otherwise.
pub(crate) fn hitter(c: &Character, skill: &AttackSkill, refdata: &RefData) -> Hitter {
    let stats = (c.strength, c.intellect);
    let v = values::of(c.level, stats, &c.masteries, &c.equipment, refdata);
    let chance = if skill.critical { v.critical } else { 0 };
    let growth = skill
        .masteries
        .map_or(1.0, |pair| values::growth(&c.masteries, pair));
    let grown = |base: f32, add: f32| values::grown(base + add, growth);
    Hitter {
        attack: (
            grown(v.phy_base.0, skill.adds.0),
            grown(v.phy_base.1, skill.adds.1),
        ),
        hit: f32::from(v.hit),
        strength: f32::from(c.strength),
        level: c.level,
        max_level: c.max_level,
        percent: f32::from(skill.percent),
        bonus: refdata.passive_bonus(&c.skills),
        critical: i32::from(chance),
    }
}

/// Whether a chance of `chance` percent comes up for the next hit with a
/// skill: the original's draw for a critical and for a block. `counter` is
/// that skill's counter for it in this session, started at the chance: a draw
/// of 0 to 100 at or under the counter comes up. That takes 100 off the
/// counter, and every hit adds `chance`, so over any run one hit in
/// 100 / `chance` comes up, give or take one. Without a chance nothing does
/// [S]: re-team's reading leaves it open, and 31 captured hits without CHR
/// had no critical. For a chance of 100 or more the original keeps no
/// counter [V original server]; this one does, and no BR of the user's data
/// is over 40.
pub(crate) fn comes_up(counter: &mut i32, chance: i32, rng: &mut Rng) -> bool {
    if chance <= 0 {
        return false;
    }
    let up = (rng.u32(..=RAND_MAX) % 101) as i32 <= *counter;
    *counter += if up { chance - 100 } else { chance };
    up
}

/// The amount of one hit of `h` on `target`.
pub(crate) fn hit(h: &Hitter, target: &MonsterRef, critical: bool, rng: &mut Rng) -> u32 {
    let above = f32::from(h.level) - f32::from(target.level);
    let lead = (above * LEAD_PER_LEVEL).clamp(0.0, LEAD_MOST);
    let centre = ((lead + h.hit / target.parry * 0.5) * 100.0).clamp(10.0, 90.0);
    let stray = 100.0 * draw(rng).min(draw(rng)).min(draw(rng));
    let side = if rng.bool() { -1.0 } else { 1.0 };
    let roll = (centre + side * stray).clamp(0.0, 100.0);
    let (least, most) = h.attack;
    let base = least + (most - least) * roll / 100.0;
    let mut x = (base / (target.absorption / 100.0 + 1.0) - target.defense).max(0.0);
    x = h.percent * x / 100.0;
    x *= 1.0 + h.bonus / 100.0;
    if critical {
        x *= 2.0;
    }
    x *= 1.0 + lead;
    x *= balance(h.strength, h.max_level);
    // At or under a twentieth of the attack rolled, the hit is a draw
    // between 1 and a tenth of that attack.
    if 0.05 * base >= x {
        let tenth = base * 10.0 / 100.0;
        let tenth = if tenth > 0.0 { tenth } else { 1.0 };
        x = (tenth - 1.0) * draw(rng) + 1.0;
    }
    x.clamp(0.0, MOST) as u32
}

/// A draw of 0 to 1.
fn draw(rng: &mut Rng) -> f32 {
    rng.u32(..=RAND_MAX) as f32 / RAND_MAX as f32
}

/// The STR balance of a character with `strength` whose highest level is
/// `max_level`: STR plus 16 plus 2 a level past the first, over 6/7 of 56 plus
/// 7 a level past the first, 1.2 at most.
fn balance(strength: f32, max_level: u8) -> f32 {
    let past = f32::from(max_level) - 1.0;
    let due = (past * 7.0 + 56.0) * (6.0 / 7.0);
    ((strength + 16.0 + 2.0 * past) / due).clamp(0.0, 1.2)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::store::Position;

    /// Captured hits whose inputs agree, most hits first: the physical attack,
    /// HR and STR of the last 0x303D before them, the level and the highest
    /// level, the monster, the attack's share, critical or not, 'dru', and the
    /// least and the most amount seen. They are the basic attacks' 7,304 hits
    /// without an imbue in `packet_dump` and its folders admin4, admin6 and gui
    /// (0xB070), with the hit count of each group.
    type Group = (
        (u16, u16),
        u16,
        u16,
        (u8, u8),
        u32,
        u16,
        bool,
        u16,
        (u32, u32),
    );
    const GROUPS: [Group; 35] = [
        ((153, 171), 91, 40, (21, 21), 1956, 60, false, 0, (22, 27)), // 3732
        ((39, 43), 42, 48, (8, 8), 1943, 60, false, 0, (7, 9)),       // 1978
        ((39, 43), 43, 49, (9, 9), 1943, 60, false, 0, (7, 9)),       // 796
        ((34, 38), 55, 40, (21, 21), 1956, 60, false, 0, (1, 3)),     // 184
        ((34, 38), 39, 36, (5, 5), 1942, 60, false, 0, (2, 4)),       // 124
        ((102, 113), 91, 40, (21, 21), 1954, 60, false, 0, (15, 18)), // 91
        ((27, 30), 35, 20, (1, 1), 1943, 60, false, 0, (1, 2)),       // 77
        ((89, 107), 76, 36, (17, 17), 1943, 117, false, 1, (53, 63)), // 45
        ((153, 171), 91, 40, (21, 21), 1956, 60, true, 0, (46, 55)),  // 38
        ((27, 30), 35, 20, (1, 1), 1933, 60, false, 0, (9, 10)),      // 28
        ((34, 38), 55, 40, (21, 21), 1933, 60, false, 0, (12, 13)),   // 28
        ((39, 43), 42, 48, (8, 8), 1933, 60, false, 0, (20, 22)),     // 22
        ((39, 43), 42, 48, (8, 8), 1943, 60, true, 0, (14, 18)),      // 20
        ((89, 107), 76, 36, (17, 17), 1956, 117, false, 1, (7, 17)),  // 19
        ((29, 34), 35, 20, (1, 1), 1933, 117, false, 0, (19, 23)),    // 16
        ((12, 19), 31, 40, (21, 21), 1933, 150, false, 0, (7, 13)),   // 14
        ((39, 43), 43, 49, (9, 9), 1933, 60, false, 0, (20, 22)),     // 14
        ((14, 24), 19, 49, (9, 9), 1933, 150, false, 0, (12, 26)),    // 12
        ((89, 107), 76, 36, (17, 17), 1933, 117, false, 1, (77, 89)), // 12
        ((39, 43), 43, 49, (9, 9), 1943, 60, true, 0, (15, 17)),      // 9
        ((29, 34), 36, 21, (2, 2), 1943, 117, false, 0, (4, 8)),      // 7
        ((29, 34), 36, 21, (2, 2), 1933, 117, false, 0, (19, 23)),    // 6
        ((14, 16), 19, 49, (9, 9), 1933, 150, false, 0, (13, 15)),    // 5
        ((29, 34), 35, 20, (1, 1), 1943, 117, false, 0, (3, 6)),      // 5
        ((102, 113), 91, 40, (21, 21), 1933, 60, false, 0, (43, 46)), // 4
        ((89, 107), 76, 36, (17, 17), 1943, 117, true, 1, (109, 123)), // 3
        ((89, 107), 76, 36, (17, 17), 1956, 117, true, 1, (15, 31)),  // 3
        ((102, 113), 91, 40, (21, 21), 1954, 60, true, 0, (33, 37)),  // 3
        ((34, 38), 39, 36, (5, 5), 1942, 60, true, 0, (5, 7)),        // 2
        ((34, 38), 55, 40, (21, 21), 1956, 60, true, 0, (3, 3)),      // 2
        ((27, 30), 35, 20, (1, 1), 1933, 60, true, 0, (20, 20)),      // 1
        ((27, 30), 35, 20, (1, 1), 1943, 60, true, 0, (3, 3)),        // 1
        ((29, 34), 35, 20, (1, 1), 1933, 117, true, 0, (44, 44)),     // 1
        ((34, 38), 55, 40, (21, 21), 1933, 60, true, 0, (24, 24)),    // 1
        ((39, 43), 43, 49, (9, 9), 1933, 60, true, 0, (44, 44)),      // 1
    ];

    /// The level, PD, PAR and ER of the five monsters in the user's data
    /// (`characterdata_5000.txt:27`, `:36`, `:37`, `:48` and `:50`).
    fn monster(id: u32) -> MonsterRef {
        let (level, defense, absorption, parry) = match id {
            1933 => (1, 7.0, 1.0, 27.0),
            1942 => (10, 26.0, 10.0, 45.0),
            1943 => (10, 22.0, 10.0, 45.0),
            1954 => (20, 42.0, 20.0, 65.0),
            1956 => (20, 64.0, 20.0, 65.0),
            other => panic!("{other}"),
        };
        MonsterRef {
            level,
            defense,
            absorption,
            parry,
            ..MonsterRef::default()
        }
    }

    /// `n` hits of group `g`, `fraction` the parts of its attack that 0x303D
    /// truncated.
    fn hits(g: &Group, fraction: (f32, f32), n: usize) -> impl Iterator<Item = u32> {
        let ((least, most), hit, strength, levels, id, percent, critical, bonus, _) = *g;
        let h = Hitter {
            attack: (f32::from(least) + fraction.0, f32::from(most) + fraction.1),
            hit: f32::from(hit),
            strength: f32::from(strength),
            level: levels.0,
            max_level: levels.1,
            percent: f32::from(percent),
            bonus: f32::from(bonus),
            critical: 0,
        };
        let (target, mut rng) = (monster(id), Rng::with_seed(7));
        (0..n).map(move |_| super::hit(&h, &target, critical, &mut rng))
    }

    /// Every amount seen is one the rules give its group, whatever 0x303D
    /// truncated: the amount grows with both parts, so their least and their
    /// most bound it.
    #[test]
    fn every_hit_seen_is_one_the_rules_give() {
        const N: usize = 50_000;
        for g in &GROUPS {
            let all = hits(g, (0.0, 0.0), N).chain(hits(g, (0.999, 0.999), N));
            let (lo, hi) = all.fold((u32::MAX, 0), |(lo, hi), a| (lo.min(a), hi.max(a)));
            let seen = g.8;
            assert!(lo <= seen.0 && seen.1 <= hi, "{g:?}: {lo}..={hi}");
        }
    }

    /// The five groups of over 100 hits: the count of each amount from the
    /// least seen up, and the distance a sample of that size from the rules
    /// stays under 19 times in 20.
    const SPREADS: [(u32, &[u32], f64); 5] = [
        (22, &[81, 219, 435, 733, 925, 1339], 0.021),
        (7, &[961, 876, 141], 0.025),
        (7, &[413, 338, 45], 0.036),
        (1, &[81, 69, 34], 0.078),
        (2, &[32, 76, 16], 0.087),
    ];

    /// The total variation distance of the amounts group `i` of [`SPREADS`]
    /// was seen with from those of the rules at `fraction`.
    fn distance(i: usize, fraction: (f32, f32)) -> f64 {
        const N: usize = 20_000;
        let (least, seen, _) = SPREADS[i];
        let mut drawn: HashMap<u32, usize> = HashMap::new();
        for a in hits(&GROUPS[i], fraction, N) {
            *drawn.entry(a).or_default() += 1;
        }
        let share = |count: usize| count as f64 / N as f64;
        let total = f64::from(seen.iter().sum::<u32>());
        let mut sum = 0.0;
        for (a, &count) in (least..).zip(seen) {
            sum += (f64::from(count) / total - share(drawn.remove(&a).unwrap_or(0))).abs();
        }
        (sum + share(drawn.values().sum())) / 2.0
    }

    /// The truncated parts in tenths.
    fn tenths() -> impl Iterator<Item = (f32, f32)> {
        let tenth = |t: u8| f32::from(t) / 10.0;
        (0..10).flat_map(move |a| (0..10).map(move |b| (tenth(a), tenth(b))))
    }

    /// Each of the five groups spreads over its amounts as the rules spread
    /// them, at some truncated parts of its attack.
    #[test]
    fn the_largest_groups_spread_as_the_rules_spread() {
        for (i, spread) in SPREADS.iter().enumerate() {
            let fits = tenths().any(|f| distance(i, f) <= spread.2);
            assert!(fits, "{:?}", GROUPS[i]);
        }
    }

    /// Between the second group and the third, admin4 rose from level 8 to 9
    /// and from STR 48 to 49, which adds the blade's PAStr (32.4 % and 36.9 %,
    /// `itemdata_5000.txt:68`), grown by Bicheon on 7, to its attack. Parts
    /// that fit before, so grown, fit after at level 9; at level 8, which
    /// 0x3013 still holds, none do.
    #[test]
    fn a_level_up_counts_at_once() {
        const GROWN: (f32, f32) = (0.324 * 1.07, 0.369 * 1.07);
        let before = tenths().filter(|&f| distance(1, f) <= SPREADS[1].2);
        let mut after = before.map(|(a, b)| (a + GROWN.0, b + GROWN.1));
        let fits = after.any(|f| f.0 < 1.0 && f.1 < 1.0 && distance(2, f) <= SPREADS[2].2);
        assert!(fits);
    }

    /// admin6 and admin4 landed 3956 and 2825 hits with a blade of CHR 1, 40
    /// and 29 of them critical (`admin6/0x3013.log:15`, `admin4/0x3013.log:8`
    /// and the 0xB070 after each); the counter gives that or one less, whatever
    /// the draws. Bare hands give none.
    #[test]
    fn one_hit_in_a_hundred_over_chr_is_critical() {
        for seed in 0..10 {
            let mut rng = Rng::with_seed(seed);
            for (n, seen) in [(3956, 40), (2825, 29)] {
                let mut v = 1;
                let count = (0..n).filter(|_| comes_up(&mut v, 1, &mut rng)).count();
                assert!((seen - 1..=seen).contains(&count), "{seed}: {count} of {n}");
            }
            let mut v = 0;
            assert!(!(0..1000).any(|_| comes_up(&mut v, 0, &mut rng)));
        }
    }

    /// A skill's adds ('att', third and fourth) join the attack, and the
    /// skill's own masteries grow the sum: SMASH adds 15 to 18 and grows by
    /// Bicheon (257), its 'MAAT' mastery (skilldata_5000.txt:3), here on 7,
    /// for bare hands at STR 20.
    #[test]
    fn a_skill_adds_to_the_attack_its_mastery_grows() {
        let c = Character {
            id: 0,
            name: String::new(),
            ref_id: 1907,
            scale: 0x22,
            level: 10,
            max_level: 10,
            exp: 0,
            skill_exp: 0,
            gold: 0,
            skill_points: 0,
            strength: 20,
            intellect: 20,
            stat_points: 0,
            hp: 100,
            mp: 100,
            inventory_size: 45,
            masteries: vec![(257, 7)],
            skills: Vec::new(),
            position: Position {
                region: 25000,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                heading: 0,
            },
            return_point: 0,
            returned_from: None,
            died_at: None,
            equipment: Vec::new(),
            avatar: Vec::new(),
            bag: Vec::new(),
        };
        let refdata = RefData::default();
        let attack = |skill: &AttackSkill| hitter(&c, skill, &refdata).attack;
        let plain = attack(&AttackSkill::default());
        let adds = AttackSkill {
            adds: (15.0, 18.0),
            ..AttackSkill::default()
        };
        assert_eq!(attack(&adds), (plain.0 + 15.0, plain.1 + 18.0));
        let smash = AttackSkill {
            masteries: Some((257, 0)),
            ..adds
        };
        let by_7 = |a: f32| (f64::from(a) * 1.07) as f32;
        assert_eq!(attack(&smash), (by_7(plain.0 + 15.0), by_7(plain.1 + 18.0)));
    }
}
