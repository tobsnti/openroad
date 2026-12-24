//! What a client asks for with 0x704F: that its character sits down or gets up,
//! that it walks or runs [F OpenVSRO, e404152d5].
//!
//! Idea: what the character is at belongs to the movement ([`Motion`]). The
//! request is a feature of its own because it has to know of a fight, which
//! itself uses the movement: nothing happens in the middle of a cast, and who
//! sits down gives up its attack.

#[cfg(test)]
mod tests;

use packets::agent::ingame::{
    CharacterActionRequest, CHARACTER_ACTION_RUN, CHARACTER_ACTION_SIT_STAND, CHARACTER_ACTION_WALK,
};

use crate::features::combat::api::{break_off, casts};
use crate::features::movement::api::{change_gait, motion, rise, sit, Motion};
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(request, Phases::GAME);
}

/// [`CharacterActionRequest::action`]: get up. The original takes it, but no
/// capture has it.
const STAND: u8 = 0;

/// 0x704F. It has no answer of its own: whoever sees the character, its own
/// client too, is told what changes. The original also takes action 12, which
/// sets a state whose meaning is [U].
fn request(
    world: &mut World,
    session: SessionId,
    request: CharacterActionRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    match (request.action, motion(world, uid)) {
        (_, Motion::Changes) => {}
        _ if casts(world, uid) => {}
        (CHARACTER_ACTION_SIT_STAND | STAND, Motion::Sits) => rise(world, uid),
        (CHARACTER_ACTION_SIT_STAND, _) => {
            break_off(world, uid);
            sit(world, uid);
        }
        (CHARACTER_ACTION_WALK, Motion::Sits | Motion::Walks) => {}
        (CHARACTER_ACTION_RUN, Motion::Sits | Motion::Runs) => {}
        (CHARACTER_ACTION_WALK, _) => change_gait(world, uid, true),
        (CHARACTER_ACTION_RUN, _) => change_gait(world, uid, false),
        (STAND, _) => {}
        _ => return Err(Reason::NotHandled),
    }
    Ok(())
}
