//! What adds to a character's values besides its level, stats, masteries and
//! items: the buffs that run on it.
//!
//! Idea: none of it is kept at the character. Whoever gives such additions says
//! what they are now ([`Registrar::boosts`]), and whoever reckons with a value
//! passes its base through [`Boosts::on`], so nothing has to be taken back when
//! a buff ends. One table ([`KEYS`]) tells which parameter of a skill boosts
//! which value.
//!
//! [`Registrar::boosts`]: crate::registrar::Registrar::boosts

use std::iter::Sum;

use sro_textdata::skilldata::SkillDataRow;

/// A value that can be boosted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    PhyAttack,
    MagAttack,
    PhyDefense,
    MagDefense,
    Hit,
    Parry,
    /// How far the weapon reaches, for an attack whose own row does not say.
    Reach,
    /// The percent the damage of a hit grows by.
    PhyDamage,
    MagDamage,
    /// The percent of the hits that are blocked.
    PhyBlock,
    MagBlock,
    /// Walking and running.
    Speed,
}

const VALUES: usize = Value::Speed as usize + 1;

/// What is added to each [`Value`], and to each hit.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Boosts {
    fixed: [f32; VALUES],
    percent: [f32; VALUES],
    /// The imbue that runs: one at most, since all of them hold one place.
    pub imbue: Option<Imbue>,
}

/// The attack an imbue adds to the hits of its caster (`'att'`): its share in
/// percent and what it adds to the least and the most magical attack. The states
/// its hits may bring stand in the row of its `skill`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Imbue {
    pub skill: u32,
    pub percent: u16,
    pub adds: (f32, f32),
}

enum Kind {
    Fixed,
    Percent,
}

/// The parameters that boost a value: the key, which of its arguments, and what
/// that adds to [F OpenVSRO, e404152d5]. `'br'` is not among them, since its
/// first argument tells which values its second one boosts ([`Boosts::of`]).
const KEYS: [(&str, usize, Value, Kind); 13] = [
    ("apau", 0, Value::PhyAttack, Kind::Fixed),
    ("apau", 1, Value::MagAttack, Kind::Fixed),
    ("defp", 0, Value::PhyDefense, Kind::Fixed),
    ("defp", 1, Value::MagDefense, Kind::Fixed),
    ("dru", 0, Value::PhyDamage, Kind::Fixed),
    ("dru", 1, Value::MagDamage, Kind::Fixed),
    ("er", 0, Value::Parry, Kind::Fixed),
    ("er", 1, Value::Parry, Kind::Percent),
    ("hr", 0, Value::Hit, Kind::Fixed),
    ("hr", 1, Value::Hit, Kind::Percent),
    ("hst2", 0, Value::Speed, Kind::Percent),
    ("hste", 0, Value::Speed, Kind::Percent),
    ("ru", 0, Value::Reach, Kind::Fixed),
];

/// The bits of `'br'`'s first argument. Two more, 1 for near and 2 for far
/// attacks, are both set in all 36 rows of the user's skilldata that a buff
/// can come from.
const BLOCKS: [(i64, Value); 2] = [(4, Value::PhyBlock), (8, Value::MagBlock)];

impl Boosts {
    /// What the parameters of the skill `row` add.
    pub fn of(row: &SkillDataRow) -> Boosts {
        let arg = |key, at| row.param_arg(key, at).unwrap_or(0);
        let mut boosts = Boosts::default();
        for (key, at, value, kind) in KEYS {
            let added = match kind {
                Kind::Fixed => &mut boosts.fixed,
                Kind::Percent => &mut boosts.percent,
            };
            added[value as usize] += arg(key, at) as f32;
        }
        for (bit, value) in BLOCKS {
            if arg("br", 0) & bit != 0 {
                boosts.fixed[value as usize] += arg("br", 1) as f32;
            }
        }
        let percent = row.attack_percent().filter(|_| row.activity() == 1);
        boosts.imbue = percent.map(|percent| Imbue {
            skill: row.id(),
            percent: u16::try_from(percent).unwrap_or(0),
            adds: (arg("att", 2) as f32, arg("att", 3) as f32),
        });
        boosts
    }

    /// Whether [`Boosts::of`] reads the parameter `key`.
    pub fn reads(key: &str) -> bool {
        key == "br" || KEYS.iter().any(|(read, ..)| *read == key)
    }

    /// `base` with what is added to `value`: first what is fixed, and then the
    /// percents, added up, of all of that. Reckoned in double and rounded once
    /// [F OpenVSRO, e404152d5].
    pub fn on(&self, value: Value, base: f32) -> f32 {
        let fixed = f64::from(base) + f64::from(self.fixed[value as usize]);
        let percent = f64::from(self.percent[value as usize]) + 100.0;
        (percent * fixed / 100.0) as f32
    }

    /// Whether anything is added to a value; an imbue adds to none.
    pub fn changes_any(&self) -> bool {
        self.fixed.iter().chain(&self.percent).any(|n| *n != 0.0)
    }

    /// Whether anything is added to `value`.
    pub fn changes(&self, value: Value) -> bool {
        self.fixed[value as usize] != 0.0 || self.percent[value as usize] != 0.0
    }
}

impl Sum for Boosts {
    fn sum<I: Iterator<Item = Boosts>>(all: I) -> Boosts {
        all.fold(Boosts::default(), |mut sum, boosts| {
            for at in 0..VALUES {
                sum.fixed[at] += boosts.fixed[at];
                sum.percent[at] += boosts.percent[at];
            }
            sum.imbue = sum.imbue.or(boosts.imbue);
            sum
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sro_textdata::skilldata::SkillData;

    /// What a skill row with these parameters, from its column 69 on, adds.
    fn boosts(params: &[&str]) -> Boosts {
        let mut row = vec!["0"; 119];
        (row[0], row[1]) = ("1", "1");
        row[69..69 + params.len()].copy_from_slice(params);
        let data = SkillData::parse_shard(&row.join("\t")).unwrap();
        Boosts::of(&data.0[&1])
    }

    /// `'hr' 10 20` adds 10 to the hit rate and 20 % of that sum, and two such
    /// add up: 100 is 132, not 130, and 168 with both.
    #[test]
    fn what_is_fixed_comes_before_the_percents() {
        let one = boosts(&["26738", "10", "20"]);
        assert_eq!(one.on(Value::Hit, 100.0), 132.0);
        let both: Boosts = [one, one].into_iter().sum();
        assert_eq!(both.on(Value::Hit, 100.0), 168.0);
        assert_eq!(both.on(Value::Parry, 100.0), 100.0);
        assert!(one.changes(Value::Hit) && !one.changes(Value::Parry));
    }

    /// The block of `'br' 7` is for physical hits, that of 11 for magical ones
    /// and that of 15 for both.
    #[test]
    fn a_block_is_for_the_hits_its_mask_names() {
        let blocks = |mask| {
            let boosts = boosts(&["25202", mask, "10"]);
            [Value::PhyBlock, Value::MagBlock].map(|block| boosts.on(block, 0.0))
        };
        assert_eq!(blocks("7"), [10.0, 0.0]);
        assert_eq!(blocks("11"), [0.0, 10.0]);
        assert_eq!(blocks("15"), [10.0, 10.0]);
    }
}
