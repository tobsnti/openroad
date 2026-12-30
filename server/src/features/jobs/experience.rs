//! What a character learns for its job (0x30E6) [F OpenVSRO, e404152d5], and what it earns by
//! that ([`super::earnings`]).

use packets::agent::job::{Job, JobProgress, JobProgressUpdate};
use packets::Packet;

use super::log::{self, Event};
use super::reward::give;
use super::{career, character, set_career};
use crate::outfit::{partners, worn_suit};
use crate::registrar::Registrar;
use crate::world::World;

/// The highest level. The experience still grows there.
const LAST: u8 = 7;

pub(super) fn register(r: &mut Registrar) {
    r.on_trade(learn_by_trade);
}

/// The character `uid` learns by the `profit` it makes with trade goods: a thief 4 tenths of it,
/// and a trader 8 while its pet carries little, the goods it sells now among them, else 5. A
/// trader earns a tenth of what it is `paid`, and as much goes into the pot of the hunters. What
/// a thief is paid adds to that of the thieves ([`super::reward`]).
///
/// Its party learns too. Thieves share what one of them learns, and all learn 5 % more for each
/// but the first. Hunters learn by the gold of a trader, which has four parts for that and one
/// for each of them: a hunter learns its part, and 5 % more for each hunter but the first.
fn learn_by_trade(world: &mut World, uid: u32, paid: u64, profit: u64) {
    if profit == 0 {
        return;
    }
    let learns = |tenths: u64| (profit * tenths / 10).max(1);
    let tenth = paid / 10;
    if worn_suit(world.refdata(), character(world, uid)) == Some(Job::Thief) {
        give(world, Job::Thief, tenth);
        let thieves = partners(world, uid, Job::Thief);
        let n = thieves.len() as u64;
        let each = learns(4) * (19 + n) / (20 * n);
        return thieves.into_iter().for_each(|uid| gain(world, uid, each));
    }
    let carries_little = world.cargo(uid).is_some_and(|cargo| cargo.stage() == 1);
    gain(world, uid, learns(if carries_little { 8 } else { 5 }));
    let id = character(world, uid).id;
    let mut trader = career(world, id);
    trader.earnings.add(to_i32(tenth));
    set_career(world, id, trader);
    give(world, Job::Hunter, tenth);
    let hunters = partners(world, uid, Job::Hunter);
    let n = hunters.len() as u64;
    let each = profit * (19 + n) / (20 * (n + 4));
    hunters.into_iter().for_each(|uid| gain(world, uid, each));
}

fn to_i32(amount: u64) -> i32 {
    i32::try_from(amount).unwrap_or(i32::MAX)
}

/// The character `uid` learns `amount` for the job it has, if any ([`change`]).
pub(super) fn gain(world: &mut World, uid: u32, amount: u64) {
    change(world, uid, to_i32(amount));
}

/// The character `uid` learns `amount` for the job it has, if any, or forgets as much below 0.
/// It rises by one level at most, and keeps what is left over. It never falls by one. A thief or
/// a hunter earns as much, or that much less.
pub(super) fn change(world: &mut World, uid: u32, amount: i32) {
    let id = character(world, uid).id;
    let mut career = career(world, id);
    let Some(job) = career.job.filter(|_| amount != 0) else {
        return;
    };
    let progress = career.progress_in(job);
    let before = *progress;
    let level = before.level;
    let experience = before.experience.saturating_add_signed(amount);
    let needed = world.refdata().levels().job_exp.get(&level).copied();
    let rises_at = needed.filter(|_| level < LAST);
    *progress = match rises_at.and_then(|needed| experience.checked_sub(needed)) {
        Some(experience) => JobProgress {
            level: level + 1,
            experience,
        },
        None => JobProgress { level, experience },
    };
    let progress = *progress;
    if job != Job::Trader {
        career.earnings.add(amount);
    }
    set_career(world, id, career);
    if progress != before {
        let job = job as u8;
        let news = JobProgressUpdate { job, progress };
        let player = world.player(uid).expect("who learns is in the game");
        world.send(player.session, Packet::JobProgressUpdate(news));
    }
    let percent = |of: u32| (u64::from(of) * 100).checked_div(needed?.into());
    if progress.level > level {
        log::add(world, uid, Event::Rose, amount);
    } else if percent(progress.experience) != percent(before.experience) {
        log::add(world, uid, Event::Learned, amount);
    }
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
