//! What a fight wears down [F OpenVSRO, e404152d5]. As its hits land, an action
//! rolls for the weapon behind it, for what its target wears and for the shield
//! that blocked. Each loses a point at most. Nothing but a fight takes any.

use packets::agent::ingame::{DamageContent, HitEffect};

use crate::durability::{left, set_wear};
use crate::values::WEAPON_SLOT;
use crate::world::World;

/// What each hit of an action adds to the chance of a loss, in percent. The
/// vSRO server took 163 points off weapons in 7,350 hits, 2.2 %
/// [V capture, peer vSRO].
const PER_HIT: u32 = 2;

const SHIELD_SLOT: u8 = 7;

/// How the hits of an action went. Those after the target's death did neither.
#[derive(Clone, Copy, Default)]
pub(super) struct Hits {
    pub struck: u32,
    pub blocked: u32,
}

impl From<&DamageContent> for Hits {
    fn from(damage: &DamageContent) -> Self {
        let mut hits = Hits::default();
        for hit in damage.entities.iter().flat_map(|entity| &entity.hits) {
            match hit.effect {
                HitEffect::NoPayload { .. } if hit.is_avoided() => hits.blocked += 1,
                HitEffect::NoPayload { .. } => {}
                _ => hits.struck += 1,
            }
        }
        hits
    }
}

/// The weapon of `uid` after an action of its own.
pub(super) fn weapon(world: &mut World, uid: u32, hits: Hits) {
    if costs(world, hits.struck) {
        lose(world, uid, WEAPON_SLOT);
    }
}

/// What the character `uid` wears after an action that hit it. The slots of the
/// armour and the shield roll in turn, and the first one that comes up loses a
/// point, or nobody does if nothing is there. Three points in 37 hits were seen
/// [V capture, peer vSRO]. What the shield blocked costs it another.
pub(super) fn armour(world: &mut World, uid: u32, hits: Hits) {
    let mut slots = [0, 1, 2, 3, 4, 5, SHIELD_SLOT].into_iter();
    if let Some(slot) = slots.find(|_| costs(world, hits.struck)) {
        lose(world, uid, slot);
    }
    if costs(world, hits.blocked) {
        lose(world, uid, SHIELD_SLOT);
    }
}

/// Whether `hits` hits cost a point this time.
fn costs(world: &mut World, hits: u32) -> bool {
    hits > 0 && world.chance().u32(0..100) < PER_HIT * hits
}

/// What the character `uid` wears in `slot` loses a point, if it has one left.
fn lose(world: &mut World, uid: u32, slot: u8) {
    let player = world.player(uid).expect("it fights");
    let mut worn = player.character.equipment.iter();
    let item = worn.find(|item| item.slot == slot);
    let item = item.filter(|item| left(item, world.refdata()) > 0);
    if let Some(wear) = item.map(|item| item.wear) {
        set_wear(world, uid, slot, wear + 1);
    }
}
