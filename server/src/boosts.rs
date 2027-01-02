//! What adds to a character's values besides its level, stats, masteries and what its
//! items have of their kind: the buffs that run on it and the blue values of its items.
//!
//! Idea: whoever gives such additions says what they are now ([`Registrar::boosts`]), and
//! whoever reckons with a value passes its base through [`Boosts::on`], so nothing has to
//! be taken back when a buff ends or an item is taken off. What follows from the character
//! alone ([`Registrar::lasting_boosts`]) is counted again only after that changed. One table ([`KEYS`]) tells which parameter of a
//! skill boosts which value, and one ([`BLUE`]) which blue value. A third ([`RESISTS`])
//! tells which blue value is against which state.
//!
//! [`Registrar::boosts`]: crate::registrar::Registrar::boosts
//! [`Registrar::lasting_boosts`]: crate::registrar::Registrar::lasting_boosts

use std::iter::Sum;

use packets::agent::ingame::Ailment;
use sro_textdata::magicoption::MagicOptionRow;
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
    /// How far all reaches that it attacks with or casts on another.
    Range,
    /// The percent the damage of a hit grows by.
    PhyDamage,
    MagDamage,
    /// The percent of the hits that are blocked.
    PhyBlock,
    MagBlock,
    /// The percent of its physical hits that are critical.
    Critical,
    /// How many percent it ignores of its target's chance to block, and of the chance
    /// of its attacker to hit it critically.
    IgnoreBlock,
    IgnoreCritical,
    /// STR and INT, with all that comes of them.
    Strength,
    Intellect,
    /// The most HP and MP the character can have.
    MaxHp,
    MaxMp,
    /// How much of these it regains by itself.
    HpRegen,
    MpRegen,
    /// What it gets of the HP and MP that anything gives it.
    HpRegained,
    MpRegained,
    /// The percent by which the HP and MP grow that its heals give, but for what they
    /// have of its weapon.
    HealHp,
    HealMp,
    /// How many percent less MP its skills cost.
    MpSaved,
    /// By how much the chance of an elixir is better, in a hundred.
    Luck,
    /// The percent of its hits on what is no character that its defense does nothing against.
    Pierce,
    /// The gold of a monster that falls for it.
    Gold,
    /// How many percent of the usual chance its kills have to give points for a berserk, 0
    /// where nothing says so.
    Berserk,
    /// By how much the damage of its hits grows in a berserk, twice at first.
    BerserkDamage,
    /// The EXP and the SP-EXP that a kill gives it, the percents of which add up.
    Exp,
    SkillExp,
    /// The share of its damage that each hit of the character and each hit on it has,
    /// which counts last.
    Dealt,
    Suffered,
    /// Walking and running.
    Speed,
}

const VALUES: usize = Value::Speed as usize + 1;

/// What is added to each [`Value`], and to each hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Boosts {
    fixed: [f32; VALUES],
    percent: [f32; VALUES],
    /// The percent of each value, with all that is added to it, that is lost.
    lost: [f32; VALUES],
    /// The percent that a physical and a magical hit on the character loses of
    /// its damage.
    spared: [f32; 2],
    /// Which monsters pass the character by ([`Boosts::unseen_by`]): the bits of their
    /// kinds, and the highest level of them (`'pola'`).
    unseen: [i64; 2],
    /// What keeps each [`Ailment`] off the character.
    resists: [Resistance; Ailment::ALL.len()],
    /// The percent of each hit on the character that costs it MP instead (`'dgmp'`).
    pub by_mp: u32,
    /// The imbue that runs: one at most, since all of them hold one place.
    pub imbue: Option<Imbue>,
    /// By a passive skill and by a buff ([`Boosts::returns`]).
    returns: [Option<Returns>; 2],
}

/// By hand: an array of more than 32 values has no default of its own.
impl Default for Boosts {
    fn default() -> Boosts {
        Boosts {
            fixed: [0.0; VALUES],
            percent: [0.0; VALUES],
            lost: [0.0; VALUES],
            spared: [0.0; 2],
            unseen: [0; 2],
            resists: [Resistance::default(); Ailment::ALL.len()],
            by_mp: 0,
            imbue: None,
            returns: [None; 2],
        }
    }
}

/// What keeps a state off a character.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Resistance {
    /// The percent that it loses of its strength, or of its chance if it has a level.
    percent: u32,
    /// How much of its strength it loses after that (`'reat'`).
    strength: u32,
    /// Up to which level a state loses so many percent of its chance before that
    /// (`'real'`).
    chance: (u32, u32),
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

#[derive(Clone, Copy)]
enum Kind {
    Fixed,
    Percent,
    /// So many percent less, added up with the percents.
    Less,
    /// So many percent of the value are lost, with all that is added to it.
    Lost,
}

/// The parameters that boost a value: the key, which of its arguments, and what
/// that adds to [F OpenVSRO, e404152d5]. `'br'` and `'odar'` are not among them,
/// since their first argument tells which hits their second one is for
/// ([`Boosts::of`]).
const KEYS: [(&str, usize, Value, Kind); 36] = [
    ("apau", 0, Value::PhyAttack, Kind::Fixed),
    ("apau", 1, Value::MagAttack, Kind::Fixed),
    ("dcmp", 0, Value::MpSaved, Kind::Fixed),
    ("dcri", 0, Value::IgnoreCritical, Kind::Fixed),
    ("defp", 0, Value::PhyDefense, Kind::Fixed),
    ("defp", 1, Value::MagDefense, Kind::Fixed),
    ("defr", 0, Value::PhyDefense, Kind::Percent),
    ("defr", 1, Value::MagDefense, Kind::Percent),
    ("dru", 0, Value::PhyDamage, Kind::Fixed),
    ("dru", 1, Value::MagDamage, Kind::Fixed),
    ("er", 0, Value::Parry, Kind::Fixed),
    ("er", 1, Value::Parry, Kind::Percent),
    ("gdr", 0, Value::Gold, Kind::Percent),
    ("hide", 2, Value::Speed, Kind::Lost),
    ("hpi", 0, Value::MaxHp, Kind::Fixed),
    ("hpi", 1, Value::MaxHp, Kind::Percent),
    ("hr", 0, Value::Hit, Kind::Fixed),
    ("hr", 1, Value::Hit, Kind::Percent),
    ("hst2", 0, Value::Speed, Kind::Percent),
    ("hst3", 0, Value::Speed, Kind::Percent),
    ("hste", 0, Value::Speed, Kind::Percent),
    ("hwir", 0, Value::Berserk, Kind::Fixed),
    ("inti", 0, Value::Intellect, Kind::Fixed),
    ("irgc", 0, Value::HpRegen, Kind::Percent),
    ("irgc", 1, Value::MpRegen, Kind::Percent),
    ("mpi", 0, Value::MaxMp, Kind::Fixed),
    ("mpi", 1, Value::MaxMp, Kind::Percent),
    ("msid", 0, Value::Pierce, Kind::Fixed),
    ("pmdg", 1, Value::Dealt, Kind::Lost),
    ("pmdp", 1, Value::PhyDefense, Kind::Less),
    ("pmdp", 2, Value::MagDefense, Kind::Less),
    ("pmhp", 2, Value::MaxHp, Kind::Less),
    ("rhru", 0, Value::HealHp, Kind::Fixed),
    ("rhru", 1, Value::HealMp, Kind::Fixed),
    ("ru", 0, Value::Reach, Kind::Fixed),
    ("stri", 0, Value::Strength, Kind::Fixed),
];

/// The parameters that take from a value of a foe, by a fixed amount [F OpenVSRO,
/// e404152d5].
const LESS: [(&str, Value); 2] = [("terd", Value::Parry), ("thrd", Value::Hit)];

/// The blue values of worn items that boost a value, by the tags of their rows, and how
/// [F OpenVSRO, e404152d5]. STR, INT, HP and MP were captured so [V capture, peer vSRO].
/// Those that only a costume or a devil's spirit has come last.
const BLUE: [(&str, Value, Kind); 27] = [
    ("bri", Value::PhyBlock, Kind::Fixed),
    ("bri", Value::MagBlock, Kind::Fixed),
    ("cri", Value::Critical, Kind::Fixed),
    ("evbl", Value::IgnoreBlock, Kind::Fixed),
    ("evcr", Value::IgnoreCritical, Kind::Fixed),
    ("hp", Value::MaxHp, Kind::Fixed),
    ("hpmp", Value::HpRegen, Kind::Percent),
    ("hpmp", Value::MpRegen, Kind::Percent),
    ("int", Value::Intellect, Kind::Fixed),
    ("mp", Value::MaxMp, Kind::Fixed),
    ("str", Value::Strength, Kind::Fixed),
    ("brna", Value::PhyBlock, Kind::Fixed),
    ("brna", Value::MagBlock, Kind::Fixed),
    ("drua", Value::PhyDamage, Kind::Fixed),
    ("drua", Value::MagDamage, Kind::Fixed),
    ("era", Value::Parry, Kind::Percent),
    ("hpa", Value::MaxHp, Kind::Fixed),
    ("hpna", Value::MaxHp, Kind::Percent),
    ("hprg", Value::HpRegen, Kind::Percent),
    ("hra", Value::Hit, Kind::Percent),
    ("inta", Value::Intellect, Kind::Fixed),
    ("luca", Value::Luck, Kind::Fixed),
    ("mdia", Value::Pierce, Kind::Fixed),
    ("mpa", Value::MaxMp, Kind::Fixed),
    ("mpna", Value::MaxMp, Kind::Percent),
    ("mprg", Value::MpRegen, Kind::Percent),
    ("stra", Value::Strength, Kind::Fixed),
];

/// The blue value of a costume by which each hit on its wearer loses so many percent of its
/// damage [F OpenVSRO, e404152d5].
const ABSORBS: &str = "dara";

/// The states that a blue value of a worn item is against, by the tag of its row
/// [F OpenVSRO, e404152d5]. Those of states that nothing brings here are not among them.
const RESISTS: [(&str, Ailment); 11] = [
    ("bu", Ailment::Burn),
    ("es", Ailment::ElectricShock),
    ("fz", Ailment::Freezing),
    ("fz", Ailment::Frostbite),
    ("ps", Ailment::Poison),
    ("rcsi", Ailment::Combustion),
    ("rdii", Ailment::Disease),
    ("rfei", Ailment::Fear),
    ("rsli", Ailment::Sleep),
    ("rsti", Ailment::Stun),
    ("zb", Ailment::Zombie),
];

/// The blue value of a set that is against so many states at once [F OpenVSRO, e404152d5].
const RESISTS_ALL: (&str, [Ailment; 10]) = (
    "rals",
    [
        Ailment::Freezing,
        Ailment::Frostbite,
        Ailment::ElectricShock,
        Ailment::Burn,
        Ailment::Poison,
        Ailment::Zombie,
        Ailment::Sleep,
        Ailment::Fear,
        Ailment::Disease,
        Ailment::Combustion,
    ],
);

/// What a hit on the character may give back to who struck it (`'dmgr'`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Returns {
    /// How many percent of the hits do.
    pub chance: i32,
    /// The percents of what is physical and of what is magical in the hit.
    pub percents: [u32; 2],
    /// How near who struck it has to be.
    pub range: f32,
}

/// Physical and magical hits: their bit in the first argument of `'br'` and
/// `'odar'`, and the block that `'br'` boosts. Two more bits, 1 for near and 2 for
/// far attacks, are both set in all rows of the user's skilldata that a buff can
/// come from, or neither is, which is the same [F OpenVSRO, e404152d5].
const HITS: [(i64, Value); 2] = [(4, Value::PhyBlock), (8, Value::MagBlock)];

impl Boosts {
    /// What the parameters of the skill `row` add.
    pub fn of(row: &SkillDataRow) -> Boosts {
        let arg = |key, at| row.param_arg(key, at).unwrap_or(0);
        let mut boosts = Boosts::default();
        for (key, at, value, kind) in KEYS {
            boosts.add(value, kind, arg(key, at) as f32);
        }
        for (key, value) in LESS {
            boosts.add(value, Kind::Fixed, -arg(key, 0) as f32);
        }
        // An attack's own 'cr' is for its hits alone.
        if row.param("att").is_none() {
            boosts.add(Value::Critical, Kind::Fixed, arg("cr", 0) as f32);
            boosts.add(Value::Critical, Kind::Percent, arg("cr", 1) as f32);
        }
        for (at, (bit, block)) in HITS.into_iter().enumerate() {
            if arg("br", 0) & bit != 0 {
                boosts.fixed[block as usize] += arg("br", 1) as f32;
            }
            if arg("odar", 0) & bit != 0 {
                boosts.spared[at] = arg("odar", 1) as f32;
            }
        }
        boosts.unseen = [arg("pola", 0), arg("pola", 1)];
        let whole = |key, at| u32::try_from(arg(key, at)).unwrap_or(0);
        for (n, resists) in boosts.resists.iter_mut().enumerate() {
            let names = |key| (arg(key, 0) >> n) & 1 != 0;
            if names("bgra") {
                resists.percent = whole("bgra", 1);
            }
            if names("reat") {
                resists.strength = whole("reat", 1);
            }
            if names("real") {
                resists.chance = (whole("real", 2), whole("real", 1));
            }
        }
        boosts.by_mp = whole("dgmp", 0).min(100);
        let percent = row.attack_percent().filter(|_| row.activity() == 1);
        boosts.imbue = percent.map(|percent| Imbue {
            skill: row.id(),
            percent: u16::try_from(percent).unwrap_or(0),
            adds: (arg("att", 2) as f32, arg("att", 3) as f32),
        });
        let returns = row.param("dmgr").map(|_| Returns {
            chance: arg("dmgr", 0) as i32,
            percents: [whole("dmgr", 1), whole("dmgr", 2)],
            range: arg("dmgr", 3) as f32,
        });
        boosts.returns[usize::from(row.activity() != 0)] = returns;
        boosts
    }

    /// What `amount` of the blue value `row` adds to who wears an item with it.
    pub fn of_blue(row: &MagicOptionRow, amount: u16) -> Boosts {
        let mut boosts = Boosts::default();
        for (_, value, kind) in BLUE.into_iter().filter(|(tag, ..)| row.is(tag)) {
            boosts.add(value, kind, f32::from(amount));
        }
        for (_, state) in RESISTS.into_iter().filter(|(tag, _)| row.is(tag)) {
            boosts.resists[state as usize].percent = u32::from(amount);
        }
        let (tag, states) = RESISTS_ALL;
        if row.is(tag) {
            for state in states {
                boosts.resists[state as usize].percent = u32::from(amount);
            }
        }
        if row.is(ABSORBS) {
            boosts.spared = [f32::from(amount); 2];
        }
        boosts
    }

    fn add(&mut self, value: Value, kind: Kind, amount: f32) {
        let at = value as usize;
        match kind {
            Kind::Fixed => self.fixed[at] += amount,
            Kind::Percent => self.percent[at] += amount,
            Kind::Less => self.percent[at] -= amount,
            Kind::Lost => self.lost[at] = amount,
        }
    }

    /// `percent` of `value` is lost, of all that is added to it too
    /// [F OpenVSRO, e404152d5].
    pub fn losing(value: Value, percent: u32) -> Boosts {
        let mut boosts = Boosts::default();
        boosts.lost[value as usize] = percent.min(100) as f32;
        boosts
    }

    /// The percent of `value` that is lost.
    pub fn lost(&self, value: Value) -> u32 {
        self.lost[value as usize] as u32
    }

    /// Whom they slow down is faster by `percent` of what that leaves them.
    pub fn speed_up(&mut self, percent: f32) {
        let lost = &mut self.lost[Value::Speed as usize];
        *lost = 100.0 - (100.0 - *lost) * (100.0 + percent) / 100.0;
    }

    /// `percent` is added to `value`, along with all others that are.
    pub fn percent(value: Value, percent: f32) -> Boosts {
        let mut boosts = Boosts::default();
        boosts.add(value, Kind::Percent, percent);
        boosts
    }

    /// Each hit loses `percent` of its damage.
    pub fn sparing(percent: f32) -> Boosts {
        Boosts {
            spared: [percent; 2],
            ..Boosts::default()
        }
    }

    /// Whether [`Boosts::of`] reads the parameter `key`.
    pub fn reads(key: &str) -> bool {
        let states = matches!(key, "bgra" | "reat" | "real");
        let read = matches!(key, "br" | "cr" | "odar" | "pola" | "dgmp" | "dmgr");
        states || read || KEYS.iter().any(|(read, ..)| *read == key)
    }

    /// It adds to each of `values` at most `percent` of what the character `has` of it, in
    /// whole points.
    pub fn limit(&mut self, values: [Value; 2], percent: u32, has: [f32; 2]) {
        for (value, has) in values.into_iter().zip(has) {
            let fixed = &mut self.fixed[value as usize];
            *fixed = fixed.min((has * percent as f32 / 100.0).trunc());
        }
    }

    /// `amount` more is added to `value`.
    pub fn more(&mut self, value: Value, amount: f32) {
        self.add(value, Kind::Fixed, amount);
    }

    /// `defense` is taken from the physical defense, and `attack` added to the physical
    /// attack.
    pub fn trade(&mut self, [defense, attack]: [f32; 2]) {
        self.add(Value::PhyDefense, Kind::Fixed, -defense);
        self.add(Value::PhyAttack, Kind::Fixed, attack);
    }

    /// `base` with what is added to `value`: first what is fixed, and then the
    /// percents, added up, of all of that. Reckoned in double and rounded once
    /// [F OpenVSRO, e404152d5].
    pub fn on(&self, value: Value, base: f32) -> f32 {
        let fixed = f64::from(base) + f64::from(self.fixed[value as usize]);
        let percent = f64::from(self.percent[value as usize]) + 100.0;
        let left = 1.0 - f64::from(self.lost[value as usize]) / 100.0;
        (percent * fixed / 100.0 * left) as f32
    }

    /// The share of its damage that a hit on the character keeps.
    pub fn taken(&self, magical: bool) -> f32 {
        1.0 - self.spared[usize::from(magical)] / 100.0
    }

    /// What hits on the character give back: what a passive skill says, or else the buff that
    /// came last [F OpenVSRO, e404152d5].
    pub fn returns(&self) -> Option<Returns> {
        let [passive, buff] = self.returns;
        passive.or(buff)
    }

    /// What is left for the character of the `strength` of `state` [F OpenVSRO, e404152d5].
    pub fn weakened(&self, strength: u32, state: Ailment) -> u32 {
        let resists = self.resists[state as usize];
        resists.leaves(strength).saturating_sub(resists.strength)
    }

    /// What is left of the `chance` that `state`, one of this `level`, comes onto the
    /// character. What takes from it up to a level takes half as much with each level above
    /// that [F OpenVSRO, e404152d5].
    pub fn rarer(&self, chance: u32, state: Ailment, level: u32) -> u32 {
        let resists = self.resists[state as usize];
        let (highest, percent) = resists.chance;
        let above = level.saturating_sub(highest);
        let taken = percent.checked_shr(above).unwrap_or(0);
        resists.leaves(chance.saturating_sub(taken))
    }

    /// Whether anything is added to a value or taken from it; an imbue adds to none.
    pub fn changes_any(&self) -> bool {
        let values = self.fixed.iter().chain(&self.percent).chain(&self.lost);
        values.chain(&self.spared).any(|n| *n != 0.0)
    }

    /// Whether anything is added to `value` or taken from it.
    pub fn changes(&self, value: Value) -> bool {
        let all = [&self.fixed, &self.percent, &self.lost];
        all.iter().any(|of| of[value as usize] != 0.0)
    }

    /// Whether a monster of this `rarity` and `level` passes the character by while it looks
    /// for whom to attack: a common one by the first bit, then a champion, a unique one and
    /// one of rarity 6 [F OpenVSRO, e404152d5].
    pub fn unseen_by(&self, rarity: u8, level: u8) -> bool {
        let [kinds, most] = self.unseen;
        let kind = match rarity & 0xf {
            0 => 1,
            1 => 2,
            3 => 4,
            6 => 8,
            _ => 0,
        };
        kinds & kind != 0 && i64::from(level) <= most
    }
}

impl Resistance {
    /// What its percent leaves of `amount`.
    fn leaves(self, amount: u32) -> u32 {
        amount * 100u32.saturating_sub(self.percent) / 100
    }
}

impl Sum for Boosts {
    fn sum<I: Iterator<Item = Boosts>>(all: I) -> Boosts {
        all.fold(Boosts::default(), |mut sum, boosts| {
            for at in 0..VALUES {
                sum.fixed[at] += boosts.fixed[at];
                sum.percent[at] += boosts.percent[at];
            }
            // Each takes its percent of what the others leave.
            let lost = sum.lost.iter_mut().zip(boosts.lost);
            for (sum, taken) in lost.chain(sum.spared.iter_mut().zip(boosts.spared)) {
                *sum += taken - *sum * taken / 100.0;
            }
            let ([kinds, most], [others, higher]) = (sum.unseen, boosts.unseen);
            sum.unseen = [kinds | others, most.max(higher)];
            for (sum, resists) in sum.resists.iter_mut().zip(boosts.resists) {
                sum.percent += resists.percent;
                sum.strength += resists.strength;
                sum.chance = sum.chance.max(resists.chance);
            }
            sum.by_mp = sum.by_mp.max(boosts.by_mp);
            sum.imbue = sum.imbue.or(boosts.imbue);
            for (sum, returns) in sum.returns.iter_mut().zip(boosts.returns) {
                *sum = returns.or(*sum);
            }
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

    /// Life Control costs a wizard half its HP, Dagger Desperate a rogue most of both defenses
    /// and Vital Increase a warrior a third of what it deals.
    #[test]
    fn what_a_buff_costs_counts_with_the_percents_or_of_the_whole() {
        let grown = boosts(&["6844521", "100", "20"]);
        let weak = boosts(&["1886218352", "900000", "0", "50", "2"]);
        let both: Boosts = [grown, weak].into_iter().sum();
        assert_eq!(both.on(Value::MaxHp, 900.0), 700.0);
        let bare = boosts(&["1886217328", "900000", "75", "40", "2"]);
        assert_eq!(bare.on(Value::PhyDefense, 100.0), 25.0);
        assert_eq!(bare.on(Value::MagDefense, 100.0), 60.0);
        let mild = boosts(&["1886217319", "900000", "35", "35", "2"]);
        let twice: Boosts = [mild, mild].into_iter().sum();
        assert_eq!(
            [mild, twice].map(|b| b.on(Value::Dealt, 100.0)),
            [65.0, 42.25]
        );
    }

    #[test]
    fn a_passive_skill_gives_hits_back_before_a_buff() {
        let passive = boosts(&["1684891506", "20", "130", "0", "100"]);
        let of = |chance| Returns {
            chance,
            percents: [30; 2],
            range: 150.0,
        };
        let buff = |chance| Boosts {
            returns: [None, Some(of(chance))],
            ..Boosts::default()
        };
        let sum = |all: &[Boosts]| all.iter().copied().sum::<Boosts>().returns();
        assert_eq!(sum(&[buff(35), buff(40)]), Some(of(40)));
        let own = Returns {
            chance: 20,
            percents: [130, 0],
            range: 100.0,
        };
        assert_eq!(sum(&[passive, buff(35)]), Some(own));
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

    /// `'bgra' 9 18` takes 18 % off the strength of the states 0 and 3, and two such 36 %.
    #[test]
    fn a_resistance_is_for_the_states_its_mask_names() {
        let one = boosts(&["1650946657", "9", "18"]);
        let both: Boosts = [one, one].into_iter().sum();
        let left = |boosts: Boosts| Ailment::ALL.map(|state| boosts.weakened(100, state));
        assert_eq!(left(one)[..6], [82, 100, 100, 82, 100, 100]);
        assert_eq!(left(both)[..6], [64, 100, 100, 64, 100, 100]);
    }

    /// `'bgra' 8 50` and `'reat' 8 40` leave 10 of a strength of 100 to state 3, and nothing
    /// of one of 80.
    #[test]
    fn a_state_loses_a_share_of_its_strength_and_then_a_fixed_part() {
        let boosts = boosts(&["1650946657", "8", "50", "1919246708", "8", "40"]);
        let left = |strength| boosts.weakened(strength, Ailment::Burn);
        assert_eq!([100, 80, 20].map(left), [10, 0, 0]);
        assert_eq!(boosts.weakened(100, Ailment::Poison), 100);
    }

    /// `'real' 2048 50 2` takes 50 off the chance of state 11 up to the second level, 25 off
    /// that of the third and 12 off that of the fourth. Of two only the one for the higher
    /// level counts.
    #[test]
    fn a_resistance_is_for_the_states_up_to_a_level() {
        let one = boosts(&["1919246700", "2048", "50", "2"]);
        let chances =
            |boosts: Boosts| [1, 2, 3, 4, 40].map(|level| boosts.rarer(60, Ailment::Bleed, level));
        assert_eq!(chances(one), [10, 10, 35, 48, 60]);
        assert_eq!(one.rarer(60, Ailment::Stun, 1), 60);
        let higher = boosts(&["1919246700", "2048", "20", "3"]);
        let both = [one, higher].into_iter().sum();
        assert_eq!(chances(both), [40, 40, 40, 50, 60]);
    }

    /// `'cr' 25` of an attack is for its own hits, and that of any other skill for all.
    #[test]
    fn the_critical_of_an_attack_is_its_own() {
        let critical = |params: &[&str]| boosts(params).on(Value::Critical, 0.0);
        assert_eq!(critical(&["25458", "25"]), 25.0);
        let attack = ["6386804", "6", "250", "317", "429", "250", "25458", "25"];
        assert_eq!(critical(&attack), 0.0);
    }

    /// `'odar' 7 20` takes a fifth off a physical hit and nothing off a magical
    /// one, and two such leave 64 % [F OpenVSRO, e404152d5].
    #[test]
    fn of_two_that_spare_each_takes_its_part_of_what_is_left() {
        let one = boosts(&["1868849522", "7", "20"]);
        assert_eq!([one.taken(false), one.taken(true)], [0.8, 1.0]);
        let both: Boosts = [one, one].into_iter().sum();
        assert_eq!([both.taken(false), both.taken(true)], [0.64, 1.0]);
    }
}
