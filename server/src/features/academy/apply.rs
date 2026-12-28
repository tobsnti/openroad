//! Applying for an entry on the board (0x747E). The leader of its academy is asked and has
//! 15 s to answer (0x347F). Who applied hears with 0xB47E how it ended, the leader only that
//! it came to a member or failed. The checks, their order and their codes are the original's
//! [F OpenVSRO, e404152d5: CTrainingCampManager::OnApplyToRecruit, ProcessMentorJob].
//!
//! Idea: an entry takes one application at a time, and a character has one at a time. Until
//! the answer the academy may fill up and the entry may go, so a yes is checked once more.

use std::collections::BTreeMap;

use packets::agent::academy_match::{
    AcademyMatchJoinAck, AcademyMatchJoinNotify, AcademyMatchJoinRequest, AcademyMatchJoinResponse,
};
use packets::Packet;

use super::board;
use super::codes::*;
use super::invite::{may_join, MAX_LEVEL};
use super::penalty::{self, Barred};
use super::roster::{self, academy, academy_of, in_the_game, player, role_at};
use crate::registrar::{Phases, Registrar};
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Applications>();
    r.handle(apply, Phases::GAME);
    r.handle(answer, Phases::GAME);
    r.timer(Stage::Timers, tend);
}

/// The leader's time to answer.
const ANSWER_STEPS: u64 = 15 * STEPS_PER_SECOND;

// How an application ended, as 0xB47E `{1, answer}` says it.
const DECLINED: u8 = 0;
const ACCEPTED: u8 = 1;
const UNANSWERED: u8 = 2;

/// The open applications by the number of the entry.
#[derive(Default)]
struct Applications {
    /// How many there have been: the number of the last.
    last: u32,
    open: BTreeMap<u32, Application>,
}

struct Application {
    number: u32,
    /// The unique ids of who applies and of the leader asked.
    applicant: u32,
    leader: u32,
    /// The step its time is up.
    due: u64,
}

/// 0x747E: apply for the entry `number`. The leader is sent the question, and who may not
/// apply 0xB47E `{2, code}`.
fn apply(
    world: &mut World,
    session: SessionId,
    request: AcademyMatchJoinRequest,
) -> Result<(), Reason> {
    let (uid, entry) = (world.uid(session)?, request.number);
    let account = world.jid(uid).ok_or(Reason::NotHandled)?;
    let (leader, to) = match leader_to_ask(world, uid, entry) {
        Ok(leader) => leader,
        Err(code) => {
            tell(world, uid, Err(code));
            return Ok(());
        }
    };
    let due = world.steps() + ANSWER_STEPS;
    let applications = world.state_mut::<Applications>();
    applications.last += 1;
    let number = applications.last;
    let application = Application {
        number,
        applicant: uid,
        leader,
        due,
    };
    applications.open.insert(entry, application);
    let applicant = &player(world, uid).character;
    let question = AcademyMatchJoinNotify {
        request_id: number,
        join_id: account,
        number: entry,
        applicant_id: account,
        level: applicant.level,
        highest_level: applicant.max_level,
        ref_id: applicant.ref_id,
        name: applicant.name.clone(),
    };
    world.send(to, Packet::AcademyMatchJoinNotify(question));
    Ok(())
}

/// The leader of the academy of the entry `number`, by its unique id and its session, if the
/// character `uid` may apply for it, or why not. What the level makes of the character is
/// looked at as when it joins, with its level now; the original takes the highest one.
fn leader_to_ask(world: &World, uid: u32, number: u32) -> Result<(u32, SessionId), u16> {
    if penalty::left(world, uid, Barred::Joining).is_some() {
        return Err(LEFT_LATELY);
    }
    if academy_of(world, uid).is_some() {
        return Err(IN_ANOTHER_ACADEMY);
    }
    let entry = board::entry(world, number).ok_or(NO_ENTRY)?;
    let level = player(world, uid).character.level;
    if level > MAX_LEVEL {
        return Err(INVALID_TARGET);
    }
    let academy = academy(world, entry.academy);
    academy.room_for(role_at(level))?;
    if !entry.looks_for(role_at(level)) {
        return Err(OTHERS_SOUGHT);
    }
    let open = &world.state::<Applications>().open;
    if open.contains_key(&number) {
        return Err(ENTRY_IS_ASKED);
    }
    let leader = in_the_game(world, academy.leader().character);
    let (leader, player) = leader.ok_or(CANT_FIND_LEADER)?;
    if open
        .values()
        .any(|application| application.applicant == uid)
    {
        return Err(APPLIES_ALREADY);
    }
    Ok((leader, player.session))
}

/// 0x347F: the leader's answer, of which only 1 is a yes. An answer to no question of its is
/// dropped.
fn answer(
    world: &mut World,
    session: SessionId,
    response: AcademyMatchJoinResponse,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let open = &mut world.state_mut::<Applications>().open;
    let asked = |_: &u32, a: &mut Application| a.leader == uid && a.number == response.request_id;
    let application = open.extract_if(.., asked).next();
    let (entry, Application { applicant, .. }) = application.ok_or(Reason::NotHandled)?;
    if response.accept != 1 {
        tell(world, applicant, Ok(DECLINED));
        return Ok(());
    }
    let joined = join(world, entry, applicant);
    for uid in [applicant, uid] {
        tell(world, uid, joined.map(|_| ACCEPTED));
    }
    if let Ok(academy) = joined {
        board::take_off_if_full(world, academy);
    }
    Ok(())
}

/// The character `uid` comes into the academy of the entry `number`, if both are still there and
/// it may; the academy's number.
fn join(world: &mut World, number: u32, uid: u32) -> Result<u32, u16> {
    world.session_of(uid).ok_or(CANT_FIND_APPLICANT)?;
    let into = board::entry(world, number).ok_or(NO_ENTRY)?.academy;
    let role = role_at(player(world, uid).character.level);
    academy(world, into).room_for(role)?;
    may_join(world, into, uid)?;
    roster::join(world, into, uid);
    Ok(into)
}

/// Ends the applications whose time is up.
fn tend(world: &mut World) {
    let now = world.steps();
    let open = &mut world.state_mut::<Applications>().open;
    let late = open.extract_if(.., |_, application| application.due <= now);
    let late: Vec<u32> = late.map(|(_, late)| late.applicant).collect();
    for applicant in late {
        tell(world, applicant, Ok(UNANSWERED));
    }
}

/// 0xB47E to the character `uid`, if it is in the game: how the application ended, or the code
/// why nobody came to an academy.
fn tell(world: &mut World, uid: u32, end: Result<u8, u16>) {
    let Some(session) = world.session_of(uid) else {
        return;
    };
    let ended = AcademyMatchJoinAck {
        result: if end.is_ok() { 1 } else { 2 },
        answer: end.ok(),
        error_code: end.err(),
    };
    world.send(session, Packet::AcademyMatchJoinAck(ended));
}
