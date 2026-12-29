//! How a structure of a fortress is struck. Idea: neither its defence nor luck, levels or an
//! imbue count, only the attack and the type of the weapon. And as it is many times as wide as a
//! body, it is struck from the nearest edge of its floor and not from its middle
//! [F OpenVSRO, e404152d5].

use fastrand::Rng;
use packets::agent::ingame::{DamageValue, HitEffect, SkillPartDamage};

use super::damage::NOTHING;
use crate::values::weapon;
use crate::world::World;

/// The type (TypeID4) of the weapons that are made for structures.
const SIEGE_WEAPON: usize = 16;

/// What a weapon of each type does to a structure: the share of its attack, and how far it
/// reaches there, if not as far as elsewhere [F OpenVSRO, e404152d5].
const WEAPONS: [(f32, Option<f32>); SIEGE_WEAPON + 1] = [
    (0.0, None),           // no weapon
    (0.0, None),           // bare hands
    (0.3, None),           // sword
    (0.27, None),          // blade
    (0.522, None),         // spear
    (0.4698, None),        // glaive
    (0.126, Some(130.0)),  // bow
    (0.4356, None),        // one-handed sword
    (0.66, None),          // two-handed sword
    (0.2508, None),        // axes
    (0.2075, Some(100.0)), // warlock rod
    (0.2075, Some(100.0)), // staff
    (0.141, Some(130.0)),  // crossbow
    (0.165, None),         // daggers
    (0.25, Some(100.0)),   // harp
    (0.2075, Some(100.0)), // cleric rod
    (1.0, None),           // siege weapon
];

/// The type of the weapon that the character `uid` holds.
fn held(world: &World, uid: u32) -> usize {
    let player = world.player(uid).expect("an attacker is a player");
    let kind = world.refdata().weapon_kind(weapon(&player.character));
    kind.map_or(0, usize::from)
}

fn is_structure(world: &World, target: u32) -> bool {
    let monster = world.monster(target);
    monster.is_some_and(|monster| monster.structure.is_some())
}

/// How far `uid` strikes at `target` with a weapon that reaches `reach` far elsewhere.
pub(super) fn reach(world: &World, uid: u32, target: Option<u32>, reach: f32) -> f32 {
    let on_it = target.filter(|target| is_structure(world, *target));
    let on_it = on_it.and_then(|_| WEAPONS[held(world, uid)].1);
    on_it.unwrap_or(reach)
}

/// What a hit of `uid` with this `attack`, least and most, takes off `target`, if only the type
/// of its weapon says so: off a structure, and off all else with a weapon made for those, which
/// is 1 point then.
pub(super) fn force(
    world: &World,
    uid: u32,
    target: u32,
    attack: (f32, f32),
) -> Option<(f32, f32)> {
    let kind = held(world, uid);
    let share = match is_structure(world, target) {
        true => WEAPONS[kind].0,
        false if kind == SIEGE_WEAPON => 0.0,
        false => return None,
    };
    Some((attack.0 * share, attack.1 * share))
}

/// `count` hits that each take between `least` and `most` off `hp`, but at least 1 point, and
/// what they take together.
pub(super) fn hits(
    (least, most): (f32, f32),
    count: u8,
    hp: &mut u32,
    rng: &mut Rng,
) -> (Vec<SkillPartDamage>, u32) {
    let (mut hits, mut dealt) = (Vec::new(), 0);
    for _ in 0..count {
        if *hp == 0 {
            hits.push(NOTHING);
            continue;
        }
        let amount = (least + (most - least) * rng.f32()).max(1.0) as u32;
        *hp = hp.saturating_sub(amount);
        dealt += amount;
        let value = DamageValue {
            kind: DamageValue::KIND_NORMAL,
            amount,
        };
        hits.push(SkillPartDamage {
            killing_blow: *hp == 0,
            effect: HitEffect::Damage { value, unknown: 0 },
        });
    }
    (hits, dealt)
}
