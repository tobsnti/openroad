//! What a character learns for its job (0x30E6) [F OpenVSRO, e404152d5].

use packets::agent::job::{JobProgress, JobProgressUpdate};
use packets::Packet;

use super::{career, character, set_career};
use crate::world::World;

/// The highest level. The experience still grows there.
const LAST: u8 = 7;

/// The character `uid` learns `amount` for the job it has, if any. It rises by one level at
/// most, and keeps what is left over.
pub(crate) fn gain(world: &mut World, uid: u32, amount: u32) {
    let id = character(world, uid).id;
    let mut career = career(world, id);
    let Some(job) = career.job else {
        return;
    };
    let progress = career.progress_in(job);
    let JobProgress { level, experience } = *progress;
    let experience = experience.saturating_add(amount);
    let needed = world.refdata().levels().job_exp.get(&level);
    let needed = needed.copied().filter(|_| level < LAST);
    *progress = match needed.and_then(|needed| experience.checked_sub(needed)) {
        Some(experience) => JobProgress {
            level: level + 1,
            experience,
        },
        None => JobProgress { level, experience },
    };
    let news = JobProgressUpdate {
        job: job as u8,
        progress: *progress,
    };
    set_career(world, id, career);
    let player = world.player(uid).expect("who learns is in the game");
    world.send(player.session, Packet::JobProgressUpdate(news));
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use packets::agent::job::Job;

    /// The character `uid` has `job`, and came so far in it.
    pub(crate) fn has_job(world: &mut World, uid: u32, job: Job, progress: JobProgress) {
        let id = character(world, uid).id;
        let mut career = career(world, id);
        career.job = Some(job);
        *career.progress_in(job) = progress;
        set_career(world, id, career);
    }
}
