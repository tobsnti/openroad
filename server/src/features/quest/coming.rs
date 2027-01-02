//! The quests that no NPC gives. Such a quest comes to the character by itself, when it rises to the
//! level for it or is in the game with that.

use super::marks::EASY;
use super::{journal, talk};
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.on_enter(come);
    r.on_rise(|world, uid, _| come(world, uid));
}

/// The character `uid` gets the quests that come by themselves and that it can have, but none that
/// is far too easy for it: the original gives each at the moment when the character has the level
/// [F OpenVSRO, e404152d5], and one that had it before this server did so gets those that are
/// still of use.
fn come(world: &mut World, uid: u32) {
    let Some(level) = world.player(uid).map(|player| player.character.level) else {
        return;
    };
    let quests = world.refdata().quests().iter();
    let coming = quests.filter(|quest| quest.comes() && level <= quest.from.saturating_add(EASY));
    let coming = coming.filter(|quest| talk::can_have(world, uid, quest));
    let coming: Vec<u32> = coming.map(|quest| quest.id).collect();
    for id in coming {
        if !journal::full(world, uid) {
            journal::take(world, uid, id);
        }
    }
}
