//! Who takes hits: a monster, a companion, or a character, for which its mount takes them
//! in the saddle. The uid of a target is its own, and that of the character then
//! [F OpenVSRO, e404152d5].

use super::ailment;
use super::damage::{self, Guard};
use crate::refdata::AttackSkill;
use crate::world::World;

/// How `uid` defends itself against `skill`.
pub(super) fn guard(world: &World, uid: u32, skill: &AttackSkill) -> Guard {
    let refdata = world.refdata();
    if let Some(monster) = world.monster(uid) {
        let mut guard = damage::monster_guard(&monster.data, skill);
        guard.parry *= ailment::parry_left(world, uid);
        return guard;
    }
    if let Some(companion) = world.companion(uid) {
        return damage::monster_guard(&companion.data, skill);
    }
    if let Some(mount) = world.mount(uid) {
        let row = refdata.mount(mount.ref_id).expect("a mount has its row");
        return damage::monster_guard(&row, skill);
    }
    let player = world.player(uid).expect("it is there to be hit");
    damage::guard(&player.character, &world.boosts(uid), skill, refdata)
}

/// The HP that hits on `uid` are taken off.
pub(super) fn hp(world: &mut World, uid: u32) -> &mut u32 {
    if world.monster(uid).is_some() {
        return &mut world.monster_mut(uid).expect("it is there").hp;
    }
    if world.companion(uid).is_some() {
        return &mut world.companion_mut(uid).expect("it is there").hp;
    }
    if world.rides(uid) {
        return &mut world.mount_mut(uid).expect("it rides").hp;
    }
    let player = world.player_mut(uid).expect("it is there to be hit");
    &mut player.character.hp
}
