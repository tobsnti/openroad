//! Asking a character into one's academy (0x7472) through the 0x3080 popup.

use packets::agent::academy::{AcademyEntry, AcademyInviteAck, AcademyUpdate};
use packets::agent::ingame::{AcademyInviteRequest, InvitePetition, PETITION_ACADEMY};
use packets::Packet;

use super::codes::*;
use super::penalty::{self, Barred};
use super::roster::{self, academy, academy_of, player, role_at};
use crate::question::{self, End, Question};
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(invite, Phases::GAME);
}

/// The highest level of a member that joins.
pub(super) const MAX_LEVEL: u8 = 59;

/// 0x7472: the leader asks the character `unique_id`. A refusal is 0xB472 `{2, code}`.
fn invite(
    world: &mut World,
    session: SessionId,
    request: AcademyInviteRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    if let Err(code) = ask(world, uid, request.unique_id) {
        world.send(session, not_invited(code));
    }
    Ok(())
}

fn ask(world: &mut World, uid: u32, target: u32) -> Result<(), u16> {
    let (number, place) = academy_of(world, uid).ok_or(INVALID_TARGET)?;
    let academy = academy(world, number);
    let leader = &academy.members[place];
    if !leader.is_leader() {
        return Err(NOT_FOR_THIS_ROLE);
    }
    if target == uid {
        return Err(INVALID_TARGET);
    }
    if penalty::left(world, uid, Barred::Inviting).is_some() {
        return Err(EXPELLED_LATELY);
    }
    let other = question::within_reach(world, uid, target)?;
    if other.character.level > MAX_LEVEL {
        return Err(INVALID_TARGET);
    }
    academy.room_for(role_at(other.character.level))?;
    if world.occupation(target) != 0 {
        return Err(TARGET_BUSY);
    }
    if other.dead {
        return Err(INVALID_TARGET);
    }
    may_join(world, number, target)?;
    let petition = InvitePetition {
        petition: PETITION_ACADEMY,
        unique_id: uid,
        setup: None,
        academy_text: Some(leader.who.name.clone()),
    };
    question::ask(world, target, petition, answered)
}

/// Whether the character `uid` may join the academy `number`, or why not: it left one
/// lately, or it is in one.
pub(super) fn may_join(world: &World, number: u32, uid: u32) -> Result<(), u16> {
    if penalty::left(world, uid, Barred::Joining).is_some() {
        return Err(LEFT_LATELY);
    }
    match academy_of(world, uid) {
        None => Ok(()),
        Some((theirs, _)) if theirs == number => Err(MEMBER_ALREADY),
        Some(_) => Err(IN_ANOTHER_ACADEMY),
    }
}

/// The end of the question [F OpenVSRO, e404152d5: CTrainingCampManager::OnWaitResponse].
/// Only the answer byte 1 is a yes.
fn answered(world: &mut World, question: Question, end: End) {
    let joined = match end {
        End::Answer(1) => join(world, &question),
        End::Answer(_) | End::Refusal(_) => Err(INVITE_REFUSED),
        End::Expired => Err(TIMEOUT),
    };
    if let Err(code) = joined {
        refuse(world, &question, code);
    }
}

/// The yes leads into the academy the asker leads now. What was checked before the question
/// may be otherwise by then: the academy is full, or the target rose above the level of an
/// apprentice.
fn join(world: &mut World, question: &Question) -> Result<(), u16> {
    let (asker, target) = (question.asker(), question.target);
    world.session_of(asker).ok_or(CANT_FIND_LEADER)?;
    let (number, _) = academy_of(world, asker).ok_or(NO_ACADEMY)?;
    let role = role_at(player(world, target).character.level);
    academy(world, number).room_for(role)?;
    may_join(world, number, target)?;
    roster::join(world, number, target);
    Ok(())
}

/// Tells both why nothing came of `question`
/// [F OpenVSRO, e404152d5: CTrainingCampManager::SendJoinFailed].
fn refuse(world: &mut World, question: &Question, code: u16) {
    if let Some(session) = world.session_of(question.asker()) {
        world.send(session, not_invited(code));
    }
    if let Some(session) = world.session_of(question.target) {
        let entry = AcademyEntry {
            result: 2,
            academy: None,
            error_code: Some(code),
        };
        let refused = AcademyUpdate::Entered { entry };
        world.send(session, Packet::AcademyUpdate(refused));
    }
}

fn not_invited(code: u16) -> Packet {
    Packet::AcademyInviteAck(AcademyInviteAck::of(Err(code)))
}
