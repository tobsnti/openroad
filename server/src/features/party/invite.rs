//! Asking a character into a party. The checks, their order and their codes
//! are the original's, as far as this server has the states they read
//! [F OpenVSRO, 3fd41c714]. A target that passes them is asked through the
//! 0x3080 popup, and the asker hears nothing before the answer
//! [V capture, peer vSRO].

use packets::agent::ingame::{
    InvitePetition, PARTY_CREATION_REFUSED, PETITION_EXCHANGE, PETITION_PARTY_CREATION,
};
use packets::agent::party::{PartyCreateResponse, PartyCreationRequest, PartyJoinResponse};
use packets::Packet;

use super::roster::{self, party_of};
use crate::combat::distance;
use crate::question::{self, End, Question};
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(found, Phases::GAME);
}

/// The lowest level that founds a party [F OpenVSRO, 3fd41c714].
const MIN_LEVEL: u8 = 5;
/// How far the target may stand [F OpenVSRO, 3fd41c714].
const REACH: f32 = 600.0;

// The codes of `{2, code}` [F OpenVSRO, 3fd41c714]; most are named after the
// client's text keys for them.
/// The uid is not one the client was shown.
const UNKNOWN_TARGET: u16 = 0;
/// The uid is not a player's.
const INVALID_TARGET: u16 = 3;
const TOO_FAR: u16 = 4;
/// The target trades.
const BUSY: u16 = 0x2C06;
/// The asker's state does not allow it; the client shows no text.
const NOT_NOW: u16 = 0x2C09;
const TOO_LOW_CREATOR_LEVEL: u16 = 0x2C0A;
const CANT_FIND_CREATOR: u16 = 0x2C0E;
const TIMEOUT: u16 = 0x2C10;
const MEMBER_OF_ANOTHER_PARTY: u16 = 0x2C18;
/// The target asks or is asked into a party already.
const ALREADY_ASKED: u16 = 0x2C1F;

/// 0x7060: found a party with the character `unique_id`; a refusal is 0xB060
/// `{2, code}`. Who is in a party, or asks or is asked about a party or a
/// trade, gets no answer, as the original's message filter drops the request;
/// neither does a request for oneself.
fn found(
    world: &mut World,
    session: SessionId,
    request: PartyCreationRequest,
) -> Result<(), Reason> {
    let (uid, target) = (world.uid(session)?, request.unique_id);
    if party_of(world, uid).is_some() || asked_about(world, uid).is_some() {
        return Err(Reason::NotHandled);
    }
    let me = world
        .player(uid)
        .expect("a character in the game has a player");
    let asked = if me.dead {
        Err(NOT_NOW)
    } else if me.character.level < MIN_LEVEL {
        Err(TOO_LOW_CREATOR_LEVEL)
    } else if target == uid {
        return Err(Reason::NotHandled);
    } else {
        free(world, session, uid, target).and_then(|()| {
            let petition = InvitePetition {
                petition: PETITION_PARTY_CREATION,
                unique_id: uid,
                setup: Some(request.setup),
                academy_text: None,
            };
            question::ask(world, target, petition, founding_ended)
        })
    };
    if let Err(code) = asked {
        world.send(session, not_founded(code));
    }
    Ok(())
}

/// Whether `target` may be asked into a party by the character `uid`, or why
/// not: the client was not shown it, it is no player in the game, it stands
/// too far, it is in a party, or it asks or is asked about a party or a trade.
/// A dead one may be asked.
fn free(world: &World, session: SessionId, uid: u32, target: u32) -> Result<(), u16> {
    if !world.knows(session, target) {
        return Err(UNKNOWN_TARGET);
    }
    let (Some(me), Some(other)) = (world.player(uid), world.player(target)) else {
        return Err(INVALID_TARGET);
    };
    if world.session_of(target).is_none() {
        return Err(INVALID_TARGET);
    }
    if distance(me.character.position, other.character.position) > REACH {
        return Err(TOO_FAR);
    }
    if party_of(world, target).is_some() {
        return Err(MEMBER_OF_ANOTHER_PARTY);
    }
    match asked_about(world, target) {
        Some(PETITION_EXCHANGE) => Err(BUSY),
        Some(_) => Err(ALREADY_ASKED),
        None => Ok(()),
    }
}

/// The kind of the question about a party or a trade that keeps the character
/// `uid` busy, if one does.
fn asked_about(world: &World, uid: u32) -> Option<u8> {
    question::busy_with(world, uid)
        .map(|q| &q.petition)
        .find(|p| p.is_party() || p.petition == PETITION_EXCHANGE)
        .map(|p| p.petition)
}

/// The end of a founding's question. Any answer byte but 0 is a yes and
/// founds the party, as the original's server reads it [F OpenVSRO, 3fd41c714];
/// otherwise the asker hears why as 0xB060 and the target as 0xB067,
/// `{2, code}` [F OpenVSRO, 3fd41c714]: a no `{1, 0}` is 0x2C0C, a refusal
/// carries the client's code, no answer in time is 0x2C10
/// [V capture, peer vSRO]. If the asker left before the answer, the target
/// hears 0x2C0E.
fn founding_ended(world: &mut World, question: Question, end: End) {
    let (asker, target) = (question.asker(), question.target);
    let asker_session = world.session_of(asker);
    let code = match end {
        End::Expired => TIMEOUT,
        _ if asker_session.is_none() => CANT_FIND_CREATOR,
        End::Refusal(code) => code,
        End::Answer(0) => PARTY_CREATION_REFUSED,
        End::Answer(_) => {
            let setup = question.petition.setup.unwrap_or_default();
            return roster::found(world, asker, target, setup);
        }
    };
    if let Some(session) = asker_session {
        world.send(session, not_founded(code));
    }
    if let Some(session) = world.session_of(target) {
        world.send(session, not_joined(code));
    }
}

/// 0xB060 for the asker of a founding that came to nothing.
fn not_founded(code: u16) -> Packet {
    Packet::PartyCreateResponse(PartyCreateResponse {
        result: 2,
        leader_join_id: None,
        error_code: Some(code),
    })
}

/// 0xB067 for the character asked.
fn not_joined(code: u16) -> Packet {
    Packet::PartyJoinResponse(PartyJoinResponse {
        result: 2,
        own_join_id: None,
        error_code: Some(code),
    })
}
