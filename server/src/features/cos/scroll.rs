//! What a scroll calls, and whether it does now.

use packets::region::is_dungeon;

use crate::features::combat::api as combat;
use crate::features::movement::api::{motion, mount, Motion};
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.item_use((3, 3, 3, 2), may_call, call);
}

// Why a scroll calls nothing (0xB04C) [F OpenVSRO, 3fd41c714].
const LEVEL_TOO_LOW: u16 = 0x186C;
const TELEPORTS: u16 = 0x1869;
const NOT_NOW: u16 = 5;
const IN_A_DUNGEON: u16 = 0x1879;
const RIDES: u16 = 0x185C;
/// A transporter is for who has a job, which no character has yet.
const WITHOUT_A_JOB: u16 = 0x1849;
const FIGHTS: u16 = 0x1878;

/// Whether the scroll `ref_id` calls a mount for the character `uid` now. The
/// questions stand in the original's order. What counts is the level the scroll
/// asks for, not the mount's own [F OpenVSRO, 3fd41c714]. Two of its refusals are
/// missing: to who is about to log out (0x186B), and to a murderer (0x1876),
/// which this server does not know.
pub(super) fn may_call(world: &World, uid: u32, ref_id: u32) -> Result<(), u16> {
    let player = world.player(uid).expect("who uses an item is a player");
    let (level, at) = (player.character.level, player.character.position);
    let scroll = world.refdata().item(ref_id);
    let least = scroll.and_then(|scroll| scroll.required_level());
    let too_low = least.is_some_and(|least| u32::from(level) < least);
    let sits = matches!(motion(world, uid), Motion::Sits | Motion::Changes);
    let refusals = [
        (too_low, LEVEL_TOO_LOW),
        (world.scroll_works(uid), TELEPORTS),
        (sits, NOT_NOW),
        (is_dungeon(at.region), IN_A_DUNGEON),
        (combat::casts(world, uid), NOT_NOW),
        (world.rides(uid), RIDES),
        (called(world, uid, ref_id).is_none(), WITHOUT_A_JOB),
        (combat::fights(world, uid), FIGHTS),
    ];
    let refusal = refusals.into_iter().find(|(applies, _)| *applies);
    refusal.map_or(Ok(()), |(_, code)| Err(code))
}

/// The character `uid` used the scroll `ref_id`: it is in the saddle of what that
/// calls, which is unhurt. An attack that has not hit yet is broken off [U].
fn call(world: &mut World, uid: u32, ref_id: u32) {
    let called = called(world, uid, ref_id).expect("it was asked whether the scroll calls");
    let model = world.refdata().mount(called);
    let hp = model.expect("a scroll calls a mount's model").max_hp;
    combat::break_off(world, uid);
    mount(world, uid, called, hp);
}

/// The model of the mount the scroll `ref_id` calls for the character `uid`, by
/// the code name beside `Param1`. Nine of the 24 scrolls for mounts in the user's
/// data list levels beside `Param2`, `5,10,20` and so on: each has a model of its
/// own, `COS_C_TIGER_20`, and the highest one reached counts [F OpenVSRO,
/// 3fd41c714].
fn called(world: &World, uid: u32, ref_id: u32) -> Option<u32> {
    let scroll = world.refdata().item(ref_id)?;
    let name = scroll.param_desc(1)?;
    let Some(levels) = scroll.param_desc(2) else {
        return world.refdata().mount_named(name);
    };
    let level = world.player(uid)?.character.level;
    let levels = levels.split(',').filter_map(|least| least.parse().ok());
    let reached = levels.filter(|least: &u8| *least <= level).max();
    let name = format!("{name}_{}", reached.unwrap_or(1));
    world.refdata().mount_named(&name)
}
