//! Asking a character into a party, a new one (0x7060) or one's own (0x7062).
//! The checks, their order and their codes are the original's, as far as this
//! server has the states they read [F OpenVSRO, 3fd41c714]. A target that
//! passes them is asked through the 0x3080 popup, and the asker hears nothing
//! before the answer [V capture, peer vSRO].

use packets::agent::ingame::{
    InvitePetition, PartyInviteRequest, PARTY_CREATION_REFUSED, PARTY_JOIN_REFUSED,
    PETITION_EXCHANGE, PETITION_PARTY_CREATION, PETITION_PARTY_INVITATION,
};
use packets::agent::party::{
    PartyCreateResponse, PartyCreationRequest, PartyInviteResponse, PartyJoinResponse,
};
use packets::Packet;

use super::roster::{self, party_of};
use crate::combat::distance;
use crate::question::{self, End, Question};
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(found, Phases::GAME);
    r.handle(invite, Phases::GAME);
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
const CANT_FIND_PARTY: u16 = 0x2C0D;
const CANT_FIND_CREATOR: u16 = 0x2C0E;
const TIMEOUT: u16 = 0x2C10;
const EXISTING_MEMBER: u16 = 0x2C12;
/// The party is full, with shared experience and without.
const FULL_SHARED: u16 = 0x2C13;
const FULL: u16 = 0x2C14;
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
            let petition = petition(PETITION_PARTY_CREATION, uid, request.setup);
            question::ask(world, target, petition, founding_ended)
        })
    };
    if let Err(code) = asked {
        world.send(session, not_founded(code));
    }
    Ok(())
}

/// 0x7062: ask the character `unique_id` into one's own party; a refusal is
/// 0xB062 `{2, code}`. The leader may, and with the setup's flag for it every
/// member. Who may not, is in no party or asks itself gets no answer
/// [F OpenVSRO, 3fd41c714].
fn invite(
    world: &mut World,
    session: SessionId,
    request: PartyInviteRequest,
) -> Result<(), Reason> {
    let (uid, target) = (world.uid(session)?, request.unique_id);
    let (number, place) = party_of(world, uid).ok_or(Reason::NotHandled)?;
    let setup = roster::party(world, number).setup;
    if target == uid || !(place == 0 || setup.anyone_can_invite()) {
        return Err(Reason::NotHandled);
    }
    let free = room(world, number).and_then(|()| free(world, session, uid, target));
    let asked = free.and_then(|()| {
        let petition = petition(PETITION_PARTY_INVITATION, uid, setup.0);
        question::ask(world, target, petition, invitation_ended)
    });
    if let Err(code) = asked {
        world.send(session, not_invited(code));
    }
    Ok(())
}

/// The question of `kind` that the character `asker` asks.
fn petition(kind: u8, asker: u32, setup: u8) -> InvitePetition {
    InvitePetition {
        petition: kind,
        unique_id: asker,
        setup: Some(setup),
        academy_text: None,
    }
}

/// Whether another member fits into the party `number`.
fn room(world: &World, number: u32) -> Result<(), u16> {
    let party = roster::party(world, number);
    match party.is_full() {
        true if party.setup.is_exp_shared() => Err(FULL_SHARED),
        true => Err(FULL),
        false => Ok(()),
    }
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
    let party = |uid| party_of(world, uid).map(|(number, _)| number);
    match party(target) {
        None => {}
        theirs if theirs == party(uid) => return Err(EXISTING_MEMBER),
        Some(_) => return Err(MEMBER_OF_ANOTHER_PARTY),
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
/// founds the party, as the original's server reads it [F OpenVSRO, 3fd41c714].
fn founding_ended(world: &mut World, question: Question, end: End) {
    match answer(world, &question, end) {
        Ok(0) => refuse(world, &question, PARTY_CREATION_REFUSED),
        Ok(_) => {
            let setup = question.petition.setup.unwrap_or_default();
            roster::found(world, question.asker(), question.target, setup);
        }
        Err(code) => refuse(world, &question, code),
    }
}

/// The end of an invitation's question. Only the answer byte 1 is a yes
/// [F OpenVSRO, 3fd41c714]; it leads into the party the asker is in now, if
/// that is not full by then.
fn invitation_ended(world: &mut World, question: Question, end: End) {
    let joined = answer(world, &question, end).and_then(|answer| {
        if answer != 1 {
            return Err(PARTY_JOIN_REFUSED);
        }
        let (number, _) = party_of(world, question.asker()).ok_or(CANT_FIND_PARTY)?;
        room(world, number)?;
        roster::join(world, number, question.target);
        Ok(())
    });
    if let Err(code) = joined {
        refuse(world, &question, code);
    }
}

/// The answer byte that ended `question`, or the code for none: no answer in
/// time is 0x2C10 [V capture, peer vSRO], an asker that left before the answer
/// 0x2C0E, and a refusal carries the client's code [F OpenVSRO, 3fd41c714].
fn answer(world: &World, question: &Question, end: End) -> Result<u8, u16> {
    match end {
        End::Expired => Err(TIMEOUT),
        _ if world.session_of(question.asker()).is_none() => Err(CANT_FIND_CREATOR),
        End::Refusal(code) => Err(code),
        End::Answer(answer) => Ok(answer),
    }
}

/// Tells both why nothing came of `question`: the asker as the answer to its
/// request, the target as 0xB067 [F OpenVSRO, 3fd41c714].
fn refuse(world: &mut World, question: &Question, code: u16) {
    if let Some(session) = world.session_of(question.asker()) {
        let founding = question.petition.petition == PETITION_PARTY_CREATION;
        let refused = if founding { not_founded } else { not_invited };
        world.send(session, refused(code));
    }
    if let Some(session) = world.session_of(question.target) {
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

/// 0xB062 for the asker of an invitation that came to nothing.
fn not_invited(code: u16) -> Packet {
    Packet::PartyInviteResponse(PartyInviteResponse {
        result: 2,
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
