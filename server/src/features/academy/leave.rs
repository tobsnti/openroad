//! Leaving one's academy (0x7474), and throwing a member out (0x7473).

use packets::agent::academy::{
    AcademyExpelAck, AcademyExpelRequest, AcademyLeaveAck, AcademyLeaveRequest, AcademyUpdate,
    ACADEMY_EXPELLED, ACADEMY_GUARDIAN, ACADEMY_LEFT,
};
use packets::Packet;

use super::board;
use super::codes::*;
use super::penalty::{self, Barred, DAY};
use super::roster::{self, academy, academy_of};
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(leave, Phases::GAME);
    r.handle(expel, Phases::GAME);
}

/// 0x7474. All hear who left, before it has its answer.
fn leave(world: &mut World, session: SessionId, _: AcademyLeaveRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = AcademyLeaveAck::of(go(world, uid));
    world.send(session, Packet::AcademyLeaveAck(answer));
    Ok(())
}

/// Who goes waits before it joins another, a guardian longer
/// [F OpenVSRO, e404152d5: CTrainingCamp::OnMemberDeleted].
fn go(world: &mut World, uid: u32) -> Result<(), u16> {
    let (number, place) = academy_of(world, uid).ok_or(NO_ACADEMY)?;
    let member = &academy(world, number).members[place];
    if member.is_leader() {
        return Err(NOT_FOR_THIS_ROLE);
    }
    if member.is_new() {
        return Err(TOO_NEW_TO_LEAVE);
    }
    let days = match member.role {
        ACADEMY_GUARDIAN => 3,
        _ => 1,
    };
    let (member_id, reason) = (member.character, ACADEMY_LEFT);
    let how = AcademyUpdate::Left { member_id, reason };
    roster::leave(world, number, place, how);
    penalty::impose(world, member_id, Barred::Joining, days * DAY);
    Ok(())
}

/// 0x7473. The member need not be in the game.
fn expel(
    world: &mut World,
    session: SessionId,
    request: AcademyExpelRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = AcademyExpelAck::of(throw_out(world, uid, &request.member_name));
    world.send(session, Packet::AcademyExpelAck(answer));
    Ok(())
}

/// The member may join another at once. The leader waits before it asks somebody in, unless
/// it was a guardian [F OpenVSRO, e404152d5: CTrainingCampManager::OnMemberLeft].
fn throw_out(world: &mut World, uid: u32, name: &str) -> Result<(), u16> {
    let (number, place) = academy_of(world, uid).ok_or(NO_ACADEMY)?;
    let members = &academy(world, number).members;
    let leader = &members[place];
    if !leader.is_leader() {
        return Err(NOT_FOR_THIS_ROLE);
    }
    let target = members.iter().position(|m| m.who.name == name);
    let target = target.ok_or(NO_SUCH_MEMBER)?;
    if target == place {
        return Err(NOT_FOR_THIS_ROLE);
    }
    if members[target].is_new() {
        return Err(TOO_NEW_TO_EXPEL);
    }
    if board::entry_of(world, number).is_some() {
        return Err(ENTRY_IS_UP);
    }
    let leader = leader.character;
    let (member_id, reason) = (members[target].character, ACADEMY_EXPELLED);
    let how = AcademyUpdate::Left { member_id, reason };
    if roster::leave(world, number, target, how).role != ACADEMY_GUARDIAN {
        penalty::impose(world, leader, Barred::Inviting, DAY);
    }
    Ok(())
}
