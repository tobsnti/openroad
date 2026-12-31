//! The helpers of a fortress (0x705E 3 and 4): the war aide, the smith and the trainer always stand
//! in it, but work only for the guild that holds it, and only once its master has hired them.
//!
//! Idea: a bit each says who is hired, and [`serves`] is the one answer to what an NPC in a
//! fortress offers a character, for its window as for whatever is asked of it. The checks, their
//! order, their codes and the price are the original's [F OpenVSRO, e404152d5].

use packets::agent::guild_leadership::GP_FOR_HELPERS;
use packets::agent::siege_request::SiegeDone;

use super::applications::row;
use super::taxes::may;
use super::upgrade::pay;
use super::war::{self, is_holders};
use super::{holder, kin};
use crate::persist::Kept;
use crate::placed::{MANAGER, SMITH_OF_FORTRESS, TRAINER_OF_FORTRESS, WAR_AIDE};
use crate::registrar::Registrar;
use crate::talk::counter;
use crate::world::World;

const AIDE: u8 = 1;
const SMITH: u8 = 2;
const TRAINER: u8 = 4;

/// For all that are hired at once, as the original has it. Its client hires one by one.
const GOLD: u64 = 30_000;
const POINTS: u32 = 3_000;

const NOT_THERE: u16 = 3;
const HIRED: u16 = 0x2809;
const NOT_ENOUGH_POINTS: u16 = 0x280E;
const NOT_ENOUGH_GOLD: u16 = 0x280F;
const WAR: u16 = 0x2818;

pub(super) fn register(r: &mut Registrar) {
    r.persist::<Helpers>(
        "siege_helpers",
        &[include_str!("migrations/0006_helpers.sql")],
    );
}

/// By the fortresses' ids. One without helpers may have no entry.
pub(super) struct Helpers(pub(super) Kept<Hired>);

/// The bits of those that are hired.
#[derive(Clone, Copy, Default)]
pub(super) struct Hired(pub(super) u8);

fn hired(world: &World, fortress: u32) -> u8 {
    let hired = world.state::<Helpers>().0.get(fortress);
    hired.copied().unwrap_or_default().0
}

pub(super) fn show(world: &World, uid: u32, npc: u32, fortress: u32) -> Result<SiegeDone, u16> {
    counter(world, uid, npc, MANAGER)?;
    row(world, fortress).ok_or(NOT_THERE)?;
    let hired = hired(world, fortress);
    Ok(SiegeDone::Helpers { hired })
}

/// Hires the helpers with these bits, and gives the bits of all that are hired then.
pub(super) fn hire(
    world: &mut World,
    uid: u32,
    npc: u32,
    fortress: u32,
    wanted: u8,
) -> Result<u8, u16> {
    counter(world, uid, npc, MANAGER)?;
    if war::is_on(world) {
        return Err(WAR);
    }
    row(world, fortress).ok_or(NOT_THERE)?;
    may(world, uid, fortress)?;
    // The original also takes the price for nobody.
    if wanted == 0 || wanted & !(AIDE | SMITH | TRAINER) != 0 {
        return Err(NOT_THERE);
    }
    let before = hired(world, fortress);
    if before & wanted != 0 {
        return Err(HIRED);
    }
    if world.player(uid).ok_or(NOT_THERE)?.character.gold < GOLD {
        return Err(NOT_ENOUGH_GOLD);
    }
    let guild = holder(world, fortress).ok_or(NOT_THERE)?;
    if world.known_guild(guild).ok_or(NOT_THERE)?.points < POINTS {
        return Err(NOT_ENOUGH_POINTS);
    }
    world.spend_guild_points(guild, uid, POINTS, GP_FOR_HELPERS);
    pay(world, uid, GOLD);
    let hired = before | wanted;
    let helpers = &mut world.state_mut::<Helpers>().0;
    helpers.insert(fortress, Hired(hired));
    Ok(hired)
}

/// The fortress has fallen: its helpers go with the guild that has hired them.
pub(super) fn dismiss(world: &mut World, fortress: u32) {
    world.state_mut::<Helpers>().0.remove(fortress);
}

/// Whether the NPC with this option does anything for the character `uid`. In a fortress its
/// manager does for the guild that holds it and the union of that guild, and a helper for that
/// guild alone once it has hired him; all others are there for everybody.
pub(super) fn serves(world: &World, uid: u32, option: u8) -> bool {
    let region = world
        .player(uid)
        .map(|player| player.character.position.region);
    let Some(fortress) = region.and_then(|region| world.refdata().fortress_at(region)) else {
        return true;
    };
    let works =
        |helper: u8| hired(world, fortress) & helper != 0 && is_holders(world, uid, fortress);
    match option {
        MANAGER => {
            let guilds = world.guild_of(uid).zip(holder(world, fortress));
            guilds.is_some_and(|(own, holder)| kin(world, own, holder))
        }
        WAR_AIDE => works(AIDE),
        SMITH_OF_FORTRESS => works(SMITH),
        TRAINER_OF_FORTRESS => works(TRAINER),
        _ => true,
    }
}
