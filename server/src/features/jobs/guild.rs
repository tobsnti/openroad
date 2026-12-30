//! Joining a guild (0x70E1), leaving it (0x70E2), and what a character was before
//! (0x70E6).

use packets::agent::job::{
    job_error, Job, JobHistoryRequest, JobHistoryResponse, JobJoinRequest, JobJoinResponse,
    JobLeaveRequest, JobLeaveResponse, JobProgress,
};
use packets::Packet;

use super::earnings::Earnings;
use super::log::{self, Event};
use super::{career, character, master, pay, serves, set_career, BEGINNER};
use crate::clock::unix_now;
use crate::outfit::in_suit;
use crate::registrar::{Phases, Registrar};
use crate::store::Character;
use crate::world::{Reason, SessionId, World};

const MIN_LEVEL: u8 = 20;
/// For each level above [`MIN_LEVEL`].
const PRICE: u64 = 5_000;
/// How long a character that left a guild may join none.
const WEEK: u64 = 7 * 24 * 60 * 60;

pub(super) fn register(r: &mut Registrar) {
    r.handle(join, Phases::GAME);
    r.handle(leave, Phases::GAME);
    r.handle(history, Phases::GAME);
}

/// 0x70E1.
fn join(world: &mut World, session: SessionId, request: JobJoinRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = match joined(world, uid, &request) {
        Ok(JobProgress { level, experience }) => JobJoinResponse::Joined {
            job: request.job,
            level,
            experience,
        },
        Err(code) => JobJoinResponse::Refused { code },
    };
    world.send(session, Packet::JobJoinResponse(answer));
    Ok(())
}

/// Who had the job before goes on where it was.
fn joined(world: &mut World, uid: u32, request: &JobJoinRequest) -> Result<JobProgress, u16> {
    let npc = master(world, uid, request.npc_unique_id)?;
    let job = Job::from_wire(request.job).ok_or(job_error::NO_JOB)?;
    serves(world, npc, job)?;
    let Character {
        id, level, gold, ..
    } = *character(world, uid);
    let above = level.checked_sub(MIN_LEVEL);
    let price = PRICE * u64::from(above.ok_or(job_error::LEVEL_TOO_LOW)?);
    let mut career = career(world, id);
    if career.job.is_some() {
        return Err(job_error::HAS_JOB);
    }
    if gold < price {
        return Err(job_error::NOT_ENOUGH_GOLD);
    }
    if unix_now() < career.barred_until {
        return Err(job_error::LEFT_LATELY);
    }
    career.job = Some(job);
    let progress = career.progress_in(job);
    if progress.level == 0 {
        *progress = BEGINNER;
    }
    let progress = *progress;
    set_career(world, id, career);
    pay(world, uid, price);
    Ok(progress)
}

/// 0x70E2.
fn leave(world: &mut World, session: SessionId, request: JobLeaveRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = match left(world, uid, request.npc_unique_id) {
        Ok(()) => JobLeaveResponse::Left,
        Err(code) => JobLeaveResponse::Refused { code },
    };
    world.send(session, Packet::JobLeaveResponse(answer));
    Ok(())
}

fn left(world: &mut World, uid: u32, npc: u32) -> Result<(), u16> {
    let npc = master(world, uid, npc)?;
    let c = character(world, uid);
    let (id, in_suit) = (c.id, in_suit(c));
    let mut career = career(world, id);
    let job = career.job.take().ok_or(job_error::NO_JOB)?;
    serves(world, npc, job)?;
    if in_suit {
        return Err(job_error::IN_SUIT);
    }
    if world.has_shrine_quest(uid) {
        return Err(job_error::ON_QUEST);
    }
    log::add(world, uid, Event::Left, career.reward);
    career.alias.clear();
    career.earnings = Earnings::default();
    career.reward = 0;
    career.barred_until = unix_now() + WEEK;
    set_career(world, id, career);
    Ok(())
}

/// 0x70E6.
fn history(
    world: &mut World,
    session: SessionId,
    request: JobHistoryRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = match former(world, uid, request.npc_unique_id) {
        Ok([trader, thief, hunter]) => JobHistoryResponse::Known {
            trader,
            thief,
            hunter,
        },
        Err(code) => JobHistoryResponse::Refused { code },
    };
    world.send(session, Packet::JobHistoryResponse(answer));
    Ok(())
}

/// How far the character came in the jobs it left.
fn former(world: &World, uid: u32, npc: u32) -> Result<[JobProgress; 3], u16> {
    master(world, uid, npc)?;
    let mut career = career(world, character(world, uid).id);
    if let Some(job) = career.job {
        *career.progress_in(job) = JobProgress::default();
    }
    let has_any = career.progress.iter().any(|progress| progress.level > 0);
    has_any
        .then_some(career.progress)
        .ok_or(job_error::NO_FORMER_JOB)
}
