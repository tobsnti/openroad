//! Applying for an entry on the board (0x706D). The entry's leader is asked and
//! has 15 s to answer (0x306E), and 0xB06D says how it ended. The checks, their
//! order and their codes are the original's, as far as this server has the
//! states they read [F OpenVSRO, 3fd41c714].
//!
//! Idea: who applies is as busy as who is asked into a party ([`super::asked`])
//! and so comes into no other one meanwhile. The leader stays free. Therefore a
//! yes is checked once more: the entry may be gone by then, or its party full.

use std::collections::BTreeMap;

use packets::agent::party::{
    PartyMatchJoinAck, PartyMatchJoinNotify, PartyMatchJoinRequest, PartyMatchJoinResponse,
    PartyMemberMask,
};
use packets::Packet;

use super::codes::*;
use super::roster::{self, party_of};
use super::{asked, board};
use crate::outfit::worn_suit;
use crate::registrar::{Phases, Registrar};
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Applications>();
    r.handle(apply, Phases::GAME);
    r.handle(answer, Phases::GAME);
    r.timer(Stage::Timers, tend);
}

/// The leader's time to answer [F OpenVSRO, 3fd41c714].
const ANSWER_STEPS: u64 = 15 * STEPS_PER_SECOND;

// How an application ended, as 0x306E and 0xB06D `{1, result}` say it
// [F OpenVSRO, 3fd41c714].
const DECLINED: u16 = 0;
const ACCEPTED: u16 = 1;
const UNANSWERED: u16 = 2;

/// The open applications by their numbers.
#[derive(Default)]
struct Applications {
    last: u32,
    open: BTreeMap<u32, Application>,
}

#[derive(Clone, Copy)]
struct Application {
    /// The number of the entry.
    entry: u32,
    /// The unique ids of who applies and of the leader asked.
    applicant: u32,
    leader: u32,
    /// The step its time is up.
    due: u64,
}

/// Whether the character `uid` applies for an entry.
pub(super) fn applies(world: &World, uid: u32) -> bool {
    let mut open = world.state::<Applications>().open.values();
    open.any(|application| application.applicant == uid)
}

/// 0x706D: apply for the entry `number`. The leader is sent the question, and
/// who may not apply 0xB06D `{2, code}`.
fn apply(
    world: &mut World,
    session: SessionId,
    request: PartyMatchJoinRequest,
) -> Result<(), Reason> {
    let (uid, entry) = (world.uid(session)?, request.number);
    let (leader, to) = match leader_to_ask(world, uid, entry) {
        Ok(leader) => leader,
        Err(code) => {
            world.send(session, ended(Err(code)));
            return Ok(());
        }
    };
    let coming = roster::coming(world, uid);
    let (_, mut applicant) = coming.expect("a character in the game has a session");
    if applicant.job.is_some() {
        // In the suit of a job it does not name its guild before it is a member
        // [F OpenVSRO, e404152d5].
        applicant.guild.clear();
    }
    let applicant = applicant.record(PartyMemberMask::ALL);
    let application = Application {
        entry,
        applicant: uid,
        leader,
        due: world.steps() + ANSWER_STEPS,
    };
    let applications = world.state_mut::<Applications>();
    applications.last += 1;
    let question = PartyMatchJoinNotify {
        request_id: applications.last,
        join_id: applicant.member_id.unwrap_or(0),
        match_number: entry,
        mastery_primary: applicant.mastery_primary.unwrap_or(0),
        mastery_secondary: applicant.mastery_secondary.unwrap_or(0),
        job: applicant.flag.unwrap_or(0),
        applicant,
    };
    applications.open.insert(applications.last, application);
    world.send(to, Packet::PartyMatchJoinNotify(question));
    Ok(())
}

/// The leader of the entry `number`, by its unique id and its session, if the
/// character `uid` may apply for it, or why not.
fn leader_to_ask(world: &World, uid: u32, number: u32) -> Result<(u32, SessionId), u16> {
    if party_of(world, uid).is_some() {
        return Err(EXISTING_MEMBER);
    }
    if asked(world, uid) {
        return Err(ALREADY_ASKED);
    }
    if board::entry_of(world, uid).is_some() {
        return Err(HAS_ENTRY);
    }
    if world.occupation(uid) != 0 {
        return Err(BUSY);
    }
    let entry = board::entry(world, number).ok_or(CANT_FIND_ENTRY)?;
    entry.room(world)?;
    let player = world.player(uid);
    let c = &player
        .expect("a character in the game has a player")
        .character;
    if !board::fits(entry.purpose, worn_suit(world.refdata(), c)) {
        return Err(WRONG_JOB);
    }
    if !(entry.level_min..=entry.level_max).contains(&c.level) {
        return Err(OUT_OF_LEVEL);
    }
    let mut open = world.state::<Applications>().open.values();
    if open.any(|application| application.entry == number) {
        return Err(ALREADY_ASKED);
    }
    let (leader, _) = entry.leader(world).ok_or(CANT_FIND_ENTRY)?;
    let mut players = world.players();
    let leader = players.find(|(_, player)| player.character.id == leader.character);
    let (uid, player) = leader.ok_or(CANT_FIND_CREATOR)?;
    Ok((uid, player.session))
}

/// 0x306E: the leader's answer. Its client sends [`UNANSWERED`] itself when the
/// player lets the question pass. An answer to no question of its is dropped.
///
/// Both hear of a yes and of what keeps the applicant from the party after it.
/// Any other end is told to the applicant alone [F OpenVSRO, e404152d5].
fn answer(
    world: &mut World,
    session: SessionId,
    response: PartyMatchJoinResponse,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let open = &mut world.state_mut::<Applications>().open;
    let application = open.get(&response.request_id).filter(|a| a.leader == uid);
    let application = *application.ok_or(Reason::NotHandled)?;
    let end = u16::from(response.accept);
    if ![DECLINED, ACCEPTED, UNANSWERED].contains(&end) {
        return Err(Reason::NotHandled);
    }
    open.remove(&response.request_id);
    if end != ACCEPTED {
        tell(world, application.applicant, Ok(end));
        return Ok(());
    }
    let admitted = may_come(world, application);
    for uid in [application.applicant, application.leader] {
        tell(world, uid, admitted.map(|()| ACCEPTED));
    }
    if admitted.is_ok() {
        board::admit(world, application.entry, uid, application.applicant);
    }
    Ok(())
}

/// Whether the leader still leads the entry, its party has room, and the
/// applicant is still there.
fn may_come(world: &World, application: Application) -> Result<(), u16> {
    board::led(world, application.leader, application.entry)?.room(world)?;
    let there = world.session_of(application.applicant);
    there.map(|_| ()).ok_or(INVALID_USER)
}

/// Ends the applications whose time is up.
fn tend(world: &mut World) {
    let now = world.steps();
    let open = &mut world.state_mut::<Applications>().open;
    let late: Vec<Application> = open
        .extract_if(.., |_, application| application.due <= now)
        .map(|(_, application)| application)
        .collect();
    for application in late {
        tell(world, application.applicant, Ok(UNANSWERED));
    }
}

/// Tells the character `uid` how the application ended, if it is in the game.
fn tell(world: &mut World, uid: u32, end: Result<u16, u16>) {
    if let Some(session) = world.session_of(uid) {
        world.send(session, ended(end));
    }
}

/// 0xB06D: how it ended, or the code why it did not come to a party.
fn ended(end: Result<u16, u16>) -> Packet {
    Packet::PartyMatchJoinAck(PartyMatchJoinAck {
        result: if end.is_ok() { 1 } else { 2 },
        join_result: end.ok(),
        error_code: end.err(),
    })
}
