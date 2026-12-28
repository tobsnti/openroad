//! What a character learns for its job (0x30E6) [F OpenVSRO, e404152d5].

use packets::agent::job::{Job, JobProgress, JobProgressUpdate};
use packets::Packet;

use super::{career, character, set_career};
use crate::outfit::{partners, worn_suit};
use crate::registrar::Registrar;
use crate::world::World;

/// The highest level. The experience still grows there.
const LAST: u8 = 7;

pub(super) fn register(r: &mut Registrar) {
    r.on_trade(learn_by_trade);
}

/// The character `uid` learns by the `gold` it earns with trade goods: a thief 4 tenths of it,
/// and a trader 8 while its pet carries little, the goods it sells now among them, else 5.
///
/// Its party learns too. Thieves share what one of them learns, and all learn 5 % more for each
/// but the first. Hunters learn by the gold of a trader, which has four parts for that and one
/// for each of them: a hunter learns its part, and 5 % more for each hunter but the first.
fn learn_by_trade(world: &mut World, uid: u32, gold: u64) {
    if gold == 0 {
        return;
    }
    let learns = |tenths: u64| (gold * tenths / 10).max(1);
    if worn_suit(world.refdata(), character(world, uid)) == Some(Job::Thief) {
        let thieves = partners(world, uid, Job::Thief);
        let n = thieves.len() as u64;
        let each = learns(4) * (19 + n) / (20 * n);
        return thieves.into_iter().for_each(|uid| gain(world, uid, each));
    }
    let carries_little = world.cargo(uid).is_some_and(|cargo| cargo.stage() == 1);
    gain(world, uid, learns(if carries_little { 8 } else { 5 }));
    let hunters = partners(world, uid, Job::Hunter);
    let n = hunters.len() as u64;
    let each = gold * (19 + n) / (20 * (n + 4));
    hunters.into_iter().for_each(|uid| gain(world, uid, each));
}

/// The character `uid` learns `amount` for the job it has, if any. It rises by one level at
/// most, and keeps what is left over.
pub(super) fn gain(world: &mut World, uid: u32, amount: u64) {
    let id = character(world, uid).id;
    let mut career = career(world, id);
    let Some(job) = career.job.filter(|_| amount > 0) else {
        return;
    };
    let amount = u32::try_from(amount).unwrap_or(u32::MAX);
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

    /// The character `uid` has `job`, and came so far in it.
    pub(crate) fn has_job(world: &mut World, uid: u32, job: Job, progress: JobProgress) {
        let id = character(world, uid).id;
        let mut career = career(world, id);
        career.job = Some(job);
        *career.progress_in(job) = progress;
        set_career(world, id, career);
    }
}
