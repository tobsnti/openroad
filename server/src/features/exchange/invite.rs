//! Asking a character to trade, and what comes of its answer. The checks,
//! their order and their codes are the original's, as far as this server has
//! the states they read [F OpenVSRO, 3fd41c714].

use packets::agent::exchange::{ExchangeExitResponse, ExchangeStarted};
use packets::agent::ingame::{
    ExchangeInviteRequest, ExchangeInviteResponse, InvitePetition, PETITION_EXCHANGE,
};
use packets::Packet;

use super::state::Trades;
use super::{asked, call_off, end, tell, CALLED_OFF};
use crate::features::combat::api::break_off;
use crate::question::{self, End, Question};
use crate::registrar::{Phases, Registrar};
use crate::walk::in_world;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(invite, Phases::GAME);
}

/// Two characters this far apart, height included, do not trade
/// [F OpenVSRO, 3fd41c714].
const TOO_FAR_AT: f32 = 320.0;

// The codes of a refused request, `{2, code}` [F OpenVSRO, 3fd41c714].
const INVALID_TARGET: u16 = 3;
/// Also ends a trade whose traders are too far apart at the yes.
const TOO_FAR: u16 = 4;
/// The asker asks or is asked into a party.
const NOT_NOW: u16 = 0x181D;
const BUSY: u16 = 0x181E;

// How a question ends that opens no trade.
const TIMEOUT: u16 = 0x1826;
const DECLINED: u16 = 0x1828;

/// 0x7081: asks the character `unique_id` to trade. The asker hears nothing
/// before the answer, and nothing at all when it asks the same one again
/// [V capture, peer vSRO]; asking another one calls the first off.
fn invite(
    world: &mut World,
    session: SessionId,
    request: ExchangeInviteRequest,
) -> Result<(), Reason> {
    let (uid, target) = (world.uid(session)?, request.unique_id);
    break_off(world, uid);
    let earlier = asked(world, uid).map(|q| (q.asker(), q.target));
    let refusal = if target == uid || world.session_of(target).is_none() {
        Some(INVALID_TARGET)
    } else if asked_into_party(world, uid) {
        Some(NOT_NOW)
    } else if earlier == Some((uid, target)) {
        return Err(Reason::NotHandled);
    } else {
        if end(world, uid, CALLED_OFF) {
            let left = ExchangeExitResponse {
                result: 1,
                error_code: None,
            };
            world.send(session, Packet::ExchangeExitResponse(left));
        }
        ask(world, uid, target).err()
    };
    if let Some(error) = refusal {
        let refused = ExchangeInviteResponse::Refused { error };
        world.send(session, Packet::ExchangeInviteResponse(refused));
    }
    Ok(())
}

fn ask(world: &mut World, uid: u32, target: u32) -> Result<(), u16> {
    if too_far(world, uid, target) {
        return Err(TOO_FAR);
    }
    let dead = world.player(target).is_some_and(|player| player.dead);
    if dead || asked_into_party(world, target) || world.occupation(target) != 0 {
        return Err(BUSY);
    }
    let petition = InvitePetition {
        petition: PETITION_EXCHANGE,
        unique_id: uid,
        setup: None,
        academy_text: None,
    };
    question::ask(world, target, petition, answered)
}

fn asked_into_party(world: &World, uid: u32) -> bool {
    question::busy_with(world, uid).any(|q| q.petition.is_party())
}

fn too_far(world: &World, a: u32, b: u32) -> bool {
    let place = |uid| world.player(uid).map(|p| in_world(p.character.position));
    let (Some(a), Some(b)) = (place(a), place(b)) else {
        return true;
    };
    (b.x - a.x).hypot(b.y - a.y).hypot(b.z - a.z) >= TOO_FAR_AT
}

/// The end of the question. Only the answer 1 is a yes, and it opens the
/// window: the asker's with 0xB081, the other's with 0x3085.
fn answered(world: &mut World, question: Question, end: End) {
    let (asker, target) = (question.asker(), question.target);
    let code = match end {
        End::Answer(1) if !too_far(world, asker, target) => return open(world, asker, target),
        End::Answer(1) => TOO_FAR,
        End::Answer(_) => DECLINED,
        End::Refusal(code) => code,
        End::Expired => TIMEOUT,
    };
    call_off(world, [asker, target], code);
}

fn open(world: &mut World, asker: u32, target: u32) {
    break_off(world, asker);
    break_off(world, target);
    world.state_mut::<Trades>().open(asker, target);
    let accepted = ExchangeInviteResponse::Accepted { unique_id: target };
    tell(world, asker, Packet::ExchangeInviteResponse(accepted));
    let started = ExchangeStarted {
        partner_unique_id: asker,
    };
    tell(world, target, Packet::ExchangeStarted(started));
}
