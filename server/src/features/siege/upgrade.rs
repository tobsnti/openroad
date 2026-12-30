//! What the war aide of a fortress has done to its structures ([`structures`]), for the guild that
//! holds it: a barricade is built, a structure is built up to its next step for gold and points
//! of the guild, and a damaged or destroyed one is repaired for gold. The checks, their order,
//! their codes and the costs are the original's [F OpenVSRO, e404152d5].

use packets::agent::guild_leadership::GP_FOR_STRUCTURE;
use packets::agent::siege_request::{BuildTime, SiegeDone};
use sro_textdata::characterdata::{StructureCosts, StructureKind};

use super::build::room_for_barricade;
use super::officers::{post_of, COMMANDER, OF_THE_WAR};
use super::structures::{self, at, kind_of, place_of};
use super::{applications, holder, war};
use crate::clock::unix_now;
use crate::features::inventory::api::tell_gold;
use crate::placed::WAR_AIDE;
use crate::refdata::SiegePlace;
use crate::talk::counter;
use crate::world::World;

const NOT_THERE: u16 = 3;
const WAR: u16 = 0x2818;
const NO_BARRICADE: u16 = 0x281F;
const ELSEWHERE_TO_BUILD: u16 = 0x2820;
const NOT_BUILT_UP: u16 = 0x2822;
const ELSEWHERE_TO_BUILD_UP: u16 = 0x2823;
const NO_SUCH_CHOICE: u16 = 0x2824;
const ELSEWHERE_TO_REPAIR: u16 = 0x2826;
const NOT_ENOUGH_TO_REPAIR: u16 = 0x2830;
const NOTHING_TO_REPAIR: u16 = 0x2831;
const STAYS_IN_RUINS: u16 = 0x2832;
const NO_RIGHT: u16 = 0x2833;
const LEVEL_TOO_LOW: u16 = 0x2834;
const NOT_ENOUGH_GOLD: u16 = 0x2835;
const NOT_ENOUGH_POINTS: u16 = 0x2836;
const TOO_NEW: u16 = 0x2837;
const DAMAGED: u16 = 0x2839;

/// The most HP that are repaired at once.
const MOST_REPAIRED: u32 = 4_000_000;

/// The character has a barricade built.
pub(super) fn build(
    world: &mut World,
    uid: u32,
    npc: u32,
    fortress_id: u32,
    place: u32,
) -> Result<SiegeDone, u16> {
    let guild = aided(world, uid, npc)?;
    let there = place_of(world, place).ok_or(NOT_THERE)?;
    if kind_of(world, there) != Some(StructureKind::Barricade) {
        return Err(NO_BARRICADE);
    }
    if there.fortress_id != fortress_id {
        return Err(ELSEWHERE_TO_BUILD);
    }
    room_for_barricade(world, there)?;
    let there = there.clone();
    structures::build(world, &there, guild);
    Ok(SiegeDone::Built { fortress_id, place })
}

/// The character has the structure of a place built up by one of its choices.
pub(super) fn build_up(
    world: &mut World,
    uid: u32,
    npc: u32,
    [fortress_id, place]: [u32; 2],
    choice: u8,
) -> Result<SiegeDone, u16> {
    let guild = aided(world, uid, npc)?;
    let there = place_of(world, place).ok_or(NOT_THERE)?.clone();
    let (next, costs) = may_build_up(world, uid, guild, &there, fortress_id, choice)?;
    world.spend_guild_points(guild, uid, costs.guild_points, GP_FOR_STRUCTURE);
    structures::build_up(world, &there, next);
    pay(world, uid, costs.gold.into());
    Ok(SiegeDone::Upgraded {
        fortress_id,
        place,
        choice,
    })
}

/// The next step of the structure at the place, and what the one that stands there costs, if the
/// character `uid` of `guild` may have it built up.
fn may_build_up(
    world: &World,
    uid: u32,
    guild: u32,
    place: &SiegePlace,
    fortress_id: u32,
    choice: u8,
) -> Result<(u32, StructureCosts), u16> {
    // Ours for the place of a command post, which is not for the holder: the original builds it
    // up here too.
    if matches!(
        kind_of(world, place),
        Some(StructureKind::Barricade | StructureKind::CommandPost)
    ) {
        return Err(NOT_BUILT_UP);
    }
    if war::is_on(world) {
        return Err(WAR);
    }
    if choice > 3 {
        return Err(NO_SUCH_CHOICE);
    }
    if place.fortress_id != fortress_id {
        return Err(ELSEWHERE_TO_BUILD_UP);
    }
    let (_, stands, _) = at(world, place).ok_or(NOT_THERE)?;
    if stands.hp < stands.data.max_hp {
        return Err(DAMAGED);
    }
    let refdata = world.refdata();
    let next = refdata.built_up(stands.ref_id, choice).ok_or(NOT_THERE)?;
    let costs = refdata.structure_costs(stands.ref_id).ok_or(NOT_THERE)?;
    let level = refdata.structure_costs(next).ok_or(NOT_THERE)?.level;
    if post_of(world, uid).unwrap_or(0) & (COMMANDER | OF_THE_WAR) == 0 {
        return Err(NO_RIGHT);
    }
    let character = &world.player(uid).ok_or(NOT_THERE)?.character;
    if u32::from(character.level) < level {
        return Err(LEVEL_TOO_LOW);
    }
    if character.gold < u64::from(costs.gold) {
        return Err(NOT_ENOUGH_GOLD);
    }
    let points = world.known_guild(guild).ok_or(NOT_THERE)?.points;
    if points < costs.guild_points {
        return Err(NOT_ENOUGH_POINTS);
    }
    if minutes_left(world, place, costs) > 0 {
        return Err(TOO_NEW);
    }
    Ok((next, costs))
}

/// The character has the structure of a place repaired. All of it or nothing.
pub(super) fn repair(
    world: &mut World,
    uid: u32,
    npc: u32,
    fortress_id: u32,
    place: u32,
) -> Result<SiegeDone, u16> {
    aided(world, uid, npc)?;
    if war::is_on(world) {
        return Err(WAR);
    }
    let there = place_of(world, place).ok_or(NOT_THERE)?;
    if there.fortress_id != fortress_id {
        return Err(ELSEWHERE_TO_REPAIR);
    }
    let (structure, stands, _) = at(world, there).ok_or(NOT_THERE)?;
    let (hp, whole) = (stands.hp, stands.data.max_hp);
    let costs = world.refdata().structure_costs(stands.ref_id);
    let costs = costs.ok_or(NOT_THERE)?;
    let again = match hp {
        0 => costs.revive.ok_or(STAYS_IN_RUINS)?,
        _ => 0,
    };
    let missing = whole.saturating_sub(hp.max(1));
    if missing == 0 {
        return Err(NOTHING_TO_REPAIR);
    }
    let each = (costs.repair / whole).max(1);
    let price = u64::from(missing) * u64::from(each) + u64::from(again);
    let gold = world.player(uid).ok_or(NOT_THERE)?.character.gold;
    if price > gold || missing > MOST_REPAIRED {
        return Err(NOT_ENOUGH_TO_REPAIR);
    }
    structures::repair(world, structure);
    pay(world, uid, price);
    Ok(SiegeDone::Repaired {
        fortress_id,
        place,
        hp: whole,
    })
}

/// How many minutes each structure of the fortress has yet to stand until it can be built up.
pub(super) fn times(world: &World, fortress_id: u32) -> Result<SiegeDone, u16> {
    applications::row(world, fortress_id).ok_or(NOT_THERE)?;
    let times = structures::of(world, fortress_id).filter_map(|(_, stands, structure)| {
        let place = place_of(world, structure.place)?;
        let costs = world.refdata().structure_costs(stands.ref_id)?;
        Some(BuildTime {
            place: structure.place,
            minutes: minutes_left(world, place, costs),
        })
    });
    let times = times.collect();
    Ok(SiegeDone::BuildTimes { fortress_id, times })
}

fn minutes_left(world: &World, place: &SiegePlace, costs: StructureCosts) -> u32 {
    let stood = unix_now().saturating_sub(structures::since(world, place.id)) / 60;
    let left = u64::from(costs.minutes).saturating_sub(stood);
    left as u32
}

/// The number of the guild of the character `uid`, which holds the fortress whose war aide it
/// speaks with. The original's aide only shows himself to that guild.
pub(super) fn aided(world: &World, uid: u32, npc: u32) -> Result<u32, u16> {
    counter(world, uid, npc, WAR_AIDE)?;
    let region = world
        .player(uid)
        .ok_or(NOT_THERE)?
        .character
        .position
        .region;
    let fortress = world.refdata().fortress_at(region).ok_or(NOT_THERE)?;
    let holder = holder(world, fortress).filter(|holder| world.guild_of(uid) == Some(*holder));
    holder.ok_or(NO_RIGHT)
}

fn pay(world: &mut World, uid: u32, gold: u64) {
    if let Some(player) = world.player_mut(uid) {
        player.character.gold -= gold;
        tell_gold(world, uid, 0);
    }
}
