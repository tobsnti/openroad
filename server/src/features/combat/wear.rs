//! What a fight wears down [F OpenVSRO, e404152d5]. An action rolls for it once,
//! as its hits land, and takes one point at most; nothing but a fight takes any.

use packets::agent::ingame::{DamageContent, HitEffect};

use crate::durability::{left, set_wear};
use crate::values::WEAPON_SLOT;
use crate::world::World;

/// What each hit of an action adds to the chance of a loss, in percent. The
/// vSRO server took 163 points off weapons in 7,350 hits, 2.2 %
/// [V capture, peer vSRO].
const PER_HIT: u32 = 2;

/// How many hits of `damage` struck: not those that were blocked, nor those
/// after the target's death.
pub(super) fn struck(damage: &DamageContent) -> u32 {
    let hits = damage.entities.iter().flat_map(|entity| &entity.hits);
    let struck = hits.filter(|hit| !matches!(hit.effect, HitEffect::NoPayload { .. }));
    struck.count() as u32
}

/// The weapon of `uid` after an action of which `struck` hits struck.
pub(super) fn weapon(world: &mut World, uid: u32, struck: u32) {
    let player = world.player(uid).expect("an attacker is a player");
    let mut worn = player.character.equipment.iter();
    let weapon = worn.find(|item| item.slot == WEAPON_SLOT);
    let weapon = weapon.filter(|item| left(item, world.refdata()) > 0);
    let Some(wear) = weapon.map(|item| item.wear) else {
        return;
    };
    if world.chance().u32(0..100) < PER_HIT * struck {
        set_wear(world, uid, WEAPON_SLOT, wear + 1);
    }
}
