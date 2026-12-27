//! The wall that a character holds up ([`Wall`]) takes hits for them: the physical, the
//! magical or both. The client is told of its hits as of more on the one that holds it
//! [F OpenVSRO, e404152d5].

use packets::agent::ingame::{HitEffect, PerEntityDamage, SkillPartDamage};

use super::damage::{self, Dice, Guard, Hitter};
use crate::features::buff::api as buff;
use crate::refdata::{AttackSkill, RefData, Wall};
use crate::world::World;

/// The hits that a wall took.
pub(super) struct Walled {
    wall: Wall,
    hits: Vec<SkillPartDamage>,
}

/// The wall of `target`, if it holds one, takes the hits with `skill`. They are `parts`, the
/// attack itself and what an imbue adds to it. What the wall covers deals its holder
/// nothing, and no hit knocks them down. If it covers one part alone, its own hits are
/// told as void.
pub(super) fn takes(
    world: &mut World,
    target: u32,
    skill: &AttackSkill,
    parts: &mut [(Hitter, Guard)],
    dice: &mut Dice,
) -> Option<Walled> {
    let (wall, mut holds) = buff::wall(world, target)?;
    let covers = |h: &Hitter| match h.magical {
        true => wall.magical,
        false => wall.physical,
    };
    let on_wall = parts.iter().map(|(h, guard)| {
        let class = if covers(h) { h.class } else { 0.0 };
        // A wall has no level that a hit could be above. The original still centres the
        // roll by the level of who holds it.
        let guard = Guard {
            level: h.level,
            absorption: wall.absorption,
            defense: wall.defense,
            block: 0,
            taken: 1.0,
            falls: None,
            ..*guard
        };
        (Hitter { class, ..*h }, guard)
    });
    let on_wall: Vec<_> = on_wall.collect();
    let (mut left, mut rolled) = (holds, *dice);
    let (mut hits, taken) = damage::roll(
        &on_wall[0],
        on_wall.get(1),
        skill,
        |amount| amount,
        &mut left,
        &mut rolled,
        world.chance(),
    );
    buff::take(world, target, taken);
    parts[0].1.falls = None;
    if skill.harmless.is_some() || parts.iter().all(|(h, _)| covers(h)) {
        parts[0].1.walled = true;
        *dice = rolled;
        for hit in &mut hits {
            if let HitEffect::Damage { value, .. } = hit.effect {
                holds = holds.saturating_sub(value.amount);
                hit.effect = HitEffect::Walled {
                    value,
                    left: holds as u16,
                    holds: wall.holds as u16,
                };
            }
        }
    } else {
        hits.fill(damage::NOTHING);
        for (h, _) in parts.iter_mut().filter(|(h, _)| covers(h)) {
            h.class = 0.0;
        }
    }
    Some(Walled { wall, hits })
}

impl Walled {
    /// Whether the wall keeps the states of `skill` off who holds it: a magical one does,
    /// but the stun of an attack only a physical one, and that of a physical attack
    /// [F OpenVSRO, e404152d5].
    pub(super) fn keeps_off(&self, refdata: &RefData, skill: u32) -> bool {
        let Some(row) = refdata.skill(skill) else {
            return false;
        };
        let physical = matches!(row.param("att"), Some([kind, ..]) if kind & 4 != 0);
        match row.param("st") {
            None => self.wall.magical,
            Some(_) => self.wall.physical && physical,
        }
    }
}

/// What the client is told of the `hits` on `target` and, after them, on its wall.
pub(super) fn told(
    target: u32,
    hits: Vec<SkillPartDamage>,
    walled: Option<Walled>,
) -> impl Iterator<Item = PerEntityDamage> {
    let all = [Some(hits), walled.map(|walled| walled.hits)];
    let all = all.into_iter().flatten();
    all.map(move |hits| PerEntityDamage { target, hits })
}
