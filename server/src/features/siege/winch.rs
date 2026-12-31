//! What the guild of a fortress does to its buildings by hand: it opens and shuts a gate at the
//! winch behind it, and takes down a barricade of its own. The checks, their order and their
//! codes are the original's [F OpenVSRO, e404152d5].

use packets::agent::entity_spawn::STRUCTURE_DESTROYED;
use packets::agent::siege_request::SiegeDone;
use sro_textdata::characterdata::StructureKind;

use super::holder;
use super::officers::post_of;
use super::structures;
use crate::monster::gate_of;
use crate::placed::WINCH;
use crate::talk::counter;
use crate::world::World;

const SHUT: u16 = 0;
const OPEN: u16 = 2;

const UNKNOWN: u16 = 3;
/// The winch has no gate, to open and to shut.
const NO_GATE_TO_OPEN: u16 = 0x2827;
const NO_GATE_TO_SHUT: u16 = 0x2828;
const OTHER_FORTRESS: u16 = 0x2829;
const NO_BARRICADE: u16 = 0x282B;
const OTHER_GUILD: u16 = 0x282C;
const NO_RIGHT: u16 = 0x282F;
const IN_RUINS: u16 = 0x283C;

/// The posts that move the gates and take down barricades, a bit each: the master, the deputy
/// and the administrator of the battle.
pub(super) const POSTS: u8 = 1 | 2 | 4;

/// The gate of the winch `npc` opens or shuts, for one with a post in the guild that holds the
/// fortress. `None` if it was so before. Only the client of the original checks the guild and
/// the post, by what it shows. Ours is for the server, or an attacker could open every gate.
pub(super) fn move_gate(
    world: &mut World,
    uid: u32,
    npc: u32,
    fortress_id: u32,
    state: u16,
) -> Result<Option<SiegeDone>, u16> {
    let winch = counter(world, uid, npc, WINCH)?;
    if state != OPEN && state != SHUT {
        return Err(UNKNOWN);
    }
    let (gate, structure) = gate_of(world, winch).ok_or(match state {
        OPEN => NO_GATE_TO_OPEN,
        _ => NO_GATE_TO_SHUT,
    })?;
    if structure.fortress != fortress_id {
        return Err(OTHER_FORTRESS);
    }
    if structure.state & STRUCTURE_DESTROYED != 0 {
        return Err(IN_RUINS);
    }
    may(world, uid, holder(world, fortress_id))?;
    if structure.state == state {
        return Ok(None);
    }
    structures::turn(world, gate, state);
    Ok(Some(SiegeDone::GateSet {
        fortress_id,
        place: structure.place,
        state,
    }))
}

/// The barricade is gone, by one with a post in the guild that built it.
pub(super) fn take_down(
    world: &mut World,
    uid: u32,
    barricade: u32,
    fortress_id: u32,
) -> Result<SiegeDone, u16> {
    let structure = world.monster(barricade).and_then(|m| m.structure);
    let structure = structure.filter(|its| its.kind == StructureKind::Barricade);
    let structure = structure.ok_or(NO_BARRICADE)?;
    may(world, uid, Some(structure.guild))?;
    if structure.fortress != fortress_id {
        return Err(UNKNOWN);
    }
    structures::destroy(world, barricade);
    Ok(SiegeDone::BarricadeRemoved {
        place: structure.place,
    })
}

/// Whether the character `uid` is of the guild `owner` and has a post that is up to it.
pub(super) fn may(world: &World, uid: u32, owner: Option<u32>) -> Result<(), u16> {
    let guild = world.guild_of(uid).ok_or(OTHER_GUILD)?;
    if owner != Some(guild) {
        return Err(OTHER_GUILD);
    }
    let post = post_of(world, uid).unwrap_or(0);
    (post & POSTS != 0).then_some(()).ok_or(NO_RIGHT)
}
