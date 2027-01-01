//! The way out of a copy of a world, at the NPC for it (0x751D): the character goes back to where
//! it came in from. What keeps it is looked for in the original's order, with its codes
//! [F OpenVSRO, e404152d5].

use packets::agent::world_exit::{WorldExitRequest, WorldExitResponse};
use packets::Packet;

use super::teleport::{start, HAS_TRANSPORT};
use crate::placed::WORLD_EXIT;
use crate::registrar::{Phases, Registrar};
use crate::store::Position;
use crate::talk::counter;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(leave, Phases::GAME);
}

const NOT_POSSIBLE: u16 = 2;
const NO_NPC: u16 = 3;

/// The highest `occupation` with which a character still goes: somebody asks it for a trade.
const ASKED_FOR_A_TRADE: u8 = 1;

fn leave(world: &mut World, session: SessionId, request: WorldExitRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = match way_out(world, uid, request.npc_unique_id) {
        Ok(place) => {
            start(world, uid, place);
            WorldExitResponse::Goes
        }
        Err(code) => WorldExitResponse::Refused { code },
    };
    world.send(session, Packet::WorldExitResponse(answer));
    Ok(())
}

/// The dead do not come this far: the filter of the requests keeps theirs.
fn way_out(world: &World, uid: u32, npc: u32) -> Result<Position, u16> {
    counter(world, uid, npc, WORLD_EXIT).map_err(|_| NO_NPC)?;
    let player = world.player(uid).ok_or(NO_NPC)?;
    let obstacles = [
        (world.must_walk(uid), NOT_POSSIBLE),
        (world.cargo(uid).is_some(), HAS_TRANSPORT),
        (world.occupation(uid) > ASKED_FOR_A_TRADE, NOT_POSSIBLE),
    ];
    match obstacles.iter().find(|(there, _)| *there) {
        Some((_, code)) => Err(*code),
        None => Ok(player.character.lasting_place()),
    }
}
