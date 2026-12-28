//! What a character learns for its job (0x30E6) [F OpenVSRO, e404152d5].

use packets::agent::job::{Job, JobProgress, JobProgressUpdate};
use packets::Packet;

use super::{career, character, set_career};
use crate::outfit::worn_suit;
use crate::registrar::Registrar;
use crate::world::World;

/// The highest level. The experience still grows there.
const LAST: u8 = 7;

pub(super) fn register(r: &mut Registrar) {
    r.on_trade(learn_by_trade);
}

/// The character `uid` learns by the `gold` it earns with trade goods: a thief 4 tenths of it,
/// and a trader 8 while its pet carries little, the goods it sells now among them, else 5.
fn learn_by_trade(world: &mut World, uid: u32, gold: u64) {
    if gold == 0 {
        return;
    }
    let carries_little = world.cargo(uid).is_some_and(|cargo| cargo.stage() == 1);
    let tenths = match worn_suit(world.refdata(), character(world, uid)) {
        Some(Job::Thief) => 4,
        _ if carries_little => 8,
        _ => 5,
    };
    let amount = (gold * tenths / 10).max(1);
    gain(world, uid, u32::try_from(amount).unwrap_or(u32::MAX));
}

/// The character `uid` learns `amount` for the job it has, if any. It rises by one level at
/// most, and keeps what is left over.
pub(super) fn gain(world: &mut World, uid: u32, amount: u32) {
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

    /// The character `uid` has `job`, and came so far in it.
    pub(crate) fn has_job(world: &mut World, uid: u32, job: Job, progress: JobProgress) {
        let id = character(world, uid).id;
        let mut career = career(world, id);
        career.job = Some(job);
        *career.progress_in(job) = progress;
        set_career(world, id, career);
    }
}
