//! Who the best of a job are, as each master of a job guild tells it (0x70E4).
//!
//! The original answers from lists that were made beforehand; how, its server does not
//! say. This one makes the list when it is asked, and has none of what they earned yet.

use std::cmp::Reverse;

use packets::agent::job::{
    job_error, Job, JobLevelRow, JobRanking, JobRankingRequest, JobRankingResponse,
    JOB_RANKING_LEVEL,
};
use packets::Packet;

use super::{master, Careers};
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
    if request.kind != JOB_RANKING_LEVEL {
        return Err(job_error::OTHER_GUILD);
    }
    let rows = best(world, job);
    Ok(JobRanking::Level { rows })
}

/// By their level in the job, then by their experience. Who has no alias is not among
/// them: its name is not for the others to know [U].
fn best(world: &World, job: Job) -> Vec<JobLevelRow> {
    let careers = world.state::<Careers>().0.iter();
    let named = careers.filter(|(_, career)| career.job == Some(job) && !career.alias.is_empty());
    let mut named: Vec<_> = named
        .map(|(_, career)| (career.clone().shown().1, &career.alias))
        .collect();
    named.sort_by_key(|(progress, _)| Reverse((progress.level, progress.experience)));
    let ranked = (1..).zip(named.into_iter().take(BEST));
    let row = |(rank, (progress, alias)): (u8, (_, &String))| JobLevelRow {
        rank,
        alias: alias.clone(),
        progress,
        origin: 0, // the characters of the user's data are all Chinese
    };
    ranked.map(row).collect()
}
