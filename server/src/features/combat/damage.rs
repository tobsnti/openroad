//! What a hit deals, by the rules of the original server (re-team reading of
//! its GameServer, 2026-12-16) [V original server], which 7,304 captured hits
//! of 18 sessions on five monsters bear out [V capture, peer vSRO]. A monster
//! hits by the same rules [F OpenVSRO, e404152d5], and its 22 captured hits on
//! five characters fit them too [V capture, peer vSRO].
//!
//! A hit lands between the attacker's least and most attack, where a roll in
//! percent says. The roll centres on the hit chance, half of HR over the
//! target's parry plus the level lead, kept between 10 and 90, and strays to
//! either side by the least of three draws, so it seldom strays far. The
//! target's absorption divides that attack and its defence takes off; the
//! attack's share, the 'dru' of passive skills and buffs, a critical, the
//! berserk, the level lead and the STR balance multiply what is left. Every step
//! stays in single precision, as in the original. A magical hit goes the same
//! way with the magical attack, defence and absorption and an INT balance
//! [F OpenVSRO, e404152d5].
//!
//! A target blocks with the chance that its BR and its buffs give, drawn as a
//! critical is: after the critical, from a counter of its own. A blocked hit
//! deals nothing. A blue value of the attacker lowers that chance, and one of the
//! target the chance of a critical ([`lowered`]).
//!
//! Under an imbue each hit also deals a share of what the imbue would as an
//! attack of its own ([`imbued`]), and tells one amount for both
//! [F OpenVSRO, e404152d5].

use fastrand::Rng;
use packets::agent::ingame::{DamageValue, HitEffect, SkillPartDamage, HIT_ARM_AVOIDED};

use super::leap;
use crate::boosts::{Boosts, Imbue, Returns, Value};
use crate::refdata::{AttackSkill, Cast, MonsterRef, Passives, RefData};
use crate::store::{Character, Position};
use crate::values::{self, int_balance, str_balance};

/// The original's draws are `rand()`, 0 to 32767.
const RAND_MAX: u32 = 32767;

/// Each level above the target's adds 3 % to the hit chance and to the
/// damage, 30 % at most.
const LEAD_PER_LEVEL: f32 = 0.03;
const LEAD_MOST: f32 = 0.3;

/// The most a hit deals, what its three bytes on the wire hold.
const MOST: f32 = 16_777_215.0;

/// A hit that lands on nothing.
pub(super) const NOTHING: SkillPartDamage = SkillPartDamage {
    killing_blow: false,
    effect: HitEffect::NoPayload { arm: 8 },
};

/// What an attacker brings to a hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Hitter {
    /// The attack, least and most, not truncated.
    pub attack: (f32, f32),
    pub hit: f32,
    /// How much nearer to the most each hit is, in percent of the way.
    pub aim: f32,
    /// The level as it is now: the original counts a level-up at once, before
    /// the next 0x3013 tells it.
    pub level: u8,
    /// The STR balance ([`balance`]), for a magical hit the INT balance
    /// ([`int_balance`]).
    pub balance: f32,
    /// The attack's share, and the 'dru' of passive skills and buffs, in
    /// percent.
    pub percent: f32,
    pub bonus: f32,
    /// The chance of a critical ([`comes_up`]).
    pub critical: i32,
    /// How many percent it ignores of the chance of a block ([`lowered`]).
    pub ignore_block: f32,
    /// The chance that a hit on what is no character passes its defense ([`comes_up`]).
    pub pierces: i32,
    /// By how much its berserk makes it hit harder, if it is in one ([`Value::BerserkDamage`]).
    /// The hit is marked then [F OpenVSRO, e404152d5].
    pub berserk: Option<f32>,
    /// The share of its damage that each hit has at the end ([`Value::Dealt`]).
    pub deals: f32,
    /// What each hit deals besides ([`AttackSkill::sure`]).
    pub sure: f32,
    /// What a monster's class makes of the amount in the end ([`monster_hitter`]),
    /// 1 for a character, 0 for a part that is not dealt.
    pub class: f32,
    pub magical: bool,
}

/// What a target sets against a hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Guard {
    pub level: u8,
    pub parry: f32,
    /// In percent.
    pub absorption: f32,
    pub defense: f32,
    /// The chance of a block ([`comes_up`]).
    pub block: i32,
    /// How many percent it ignores of the chance of a critical ([`lowered`]).
    pub ignore_critical: f32,
    /// The share of its damage that the hit keeps.
    pub taken: f32,
    /// And the one it has at the end ([`Value::Suffered`]).
    pub suffers: f32,
    /// How much of its most HP each hit takes besides ([`AttackSkill::of_most_hp`]).
    pub loses: f32,
    /// How the hit may throw it ([`super::knockdown::fall`]).
    pub falls: Option<Fall>,
    /// What it may give back of the hit ([`super::target::returns`]).
    pub returns: Option<Returns>,
    /// The wall it holds takes the hit whole ([`super::wall::takes`]).
    pub walled: bool,
    /// Whether a hit may pass its defense ([`Hitter::pierces`]).
    pub pierceable: bool,
    /// Any hit takes one HP off it ([`crate::registrar::Registrar::guest`]).
    pub frail: bool,
}

impl Guard {
    /// Without its defense and what it absorbs.
    fn pierced(self) -> Guard {
        Guard {
            absorption: 0.0,
            defense: 0.0,
            ..self
        }
    }
}

/// What a hit that throws its target does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fall {
    /// Whether it knocks the target down (`HIT_ARM_DOWN`) or only pushes it back
    /// (`HIT_ARM_BACK`).
    pub arm: u8,
    /// The chance that it does ([`comes_up`]).
    pub chance: i32,
    /// Where the target slides to.
    pub to: Position,
    /// How long the target does nothing then.
    pub lasts_ms: u32,
}

/// What `monster`, or a mount, sets against a hit with `skill` ([`guard`]).
pub(crate) fn monster_guard(monster: &MonsterRef, skill: &AttackSkill) -> Guard {
    let (absorption, defense) = if skill.magical {
        (monster.mag_absorption, monster.mag_defense)
    } else {
        (monster.absorption, monster.defense)
    };
    Guard {
        level: monster.level,
        parry: monster.parry,
        absorption,
        defense,
        block: monster.block,
        ignore_critical: 0.0,
        taken: 1.0,
        suffers: 1.0,
        loses: share(monster.max_hp, skill),
        falls: None,
        returns: None,
        walled: false,
        pierceable: true,
        frail: false,
    }
}

/// What `c`, with `boosts`, brings to a hit with `skill`. The skill's adds
/// join its attack, and the skill's mastery grows both; for a basic attack,
/// which adds nothing, that is the weapon's mastery, as in 0x303D
/// [V original server]. Its chance of a critical is the CHR of its items if the
/// attack's 'att' kind has 4 (the melee and the bow basic attacks; the staff's
/// and the wand's have not), 0 otherwise.
pub(crate) fn hitter(
    c: &Character,
    boosts: &Boosts,
    berserk: bool,
    skill: &AttackSkill,
    refdata: &RefData,
) -> Hitter {
    let stats = values::stats(c, boosts);
    let v = values::of(c.level, stats, &c.masteries, &c.equipment, boosts, refdata);
    let chance = if skill.critical { v.critical } else { 0 };
    let (base, bonus, balance) = if skill.magical {
        (
            v.mag_attack,
            boosts.on(Value::MagDamage, 0.0),
            int_balance(f32::from(stats.1), c.max_level),
        )
    } else {
        (
            v.phy_base,
            boosts.on(Value::PhyDamage, 0.0),
            str_balance(f32::from(stats.0), c.max_level),
        )
    };
    let growth = skill
        .masteries
        .map_or(1.0, |pair| values::growth(&c.masteries, pair));
    let passive = |name| refdata.passive(&c.skills, name);
    let power = 1.0 + f64::from(passive(skill.cast.passives.power)) / 100.0;
    let grown = |base: f32, add: f32| {
        values::grown(values::grown(base + add, growth), power) + skill.ambush
    };
    Hitter {
        attack: (grown(base.0, skill.adds.0), grown(base.1, skill.adds.1)),
        hit: f32::from(v.hit),
        aim: passive(skill.cast.passives.aim),
        level: c.level,
        balance,
        percent: f32::from(skill.percent),
        bonus: if skill.dru { bonus } else { 0.0 },
        critical: i32::from(chance),
        ignore_block: boosts.on(Value::IgnoreBlock, 0.0),
        pierces: boosts.on(Value::Pierce, 0.0) as i32,
        berserk: berserk.then(|| boosts.on(Value::BerserkDamage, 2.0)),
        deals: boosts.on(Value::Dealt, 1.0),
        sure: skill.sure as f32 + passive(skill.cast.passives.sure),
        class: 1.0,
        magical: skill.magical,
    }
}

/// The attack an imbue adds to each hit of `skill`: a magical one that no
/// critical doubles and neither a 'dru' nor a passive skill grows, while the masteries of
/// `skill` do [F OpenVSRO, e404152d5].
pub(crate) fn imbued(skill: &AttackSkill, imbue: Imbue) -> AttackSkill {
    AttackSkill {
        cast: Cast {
            passives: Passives::default(),
            ..skill.cast
        },
        percent: imbue.percent,
        adds: imbue.adds,
        ambush: 0.0,
        critical: false,
        magical: true,
        dru: false,
        ..*skill
    }
}

/// A skill's counters for its criticals, the hits that pass a defense, its blocks and its
/// falls ([`comes_up`]), in the order in which the original draws. Each
/// starts at the chance the skill has when it first draws for it; that they
/// start anew with each session is [S].
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Dice {
    critical: Option<i32>,
    pierces: Option<i32>,
    block: Option<i32>,
    fall: Option<i32>,
}

/// The hits of `skill` by `h` against `guard`, each taken off the target's
/// `hp`, what they deal together, and what each that gives something back
/// does ([`returned`]). The hit that takes the last of it is
/// marked (0x80) and the hits after it land on nothing (arm 8) (57 of 57
/// two-hit swings that killed with the first) [V capture, peer vSRO]. A hit
/// the target blocks is arm 2 alone and takes nothing off [V original server].
/// The part of an `imbue` goes with its hit: a block stops both, and one amount
/// tells both, of which the target takes what `takes` makes of it
/// [F OpenVSRO, e404152d5]. A skill without damage always lands, and takes nothing off
/// [F OpenVSRO, e404152d5]. A hit that throws the target (arm 4 or 5) says
/// where to, and those after it land on nothing [F OpenVSRO, e404152d5]. So do all behind
/// a wall that takes them whole.
pub(crate) fn roll(
    (h, guard): &(Hitter, Guard),
    imbue: Option<&(Hitter, Guard)>,
    skill: &AttackSkill,
    mut takes: impl FnMut(u32) -> u32,
    hp: &mut u32,
    dice: &mut Dice,
    rng: &mut Rng,
) -> (Vec<SkillPartDamage>, u32, Vec<u32>) {
    if guard.walled {
        return (vec![NOTHING; usize::from(skill.hits)], 0, Vec::new());
    }
    let berserk = h.berserk.map_or(0, |_| DamageValue::BERSERK);
    if skill.harmless {
        let alone = if skill.states {
            DamageValue::STATES_ALONE
        } else {
            0
        };
        let kind = DamageValue::KIND_NORMAL | alone | berserk;
        let value = DamageValue { kind, amount: 0 };
        let hit = SkillPartDamage {
            killing_blow: false,
            effect: effect(value, guard, dice, rng),
        };
        return (vec![hit; usize::from(skill.hits)], 0, Vec::new());
    }
    let sure = if skill.by_level { 0 } else { sure(h, guard) };
    let (mut hits, mut back) = (Vec::new(), Vec::new());
    let (mut dealt, mut fell) = (0, false);
    for _ in 0..skill.hits {
        if *hp == 0 || fell {
            hits.push(NOTHING);
            continue;
        }
        let chance = lowered(h.critical, guard.ignore_critical);
        let critical = comes_up(dice.critical.get_or_insert(chance), chance, rng);
        let chance = if guard.pierceable { h.pierces } else { 0 };
        let pierces = comes_up(dice.pierces.get_or_insert(chance), chance, rng);
        let met = |guard: &Guard| if pierces { guard.pierced() } else { *guard };
        // With 'att' the original never skips the draw of a block [V original server], and
        // without it there is none [F OpenVSRO, e404152d5].
        let block = lowered(guard.block, h.ignore_block);
        let blocks = block > 0 && !skill.bare;
        if blocks && comes_up(dice.block.get_or_insert(block), block, rng) {
            hits.push(SkillPartDamage {
                effect: HitEffect::NoPayload {
                    arm: HIT_ARM_AVOIDED,
                },
                ..NOTHING
            });
            continue;
        }
        let own = match () {
            () if skill.by_level => {
                let level = u32::from(h.level);
                rng.u32(5 * level..10 * level)
            }
            () if skill.bare => 0,
            () => hit(h, &met(guard), critical, rng),
        };
        let imbued = imbue.map_or(0, |(h, guard)| hit(h, &met(guard), false, rng));
        back.extend(returned(h, guard, [own, imbued], rng));
        let amount = own + imbued * u32::from(skill.imbued) / 100 + sure;
        let amount = takes(if guard.frail { 1 } else { amount });
        *hp = hp.saturating_sub(amount);
        dealt += amount;
        let kind = berserk
            | if critical {
                DamageValue::KIND_CRITICAL
            } else {
                DamageValue::KIND_NORMAL
            };
        let value = DamageValue { kind, amount };
        let effect = effect(value, guard, dice, rng);
        fell = matches!(effect, HitEffect::Displaced { .. });
        hits.push(SkillPartDamage {
            killing_blow: *hp == 0,
            effect,
        });
    }
    (hits, dealt, back)
}

/// What a hit of this `value` does: it throws the target if that falls, and the turn for it has
/// come.
fn effect(value: DamageValue, guard: &Guard, dice: &mut Dice, rng: &mut Rng) -> HitEffect {
    let comes = |fall: &Fall| comes_up(dice.fall.get_or_insert(fall.chance), fall.chance, rng);
    match guard.falls.filter(comes) {
        Some(Fall { arm, to, .. }) => HitEffect::Displaced {
            arm,
            value,
            states: 0,
            pos: leap::told(to),
        },
        None => HitEffect::Damage { value, states: 0 },
    }
}

/// The `hits`, which brought the states of the mask `drawn` upon their target. The original
/// tells each hit what came up for it [F OpenVSRO, e404152d5]; here they draw together, and
/// all say the same.
pub(super) fn with_states(mut hits: Vec<SkillPartDamage>, drawn: u32) -> Vec<SkillPartDamage> {
    for hit in &mut hits {
        match &mut hit.effect {
            HitEffect::Damage { states, .. } | HitEffect::Displaced { states, .. } => {
                *states = drawn;
            }
            HitEffect::Walled { .. } | HitEffect::NoPayload { .. } => {}
        }
    }
    hits
}

/// What `h` gets back of its hit, if anything: a share of its `own` part, but not of what a
/// monster's class adds to that, and one of the whole part of an imbue, however little of it
/// the hit deals [F OpenVSRO, e404152d5].
fn returned(h: &Hitter, guard: &Guard, [own, imbued]: [u32; 2], rng: &mut Rng) -> Option<u32> {
    let returns = guard.returns?;
    if rng.i32(0..100) >= returns.chance {
        return None;
    }
    let mut parts = [0.0, f64::from(imbued)];
    parts[usize::from(h.magical)] += f64::from(own) / f64::from(h.class.max(1.0));
    let parts = parts.into_iter().zip(returns.percents);
    let shares = parts.map(|(part, percent)| (part * f64::from(percent) / 100.0) as u32);
    Some(shares.sum()).filter(|back| *back > 0)
}

/// How much of `most_hp` each hit of `skill` takes ([`AttackSkill::of_most_hp`]).
fn share(most_hp: u32, skill: &AttackSkill) -> f32 {
    (f64::from(most_hp) * f64::from(skill.of_most_hp) / 100.0) as f32
}

/// What each hit of `h` deals whatever `guard` has against it: each level that it is above
/// who strikes takes 2.5 % off [`Hitter::sure`], down to a tenth [F OpenVSRO, e404152d5].
fn sure(h: &Hitter, guard: &Guard) -> u32 {
    let above = f32::from(guard.level.saturating_sub(h.level));
    let fixed = h.sure * (1.0 - 0.025 * above).max(0.1);
    ((fixed.trunc() + guard.loses.trunc()) * h.class) as u32
}

/// What `monster` brings to a hit with `skill`. It has no attack of its own,
/// only the skill's, and no STR to balance. Its class multiplies what a giant
/// (4), a titan (5), an elite (6) and a strong one (7) deal in the end, and the
/// attack of an elite. A party monster has 1.2 times the attack of its class
/// and deals 1.3 times as much in the end [F OpenVSRO, e404152d5].
pub(crate) fn monster_hitter(monster: &MonsterRef, skill: &AttackSkill) -> Hitter {
    let (attack, class) = match monster.rarity & 0xf {
        4 | 5 => (1.0, 1.5),
        6 => (1.5, 1.5),
        7 => (1.0, 1.8),
        _ => (1.0, 1.0),
    };
    let (attack, class) = match monster.is_party_monster() {
        true => (1.2 * attack, 1.3 * class),
        false => (attack, class),
    };
    let (least, most) = skill.adds;
    Hitter {
        attack: (attack * least, attack * most),
        hit: monster.hit,
        aim: 0.0,
        level: monster.level,
        balance: 1.0,
        percent: f32::from(skill.percent),
        bonus: 0.0,
        critical: if skill.critical { monster.critical } else { 0 },
        ignore_block: 0.0,
        pierces: 0,
        berserk: None,
        deals: 1.0,
        sure: skill.sure as f32,
        class,
        magical: skill.magical,
    }
}

/// What `c`, with `boosts`, sets against a hit with `skill`: its magical
/// defence, absorption and block if the skill hits against those, otherwise the
/// physical ones.
pub(crate) fn guard(
    c: &Character,
    boosts: &Boosts,
    skill: &AttackSkill,
    refdata: &RefData,
) -> Guard {
    let stats = values::stats(c, boosts);
    let v = values::of(c.level, stats, &c.masteries, &c.equipment, boosts, refdata);
    let (absorption, defense, block) = if skill.magical {
        (v.mag_absorption, v.mag_defense, Value::MagBlock)
    } else {
        (v.phy_absorption, v.phy_defense, Value::PhyBlock)
    };
    Guard {
        level: c.level,
        parry: f32::from(v.parry),
        absorption,
        defense,
        block: boosts.on(block, v.block as f32) as i32,
        ignore_critical: boosts.on(Value::IgnoreCritical, 0.0),
        taken: boosts.taken(skill.magical),
        suffers: boosts.on(Value::Suffered, 1.0),
        loses: share(values::maxima(c, boosts).0, skill),
        falls: None,
        returns: None,
        walled: false,
        pierceable: false,
        frail: false,
    }
}

/// The `chance` of a critical or of a block, if the other side ignores `percent` of it:
/// that is one part in 1 plus its hundredth, in whole percents [F OpenVSRO, e404152d5].
fn lowered(chance: i32, percent: f32) -> i32 {
    (f64::from(chance) / (f64::from(percent) / 100.0 + 1.0)) as i32
}

/// Whether a chance of `chance` percent comes up for the next hit with a
/// skill: the original's draw for a critical and for a block. `counter` is
/// that skill's counter for it in this session, started at the chance: a draw
/// of 0 to 100 at or under the counter comes up. That takes 100 off the
/// counter, and every hit adds `chance`, so over any run one hit in
/// 100 / `chance` comes up, give or take one. Without a chance nothing does
/// [S]: re-team's reading leaves it open, and 31 captured hits without CHR
/// had no critical. For a chance of 100 or more the original keeps no
/// counter [V original server]; this one does, and in the user's data no BR is
/// over 40 and no buff adds more than 39.
pub(crate) fn comes_up(counter: &mut i32, chance: i32, rng: &mut Rng) -> bool {
    if chance <= 0 {
        return false;
    }
    let up = (rng.u32(..=RAND_MAX) % 101) as i32 <= *counter;
    *counter += if up { chance - 100 } else { chance };
    up
}

/// What a blow of a fixed `power` deals: neither luck nor the level of who strikes counts
/// [F OpenVSRO, e404152d5].
pub(super) fn fixed(power: f32, guard: &Guard, rng: &mut Rng) -> u32 {
    if guard.frail {
        return 1;
    }
    let hitter = Hitter {
        attack: (power, power),
        hit: 0.0,
        aim: 0.0,
        level: guard.level,
        balance: 1.0,
        percent: 100.0,
        bonus: 0.0,
        critical: 0,
        ignore_block: 0.0,
        pierces: 0,
        berserk: None,
        deals: 1.0,
        sure: 0.0,
        class: 1.0,
        magical: false,
    };
    hit(&hitter, guard, false, rng)
}

/// The amount of one hit of `h` against `guard`.
fn hit(h: &Hitter, guard: &Guard, critical: bool, rng: &mut Rng) -> u32 {
    let above = f32::from(h.level) - f32::from(guard.level);
    let lead = (above * LEAD_PER_LEVEL).clamp(0.0, LEAD_MOST);
    let centre = ((lead + h.hit / guard.parry * 0.5) * 100.0).clamp(10.0, 90.0);
    let stray = 100.0 * draw(rng).min(draw(rng)).min(draw(rng));
    let side = if rng.bool() { -1.0 } else { 1.0 };
    let roll = (centre + side * stray + h.aim).clamp(0.0, 100.0);
    let (least, most) = h.attack;
    let base = least + (most - least) * roll / 100.0;
    let mut x = (base / (guard.absorption / 100.0 + 1.0) - guard.defense).max(0.0);
    x = h.percent * x / 100.0;
    x *= 1.0 + h.bonus / 100.0;
    x *= guard.taken;
    if critical {
        x *= 2.0;
    }
    x *= h.berserk.unwrap_or(1.0);
    x *= 1.0 + lead;
    x *= h.balance;
    // At or under a twentieth of the attack rolled, the hit is a draw
    // between 1 and a tenth of that attack, a whole number for a magical one.
    if 0.05 * base >= x {
        let tenth = base * 10.0 / 100.0;
        let tenth = if h.magical { tenth.trunc() } else { tenth };
        let tenth = if tenth > 0.0 { tenth } else { 1.0 };
        x = (tenth - 1.0) * draw(rng) + 1.0;
    }
    x *= h.deals * guard.suffers;
    (f64::from(x.clamp(0.0, MOST).trunc()) * f64::from(h.class)) as u32
}

/// A draw of 0 to 1.
fn draw(rng: &mut Rng) -> f32 {
    rng.u32(..=RAND_MAX) as f32 / RAND_MAX as f32
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap};

    use super::*;
    use crate::blue::tests::with_rows;
    use crate::features::testing::{character, row};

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

    /// The level, PD, MD, PAR and ER of the five monsters in the user's data
    /// (`characterdata_5000.txt:27`, `:36`, `:37`, `:48` and `:50`).
    fn monster(id: u32) -> MonsterRef {
        let (level, defense, mag_defense, absorption, parry) = match id {
            1933 => (1, 7.0, 10.0, 1.0, 27.0),
            1942 => (10, 26.0, 35.0, 10.0, 45.0),
            1943 => (10, 22.0, 41.0, 10.0, 45.0),
            1954 => (20, 42.0, 51.0, 20.0, 65.0),
            1956 => (20, 64.0, 102.0, 20.0, 65.0),
            other => panic!("{other}"),
        };
        MonsterRef {
            level,
            defense,
            absorption,
            parry,
            mag_defense,
            // The MAR of each equals its PAR, and its HR its ER.
            mag_absorption: absorption,
            hit: parry,
            ..MonsterRef::default()
        }
    }

    /// Who hits and who is hit in group `g`, `fraction` the parts of its attack
    /// that 0x303D truncated.
    fn sides(g: &Group, fraction: (f32, f32)) -> (Hitter, Guard) {
        let ((least, most), hit, strength, levels, id, percent, critical, bonus, _) = *g;
        let h = Hitter {
            attack: (f32::from(least) + fraction.0, f32::from(most) + fraction.1),
            hit: f32::from(hit),
            aim: 0.0,
            level: levels.0,
            balance: str_balance(f32::from(strength), levels.1),
            percent: f32::from(percent),
            bonus: f32::from(bonus),
            critical: if critical { 100 } else { 0 },
            ignore_block: 0.0,
            pierces: 0,
            berserk: None,
            deals: 1.0,
            sure: 0.0,
            class: 1.0,
            magical: false,
        };
        (h, monster_guard(&monster(id), &AttackSkill::default()))
    }

    /// `n` hits of group `g`.
    fn hits(g: &Group, fraction: (f32, f32), n: usize) -> impl Iterator<Item = u32> {
        let ((h, guard), critical) = (sides(g, fraction), g.6);
        let mut rng = Rng::with_seed(7);
        (0..n).map(move |_| super::hit(&h, &guard, critical, &mut rng))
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

    /// The hits of a spear's basic attack under SKILL_CH_FIRE_GIGONGTA_A_07
    /// (`skilldata_5000.txt:1375`, `'att' 8 100 40 66`), by a character that
    /// 0x303D told a magical attack of 139 to 163 and an INT of 84. Three more of
    /// one session, 275 twice from 1943 and 383 from 1933, are 2 above the most
    /// the rules give [U].
    const IMBUED: [Group; 4] = [
        ((89, 107), 76, 36, (17, 17), 1943, 117, false, 1, (238, 271)), // 17
        ((89, 107), 76, 36, (17, 17), 1956, 117, false, 1, (63, 107)),  // 15
        ((89, 107), 76, 36, (17, 17), 1933, 117, false, 1, (345, 363)), // 2
        ((89, 107), 76, 36, (17, 17), 1943, 117, true, 1, (284, 284)),  // 1
    ];

    /// The critical one of them shows that a critical doubles the spear's part
    /// alone: with the imbue's doubled too it would be over 400.
    #[test]
    fn every_hit_seen_under_an_imbue_is_one_the_rules_give() {
        let spear = AttackSkill {
            hits: 1,
            imbued: 117,
            ..AttackSkill::default()
        };
        let adds = (40.0, 66.0);
        let imbue = Imbue {
            skill: 1375,
            percent: 100,
            adds,
        };
        let imbue = imbued(&spear, imbue);
        for g in &IMBUED {
            let mut rng = Rng::with_seed(7);
            let all = [0.0, 0.999].into_iter().flat_map(|fraction| {
                let blow = sides(g, (fraction, fraction));
                // The spear's mastery is at level 0, which counts as 1.
                let attack = |told: f32, add: f32| (told + fraction + add) * 1.01;
                let part = Hitter {
                    attack: (attack(139.0, adds.0), attack(163.0, adds.1)),
                    balance: int_balance(84.0, 17),
                    percent: f32::from(imbue.percent),
                    bonus: 0.0,
                    magical: true,
                    ..blow.0
                };
                let part = (part, monster_guard(&monster(g.4), &imbue));
                let hit = |_| {
                    let (mut hp, mut dice) = (u32::MAX, Dice::default());
                    roll(
                        &blow,
                        Some(&part),
                        &spear,
                        |amount| amount,
                        &mut hp,
                        &mut dice,
                        &mut rng,
                    )
                    .1
                };
                (0..50_000).map(hit).collect::<Vec<_>>()
            });
            let (lo, hi) = all.fold((u32::MAX, 0), |(lo, hi), a| (lo.min(a), hi.max(a)));
            let seen = g.8;
            assert!(lo <= seen.0 && seen.1 <= hi, "{g:?}: {lo}..={hi}");
        }
    }

    /// Who falls is hit no more by the same blow [F OpenVSRO, e404152d5].
    #[test]
    fn nothing_lands_after_a_fall() {
        let skill = AttackSkill {
            hits: 3,
            ..AttackSkill::default()
        };
        let mut blow = sides(&IMBUED[0], (0.0, 0.0));
        let to = Position::at(25000, 999.0, 0.0, 1419.0);
        blow.1.falls = Some(Fall {
            arm: 4,
            chance: 100,
            to,
            lasts_ms: 3000,
        });
        let (mut hp, mut dice) = (u32::MAX, Dice::default());
        let mut rng = Rng::with_seed(7);
        let whole = |amount| amount;
        let (hits, ..) = roll(&blow, None, &skill, whole, &mut hp, &mut dice, &mut rng);
        let arm = |hit: &SkillPartDamage| match hit.effect {
            HitEffect::Displaced { arm, .. } | HitEffect::NoPayload { arm } => arm,
            _ => 0,
        };
        assert_eq!(hits.iter().map(arm).collect::<Vec<_>>(), [4, 8, 8]);
    }

    /// The hits of a Yeoha (1943) and a Mangnyang (1933) in the captures, by
    /// the character they hit: its level and parry, its physical and magical
    /// defence as 0x303D truncated them, the monster, its skill's `'att'`
    /// (kind, percent, least and most) and the least and the most amount seen.
    /// The levels are inferred, 17 from the EXP lost at a death, 1 and 2 from
    /// STR and HP. The skills are 177, 176, 160 and 161.
    type Struck = ((u8, u16), (u16, u16), u32, (u8, u16, u16, u16), (u32, u32));
    const STRUCK: [Struck; 8] = [
        ((17, 50), (19, 40), 1943, (10, 167, 94, 105), (88, 106)), // 7
        ((17, 50), (19, 40), 1943, (5, 167, 67, 79), (82, 96)),    // 5
        ((1, 34), (15, 32), 1943, (10, 167, 94, 105), (135, 135)), // 1
        ((1, 34), (15, 32), 1943, (5, 167, 67, 79), (119, 119)),   // 1
        ((2, 35), (13, 27), 1943, (10, 167, 94, 105), (149, 157)), // 2
        ((2, 35), (13, 27), 1943, (5, 167, 67, 79), (130, 135)),   // 2
        ((2, 35), (13, 27), 1933, (5, 200, 17, 19), (8, 8)),       // 2
        ((2, 35), (13, 27), 1933, (5, 100, 17, 19), (3, 3)),       // 2
    ];

    /// Every hit of a monster seen is one the rules give, whatever 0x303D
    /// truncated of the defence.
    #[test]
    fn every_hit_of_a_monster_seen_is_one_the_rules_give() {
        for s in &STRUCK {
            let &((level, parry), defense, id, (kind, percent, least, most), seen) = s;
            let skill = AttackSkill {
                percent,
                adds: (f32::from(least), f32::from(most)),
                magical: kind & 8 != 0,
                ..AttackSkill::default()
            };
            let h = monster_hitter(&monster(id), &skill);
            let whole = f32::from(if skill.magical { defense.1 } else { defense.0 });
            let mut rng = Rng::with_seed(7);
            let mut hits = |fraction| -> Vec<u32> {
                let guard = Guard {
                    level,
                    parry: f32::from(parry),
                    absorption: 0.0,
                    defense: whole + fraction,
                    block: 0,
                    ignore_critical: 0.0,
                    taken: 1.0,
                    suffers: 1.0,
                    loses: 0.0,
                    falls: None,
                    returns: None,
                    walled: false,
                    pierceable: false,
                    frail: false,
                };
                let hits = (0..50_000).map(|_| hit(&h, &guard, false, &mut rng));
                hits.collect()
            };
            let all = [hits(0.0), hits(0.999)].concat();
            let (lo, hi) = (all.iter().min().unwrap(), all.iter().max().unwrap());
            assert!(*lo <= seen.0 && seen.1 <= *hi, "{s:?}: {lo}..={hi}");
        }
    }

    /// With the same draws a champion and a unique monster deal what an ordinary
    /// one deals and a giant half as much again. An elite attacks harder, too,
    /// and so does a party monster, on top of its class.
    #[test]
    fn a_giant_deals_half_as_much_again() {
        let skill = AttackSkill {
            percent: 167,
            adds: (94.0, 105.0),
            ..AttackSkill::default()
        };
        let of = |rarity| {
            let yeoha = monster(1943);
            monster_hitter(&MonsterRef { rarity, ..yeoha }, &skill)
        };
        let guard = monster_guard(&monster(1933), &skill);
        let deals = |rarity| hit(&of(rarity), &guard, false, &mut Rng::with_seed(7));
        let plain = deals(0);
        assert_eq!([1, 3, 4].map(deals), [plain, plain, plain * 3 / 2]);
        assert_eq!((of(6).attack, of(6).class), ((141.0, 157.5), 1.5));
        let party = (1.2 * 94.0, 1.2 * 105.0);
        assert_eq!((of(0x10).attack, of(0x10).class), (party, 1.3));
        assert_eq!((of(0x14).attack, of(0x14).class), (party, 1.3 * 1.5));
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

    /// Of a chance of 40 percent, 34 are left if the other side ignores 17 percent of it,
    /// and 29 if it ignores 35.
    #[test]
    fn blue_values_give_and_lower_the_chance_of_a_critical_and_a_block() {
        let refdata = with_rows(RefData::default());
        let blue = |values: &[(u32, u16)]| -> Boosts {
            let values = values.iter();
            let row = |id| &refdata.magic_options()[&id];
            values
                .map(|&(id, amount)| Boosts::of_blue(row(id), amount))
                .sum()
        };
        let (critical, ignore_block) = ((257, 40), (104, 35));
        let (block, ignore_critical) = ((269, 40), (116, 17));
        let skill = AttackSkill {
            hits: 1,
            critical: true,
            ..AttackSkill::default()
        };
        let c = character("Hero", 969.0, 1419.0);
        let in_a_thousand = |attacker: &[(u32, u16)], target: &[(u32, u16)]| {
            let sides = (
                hitter(&c, &blue(attacker), false, &skill, &refdata),
                guard(&c, &blue(target), &skill, &refdata),
            );
            let (mut dice, mut rng) = (Dice::default(), Rng::with_seed(7));
            let mut hit = || {
                let (hits, ..) = roll(&sides, None, &skill, |_| 0, &mut 1, &mut dice, &mut rng);
                hits[0].effect.clone()
            };
            let (mut criticals, mut blocks) = (0_i32, 0_i32);
            for _ in 0..1000 {
                match hit() {
                    HitEffect::Damage { value, .. } => {
                        criticals += i32::from(value.kind == DamageValue::KIND_CRITICAL);
                    }
                    _ => blocks += 1,
                }
            }
            [criticals, blocks].map(|n| (n + 5) / 10)
        };
        assert_eq!(in_a_thousand(&[critical], &[]), [40, 0]);
        assert_eq!(in_a_thousand(&[critical], &[ignore_critical]), [34, 0]);
        assert_eq!(in_a_thousand(&[], &[block]), [0, 40]);
        assert_eq!(in_a_thousand(&[ignore_block], &[block]), [0, 29]);
    }

    /// A skill's adds ('att', third and fourth) join the attack, and the
    /// skill's own masteries grow the sum: SMASH adds 15 to 18 and grows by
    /// Bicheon (257), its 'MAAT' mastery (skilldata_5000.txt:3), here on 7,
    /// for bare hands at STR 20.
    #[test]
    fn a_skill_adds_to_the_attack_its_mastery_grows() {
        let c = Character {
            masteries: vec![(257, 7)],
            ..character("Hero", 969.0, 1419.0)
        };
        let refdata = RefData::default();
        let attack =
            |skill: &AttackSkill| hitter(&c, &Boosts::default(), false, skill, &refdata).attack;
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

    /// The attack of a European's skill grows by the passive skill that it names, and its hits
    /// come nearer to the most of it; an imbue's part gains nothing. SHIELDP_ATTACK_A_27 sets
    /// `E1SA` to 108, DUALP_HITRATE_A_10 `E2AH` to 37 [F OpenVSRO, e404152d5].
    #[test]
    fn a_passive_skill_grows_the_attack_that_names_it() {
        let number =
            |name: &str| u32::from_be_bytes(name.as_bytes().try_into().unwrap()).to_string();
        let mut refdata = RefData::default();
        for (id, name, value) in [("9", "E1SA", "108"), ("10", "E2AH", "37")] {
            let set = [number("setv"), number(name)];
            let columns = [(1, id), (69, &set[0]), (70, &set[1]), (71, value)];
            refdata.add_skills(&row(119, &columns)).unwrap();
        }
        let hero = |skills: &[u32]| Character {
            skills: skills.to_vec(),
            ..character("Hero", 969.0, 1419.0)
        };
        let named = |power, aim| AttackSkill {
            cast: Cast {
                passives: Passives {
                    power: Some(power),
                    aim: Some(aim),
                    ..Passives::default()
                },
                ..Cast::default()
            },
            ..AttackSkill::default()
        };
        let brings = |skills: &[u32], skill: &AttackSkill| {
            let h = hitter(&hero(skills), &Boosts::default(), false, skill, &refdata);
            (h.attack, h.aim)
        };
        let skill = named("E1SA", "E2AH");
        let (plain, _) = brings(&[], &skill);
        let grown = |a: f32| (f64::from(a) * 2.08) as f32;
        let both = ((grown(plain.0), grown(plain.1)), 37.0);
        assert_eq!(brings(&[9, 10], &skill), both);
        assert_eq!(brings(&[9, 10], &named("E2SA", "DGHR")), (plain, 0.0));
        let imbue = Imbue {
            skill: 90,
            percent: 100,
            adds: (0.0, 0.0),
        };
        let part = imbued(&skill, imbue);
        assert_eq!(brings(&[9, 10], &part), brings(&[], &part));
    }

    #[test]
    fn a_hit_gives_back_a_share_of_each_of_its_parts() {
        let (h, guard) = sides(&GROUPS[0], (0.0, 0.0));
        let back = |chance, class, magical, parts| {
            let returns = Returns {
                chance,
                percents: [20, 130],
                range: 100.0,
            };
            let guard = Guard {
                returns: Some(returns),
                ..guard
            };
            let h = Hitter {
                class,
                magical,
                ..h
            };
            returned(&h, &guard, parts, &mut Rng::with_seed(7))
        };
        assert_eq!(back(100, 1.0, false, [100, 10]), Some(33));
        assert_eq!(back(100, 1.0, true, [100, 10]), Some(143));
        // What a giant deals more does not count.
        assert_eq!(back(100, 1.5, false, [150, 0]), Some(20));
        assert_eq!(back(100, 1.0, false, [4, 0]), None);
        assert_eq!(back(0, 1.0, false, [100, 10]), None);
    }

    /// What is sure takes 2.5 percent less off for each level that who it is on is above who
    /// deals it, but a tenth at the least, and their share of their most HP whole
    /// [F OpenVSRO, e404152d5].
    #[test]
    fn what_is_sure_goes_by_the_levels_alone() {
        let (h, guard) = sides(&GROUPS[0], (0.0, 0.0));
        let (sure, level) = (100.0, 10);
        let h = Hitter { sure, level, ..h };
        let takes = |level| {
            let loses = 7.0;
            let guard = Guard {
                level,
                loses,
                ..guard
            };
            super::sure(&h, &guard)
        };
        assert_eq!([5, 10, 20, 80].map(takes), [107, 107, 82, 17]);
    }

    /// The shares of who hits and who is hit count last, even after the least that a hit deals
    /// [F OpenVSRO, e404152d5].
    #[test]
    fn the_shares_of_the_damage_count_last() {
        let (h, guard) = sides(&GROUPS[0], (0.0, 0.0));
        let guard = Guard {
            defense: h.attack.1,
            ..guard
        };
        let dealt = |deals, suffers| -> Vec<u32> {
            let (h, guard) = (Hitter { deals, ..h }, Guard { suffers, ..guard });
            let hit = |seed| super::hit(&h, &guard, false, &mut Rng::with_seed(seed));
            (0..50).map(hit).collect()
        };
        let least = dealt(1.0, 1.0);
        assert!(least.iter().all(|hit| (1..=17).contains(hit)));
        let halves: Vec<_> = dealt(1.0, 2.0).iter().map(|hit| hit / 2).collect();
        assert_eq!(halves, least);
        assert_eq!(dealt(0.0, 1.0), [0; 50]);
    }

    /// With four in a hundred, as a dress can have, so many hits on a monster meet no defense,
    /// and none on a character does [F OpenVSRO, e404152d5].
    #[test]
    fn some_hits_on_a_monster_meet_no_defense() {
        let (h, guard) = sides(&GROUPS[0], (0.0, 0.0));
        let h = Hitter { pierces: 4, ..h };
        // What it stops deals a tenth of the attack at most.
        let (defense, stopped) = (2.0 * h.attack.1, h.attack.1 / 10.0);
        let skill = AttackSkill {
            hits: 1,
            ..AttackSkill::default()
        };
        let pierced = |pierceable| {
            let guard = Guard {
                defense,
                pierceable,
                frail: false,
                ..guard
            };
            let (mut dice, mut rng) = (Dice::default(), Rng::with_seed(7));
            let mut dealt = || {
                let mut hp = u32::MAX;
                let sides = (h, guard);
                roll(
                    &sides,
                    None,
                    &skill,
                    |hit| hit,
                    &mut hp,
                    &mut dice,
                    &mut rng,
                )
                .1
            };
            let hits = (0..1000).filter(|_| dealt() as f32 > stopped);
            hits.count()
        };
        assert!((39..=41).contains(&pierced(true)));
        assert_eq!(pierced(false), 0);
    }

    /// With an aim that no stray outweighs, every hit has the most of the attack.
    #[test]
    fn an_aim_brings_a_hit_nearer_to_the_most() {
        let (h, guard) = sides(&GROUPS[0], (0.0, 0.0));
        let mut rng = Rng::with_seed(7);
        let mut dealt = |h: Hitter| -> BTreeSet<u32> {
            let hits = (0..50).map(|_| super::hit(&h, &guard, false, &mut rng));
            hits.collect()
        };
        let most = Hitter {
            attack: (h.attack.1, h.attack.1),
            ..h
        };
        assert!(dealt(h).len() > 1);
        assert_eq!(dealt(Hitter { aim: 200.0, ..h }), dealt(most));
    }

    /// The first number of a 'dru' is for physical hits and the second one for
    /// magical ones, but neither for an imbue's part. FIRE_PASSIVE_A_05 has 5 and
    /// 0, this made-up buff 3 and 7.
    #[test]
    fn a_dru_is_for_the_hits_of_its_kind() {
        let mut refdata = RefData::default();
        for (id, physical, magical) in [("1503", "5", "0"), ("9", "3", "7")] {
            let columns = [(1, id), (69, "6582901"), (70, physical), (71, magical)];
            refdata.add_skills(&row(119, &columns)).unwrap();
        }
        let c = character("Hero", 969.0, 1419.0);
        let boosts = [1503, 9].map(|id| Boosts::of(refdata.skill(id).unwrap()));
        let boosts: Boosts = boosts.into_iter().sum();
        let physical = AttackSkill {
            dru: true,
            ..AttackSkill::default()
        };
        let magical = AttackSkill {
            magical: true,
            ..physical
        };
        let imbue = Imbue {
            skill: 124,
            percent: 100,
            adds: (16.0, 26.0),
        };
        let imbue = imbued(&magical, imbue);
        let bonus = |skill| hitter(&c, &boosts, false, &skill, &refdata).bonus;
        assert_eq!([physical, magical, imbue].map(bonus), [8.0, 7.0, 0.0]);
    }

    /// `'odar' 15 20`, as in SKILL_QNO_EU_EASTEU_6_02_01, takes a fifth off a hit
    /// of 1000.
    #[test]
    fn who_is_spared_takes_less_of_a_hit() {
        let mut refdata = RefData::default();
        let columns = [(1, "7105"), (69, "1868849522"), (70, "15"), (71, "20")];
        refdata.add_skills(&row(119, &columns)).unwrap();
        let buff = Boosts::of(refdata.skill(7105).unwrap());
        let c = Character {
            level: 99,
            ..character("Hero", 969.0, 1419.0)
        };
        let skill = AttackSkill {
            percent: 100,
            adds: (1000.0, 1000.0),
            ..AttackSkill::default()
        };
        let h = monster_hitter(&monster(1933), &skill);
        let taken = |boosts| {
            let guard = guard(&c, &boosts, &skill, &refdata);
            hit(&h, &guard, false, &mut Rng::with_seed(7))
        };
        assert_eq!([Boosts::default(), buff].map(taken), [1000, 800]);
    }

    /// A magical skill hits with the magical attack, for bare hands 49 to
    /// 54.8 % of INT, and at level 17 an INT of 96 is balanced. It meets MD and
    /// MAR.
    #[test]
    fn a_magical_hit_reckons_with_int_and_meets_the_magical_defence() {
        let skill = AttackSkill {
            magical: true,
            ..AttackSkill::default()
        };
        let c = Character {
            intellect: 84,
            max_level: 17,
            ..character("Hero", 969.0, 1419.0)
        };
        let h = hitter(&c, &Boosts::default(), false, &skill, &RefData::default());
        let of_int = |percent: f32| 84.0 * percent / 100.0;
        assert_eq!(h.attack, (of_int(49.0), of_int(54.8)));
        assert_eq!(h.balance, 0.875);
        let monster = MonsterRef {
            mag_defense: 41.0,
            mag_absorption: 12.0,
            ..monster(1943)
        };
        let guard = monster_guard(&monster, &skill);
        assert_eq!((guard.defense, guard.absorption), (41.0, 12.0));
    }
}
