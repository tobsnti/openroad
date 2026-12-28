//! Who the best of a job are, as each master of a job guild tells it (0x70E4).
//!
//! The original answers from lists that are made once a week. This one makes the list when it is
//! asked: by the level they have then, and by what they earned in the last week.

use std::cmp::Reverse;

use packets::agent::job::{
    job_error, Job, JobEarningsRow, JobLevelRow, JobProgress, JobRanking, JobRankingRequest,
    JobRankingResponse, JOB_RANKING_EARNINGS, JOB_RANKING_LEVEL,
};
use packets::Packet;

use super::{master, Career, Careers};
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

/// Five pages of the original client's window [U].
const BEST: usize = 50;

pub(super) fn register(r: &mut Registrar) {
    r.handle(rank, Phases::GAME);
}

/// 0x70E4.
fn rank(world: &mut World, session: SessionId, request: JobRankingRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let ranking = ranking(world, uid, &request);
    let JobRankingRequest { job, kind, .. } = request;
    let answer = match ranking {
        Ok(ranking) => JobRankingResponse::Known { job, ranking },
        Err(code) => JobRankingResponse::Refused { code, job, kind },
    };
    world.send(session, Packet::JobRankingResponse(answer));
    Ok(())
}

fn ranking(world: &World, uid: u32, request: &JobRankingRequest) -> Result<JobRanking, u16> {
    master(world, uid, request.npc_unique_id)?;
    let job = Job::from_wire(request.job).ok_or(job_error::NO_JOB)?;
    match request.kind {
        JOB_RANKING_LEVEL => Ok(by_level(world, job)),
        JOB_RANKING_EARNINGS => Ok(by_earnings(world, job)),
        _ => Err(job_error::OTHER_GUILD),
    }
}

/// By their level in the job, then by their experience.
fn by_level(world: &World, job: Job) -> JobRanking {
    let mut named = named(world, job);
    named.sort_by_key(|(_, progress)| Reverse((progress.level, progress.experience)));
    let row = |(rank, (career, progress)): (u8, Named<'_>)| JobLevelRow {
        rank,
        alias: career.alias.clone(),
        progress,
        origin: 0, // the characters of the user's data are all Chinese
    };
    let rows = (1..).zip(named.into_iter().take(BEST)).map(row).collect();
    JobRanking::Level { rows }
}

/// By what they earned in the last week. Who earned nothing then is not among them [U].
fn by_earnings(world: &World, job: Job) -> JobRanking {
    let earned = |career: &Career| career.earnings.now().last_week;
    let mut named = named(world, job);
    named.retain(|(career, _)| earned(career) > 0);
    named.sort_by_key(|(career, _)| Reverse(earned(career)));
    let row = |(rank, (career, progress)): (u8, Named<'_>)| JobEarningsRow {
        rank,
        alias: career.alias.clone(),
        level: progress.level,
        earnings: earned(career),
    };
    let rows = (1..).zip(named.into_iter().take(BEST)).map(row).collect();
    JobRanking::Earnings { rows }
}

type Named<'a> = (&'a Career, JobProgress);

/// Those who have `job`, and how far they came in it. Who has no alias is not among them: its
/// name is not for the others to know [U].
fn named(world: &World, job: Job) -> Vec<Named<'_>> {
    let careers = world.state::<Careers>().0.iter().map(|(_, career)| career);
    let named = careers.filter(|career| career.job == Some(job) && !career.alias.is_empty());
    named
        .map(|career| (career, career.clone().shown().1))
        .collect()
}
