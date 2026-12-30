//! Asking a character into one's guild (0x70F3) through the 0x3080 popup. The
//! checks, their order and their codes are the original's, as far as this server
//! has the states they read [F OpenVSRO, 3fd41c714]. After a yes the guild hears
//! of its new member, and the asker nothing of its own.

use packets::agent::guild::{GuildInviteAck, GuildJoinAck};
use packets::agent::ingame::{GuildInviteRequest, InvitePetition, PETITION_GUILD};
use packets::Packet;

use super::codes::*;
use super::roster::{self, guild, guild_of, player};
use super::{penalty, presence};
use crate::outfit::in_suit;
use crate::question::{self, End, Question};
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(invite, Phases::GAME);
}

/// 0x70F3: ask the character `unique_id` into one's guild, which takes the right
/// for it; a refusal is 0xB0F3 `{2, code}`. Who has no guild or asks itself gets
/// no answer.
fn invite(
    world: &mut World,
    session: SessionId,
    request: GuildInviteRequest,
) -> Result<(), Reason> {
    let (uid, target) = (world.uid(session)?, request.unique_id);
    let (number, place) = guild_of(world, uid).ok_or(Reason::NotHandled)?;
    let asked = if !guild(world, number).rights(place).can_invite() {
        Err(PERMISSION_DENIED)
    } else if target == uid {
        return Err(Reason::NotHandled);
    } else {
        ask(world, number, uid, target)
    };
    if let Err(code) = asked {
        world.send(session, not_invited(code));
    }
    Ok(())
}

fn ask(world: &mut World, number: u32, uid: u32, target: u32) -> Result<(), u16> {
    guild(world, number).room()?;
    if world.guild_in_war(number) {
        return Err(CANT_INVITE_IN_SIEGE);
    }
    let other = question::within_reach(world, uid, target)?;
    if world.occupation(target) != 0 {
        return Err(TARGET_BUSY);
    }
    if other.dead {
        return Err(INVALID_TARGET);
    }
    may_join(world, number, target)?;
    let petition = InvitePetition::new(PETITION_GUILD, uid);
    question::ask(world, target, petition, answered)
}

/// Whether the character `uid` may join the guild `number`, or why not: it left
/// one less than three days ago, it is in one, or it wears the suit of a job.
fn may_join(world: &World, number: u32, uid: u32) -> Result<(), u16> {
    if penalty::left(world, uid).is_some() {
        return Err(PENALTY);
    }
    match guild_of(world, uid) {
        None if in_suit(&player(world, uid).character) => Err(TARGET_IN_SUIT),
        None => Ok(()),
        Some((theirs, _)) if theirs == number => Err(EXISTING_MEMBER),
        Some(_) => Err(MEMBER_OF_ANOTHER_GUILD),
    }
}

/// The end of the question. Only the answer byte 1 is a yes. The client's no is
/// its code, 0x4C16.
fn answered(world: &mut World, question: Question, end: End) {
    let joined = match end {
        End::Answer(1) => join(world, &question),
        End::Answer(_) => Err(JOIN_GUILD_REFUSED),
        End::Refusal(code) => Err(code),
        End::Expired => Err(TIMEOUT),
    };
    if let Err(code) = joined {
        refuse(world, &question, code);
    }
}

/// The yes leads into the guild the asker is in now. What was checked before the
/// question may be otherwise by then: the guild is full, or the target founded
/// one.
fn join(world: &mut World, question: &Question) -> Result<(), u16> {
    let (asker, target) = (question.asker(), question.target);
    world.session_of(asker).ok_or(CANT_FIND_INVITER)?;
    let (number, _) = guild_of(world, asker).ok_or(NO_GUILD)?;
    guild(world, number).room()?;
    may_join(world, number, target)?;
    roster::join(world, number, target);
    presence::enters(world, target);
    Ok(())
}

/// Tells both why nothing came of `question`.
fn refuse(world: &mut World, question: &Question, code: u16) {
    if let Some(session) = world.session_of(question.asker()) {
        world.send(session, not_invited(code));
    }
    if let Some(session) = world.session_of(question.target) {
        let refused = GuildJoinAck {
            result: 2,
            data: None,
            error_code: Some(code),
        };
        world.send(session, Packet::GuildJoinAck(refused));
    }
}

fn not_invited(code: u16) -> Packet {
    Packet::GuildInviteAck(GuildInviteAck::of(Err(code)))
}
