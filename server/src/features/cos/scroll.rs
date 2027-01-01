//! What a scroll calls, a mount or a transport, and whether it does now.

use packets::agent::job::Job;
use packets::region::is_dungeon;

use super::{first_of, hides, transport};
use crate::features::combat::api as combat;
use crate::features::movement::api::{motion, mount, Motion};
use crate::features::travel::api::scroll_holds;
use crate::outfit::{self, worn_suit};
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.item_use((3, 3, 3, 2), may_call, call);
}

// Why a scroll calls nothing (0xB04C) [F OpenVSRO, 3fd41c714].
const LEVEL_TOO_LOW: u16 = 0x186C;
const LOGS_OUT: u16 = 0x186B;
const TELEPORTS: u16 = 0x1869;
const NOT_NOW: u16 = 5;
const CHANGES_SUIT: u16 = 0x189D;
const CHANGES_CAPE: u16 = 0x18AD;
const HIDES: u16 = 0x187A;
const THIEF_OFF_THE_BATTLEFIELD: u16 = 0x1895;
const IN_A_DUNGEON: u16 = 0x1879;
const HAS_ONE: u16 = 0x185C;
const NO_TRADER_OR_THIEF: u16 = 0x1849;
const FIGHTS: u16 = 0x1878;
const MURDERER: u16 = 0x1876;

/// Whether the scroll `ref_id` calls a mount or a transport for the character `uid` now.
/// The questions stand in the original's order. What counts is the level the scroll
/// asks for, not the mount's own [F OpenVSRO, 3fd41c714].
pub(super) fn may_call(world: &World, uid: u32, ref_id: u32) -> Result<(), u16> {
    let player = world.player(uid).expect("who uses an item is a player");
    let (level, at) = (player.character.level, player.character.position);
    let scroll = world.refdata().item(ref_id);
    let least = scroll.and_then(|scroll| scroll.required_level());
    let too_low = least.is_some_and(|least| u32::from(level) < least);
    let sits = matches!(motion(world, uid), Motion::Sits | Motion::Changes);
    let changing = outfit::changing(world, uid);
    let model = called(world, uid, ref_id);
    let is_transport = model.is_some_and(|model| transport::is_one(world, model));
    let has_one = world.rides(uid) || transport::stored(world, uid).is_some();
    let suit = worn_suit(world.refdata(), &player.character);
    let may_trade = matches!(suit, Some(Job::Trader | Job::Thief));
    let is_thief = suit == Some(Job::Thief);
    let off_the_battlefield = !world.refdata().is_battlefield(at.region);
    first_of([
        (too_low, LEVEL_TOO_LOW),
        (world.logs_out(uid), LOGS_OUT),
        (scroll_holds(world, uid), TELEPORTS),
        (sits, NOT_NOW),
        (changing == Some(outfit::SUIT), CHANGES_SUIT),
        (changing == Some(outfit::CAPE), CHANGES_CAPE),
        (model.is_none(), NOT_NOW),
        (hides(world, uid), HIDES),
        (
            is_transport && is_thief && off_the_battlefield,
            THIEF_OFF_THE_BATTLEFIELD,
        ),
        (is_dungeon(at.region), IN_A_DUNGEON),
        (combat::casts(world, uid), NOT_NOW),
        (has_one, HAS_ONE),
        (is_transport && !may_trade, NO_TRADER_OR_THIEF),
        (!is_transport && world.is_murderer(uid), MURDERER),
        (combat::fights(world, uid), FIGHTS),
    ])
}

/// The character `uid` used the scroll `ref_id`: it is in the saddle of what that
/// calls, which is unhurt. An attack that has not hit yet is broken off [U]. Who goes about as
/// somebody else is itself again [F OpenVSRO, e404152d5].
fn call(world: &mut World, uid: u32, ref_id: u32) {
    world.unmask(uid);
    let called = called(world, uid, ref_id).expect("it was asked whether the scroll calls");
    let model = world.refdata().mount(called);
    let hp = model.expect("a scroll calls a mount's model").max_hp;
    combat::break_off(world, uid);
    if transport::is_one(world, called) {
        transport::call(world, uid, called, hp);
    } else {
        mount(world, uid, called, hp);
    }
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
