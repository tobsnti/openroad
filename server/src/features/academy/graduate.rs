//! Graduating from the academy (0x7475), which its leader may have a member do as well
//! (0x7476).
//!
//! Idea: an academy is there for who joins it as a beginner. When one graduates, the leader
//! and the guardians get honor for what it had left to learn, and the academy points for what
//! it thinks of it ([F OpenVSRO, e404152d5: CTrainingCamp::OnMemberGraduated]).

use packets::agent::academy::{
    AcademyForcedGraduationAck, AcademyForcedGraduationRequest, AcademyGraduateAck,
    AcademyGraduateRequest, AcademyMemberChange, AcademyUpdate, ACADEMY_APPRENTICE,
    ACADEMY_GUARDIAN, ACADEMY_LEADER,
};
use packets::Packet;

use super::codes::*;
use super::roster::{self, academy, academy_mut, academy_of, tell, Member};
use crate::features::progress::api as progress;
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(graduate, Phases::GAME);
    r.handle(have_graduate, Phases::GAME);
}

/// The highest level of a beginner when it joins.
const BEGINNER: u8 = 30;

/// The EXP a beginner gets when it graduates by itself
/// [F OpenVSRO, e404152d5: CTrainingCampManager::OnGraduated].
const REWARD: u32 = 2_000_000;

/// The points of each opinion of an apprentice, from the worst to the best
/// [F OpenVSRO, e404152d5: CGObjPC::OnCampGraduateReq].
const OPINIONS: [i32; 5] = [-3, -1, 1, 3, 5];

/// The points of one that the leader has graduate, whom nobody asks.
const NO_OPINION: i32 = 1;

/// 0x7475. All hear who graduates, before it has its EXP and its answer.
fn graduate(
    world: &mut World,
    session: SessionId,
    request: AcademyGraduateRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let as_beginner = finish(world, uid, request.rating);
    if as_beginner == Ok(true) {
        progress::gain(world, uid, 0, REWARD, 0);
    }
    let answer = AcademyGraduateAck::of(as_beginner.map(drop));
    world.send(session, Packet::AcademyGraduateAck(answer));
    Ok(())
}

/// The character `uid` graduates and thinks `opinion` of its academy, which counts of an
/// apprentice only. Whether it came as a beginner.
fn finish(world: &mut World, uid: u32, opinion: u8) -> Result<bool, u16> {
    let (number, place) = academy_of(world, uid).ok_or(NO_ACADEMY)?;
    let member = &academy(world, number).members[place];
    let level = level_to_graduate(member.role).ok_or(LEADER_OR_NO_OPINION)?;
    if member.who.max_level < level {
        return Err(TOO_LOW_TO_GRADUATE);
    }
    let points = match member.role {
        ACADEMY_APPRENTICE => OPINIONS.get(usize::from(opinion)),
        _ => Some(&0),
    };
    let points = *points.ok_or(LEADER_OR_NO_OPINION)?;
    Ok(goes(world, number, place, points, true))
}

/// 0x7476. The member need not be in the game.
fn have_graduate(
    world: &mut World,
    session: SessionId,
    request: AcademyForcedGraduationRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = AcademyForcedGraduationAck::of(send_off(world, uid, &request.member_name));
    world.send(session, Packet::AcademyForcedGraduationAck(answer));
    Ok(())
}

/// A member has a level more to decide for itself.
fn send_off(world: &mut World, uid: u32, name: &str) -> Result<(), u16> {
    let (number, place) = academy_of(world, uid).ok_or(NO_ACADEMY)?;
    let members = &academy(world, number).members;
    if !members[place].is_leader() {
        return Err(NOT_FOR_THIS_ROLE);
    }
    let target = members.iter().position(|m| m.who.name == name);
    let target = target.ok_or(NO_SUCH_MEMBER)?;
    let level = level_to_graduate(members[target].role).ok_or(LEADER_OR_NO_OPINION)?;
    if members[target].who.max_level <= level {
        return Err(MAY_DECIDE_ITSELF);
    }
    goes(world, number, target, NO_OPINION, false);
    Ok(())
}

/// Whether `member` has had the level to graduate by itself.
pub(super) fn may_graduate(member: &Member) -> bool {
    let level = level_to_graduate(member.role);
    level.is_some_and(|level| member.who.max_level >= level)
}

/// The level a member of `role` must have had to graduate. The leader does not graduate.
fn level_to_graduate(role: u8) -> Option<u8> {
    match role {
        ACADEMY_LEADER => None,
        ACADEMY_GUARDIAN => Some(60),
        _ => Some(40),
    }
}

/// The member at `place` of the academy `number` graduates. If it came as a beginner, the
/// academy gets `points`, and the leader and the guardians honor. Whether it did.
fn goes(world: &mut World, number: u32, place: usize, points: i32, by_itself: bool) -> bool {
    let member_id = academy(world, number).members[place].character;
    let how = AcademyUpdate::Graduated {
        member_id,
        by_itself,
    };
    let member = roster::leave(world, number, place, how);
    if member.role != ACADEMY_APPRENTICE {
        return false;
    }
    let academy = academy_mut(world, number);
    academy.graduates += 1;
    let is_beginner = member.joined_at_level <= BEGINNER;
    if is_beginner {
        academy.rating += points;
        give_honor(world, number, &member);
    }
    is_beginner
}

/// The lower the level of `graduate` was when it came, the more honor the leader gets, and
/// each guardian a tenth of it, cut off.
fn give_honor(world: &mut World, number: u32, graduate: &Member) {
    let honor = u32::from(40 - graduate.joined_at_level);
    let mut changes = Vec::new();
    for member in &mut academy_mut(world, number).members {
        member.honor_points += match member.role {
            ACADEMY_LEADER => honor,
            ACADEMY_GUARDIAN => honor / 10,
            _ => continue,
        };
        let points = member.honor_points;
        let change = AcademyMemberChange::HonorPoints { points };
        changes.push((member.character, change));
    }
    for (member_id, change) in changes {
        tell(world, number, AcademyUpdate::Member { member_id, change });
    }
}
