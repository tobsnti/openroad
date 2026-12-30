//! The jobs: a character joins the guild of the traders, the thieves or the
//! hunters at one of its masters, takes an alias there, wears the suit of its job,
//! and leaves the guild again [F OpenVSRO, e404152d5]. What is refused, and in which
//! order, is the original's. It rises in its job by what it learns there, and is paid for it.
//! The guilds are at war for the shrines of Egypt ([`shrines`]).

mod alias;
mod den;
mod earnings;
mod experience;
mod guild;
mod log;
mod ranking;
mod reward;
mod rival;
mod safe_trade;
mod shrines;
mod suit;
mod tables;
#[cfg(test)]
mod tests;

use packets::agent::character_data::{InventoryItem, ItemTypeData, JobInfo};
use packets::agent::entity_spawn::{SpawnKind, SpawnedEntity};
use packets::agent::job::{job_error, Job, JobProgress};

#[cfg(test)]
pub(crate) use {
    alias::testing::goes_by, earnings::testing::earned, experience::testing::has_job,
    reward::testing::pot, safe_trade::testing::trades_safely,
};

use self::earnings::Earnings;
use self::safe_trade::SafeTrade;
use super::inventory::api::tell_gold;
use crate::persist::Kept;
use crate::placed::options;
use crate::registrar::Registrar;
use crate::store::{Character, Item};
use crate::talk;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[
        include_str!("migrations/0001_jobs.sql"),
        include_str!("migrations/0002_safe_trade.sql"),
        include_str!("migrations/0003_earnings.sql"),
        include_str!("migrations/0004_reward.sql"),
        include_str!("migrations/0005_origin.sql"),
    ];
    r.persist::<Careers>("jobs", steps);
    r.on_erase(|world, character| {
        world.state_mut::<Careers>().0.remove(character.id);
    });
    r.record(|record| record.job.as_mut(), info);
    r.look(look);
    r.item_look(buyer);
    guild::register(r);
    log::register(r);
    alias::register(r);
    ranking::register(r);
    reward::register(r);
    rival::register(r);
    den::register(r);
    suit::register(r);
    safe_trade::register(r);
    shrines::register(r);
    experience::register(r);
}

/// By the characters' ids in the store.
struct Careers(Kept<Career>);

/// What a character has to do with the jobs.
#[derive(Clone, Default)]
struct Career {
    job: Option<Job>,
    /// Empty until it takes one.
    alias: String,
    /// The country of the character when it took the alias, as the lists show it
    /// ([`crate::refdata::RefData::country`]).
    origin: u8,
    /// Until when it may join no guild, in seconds since 1970.
    barred_until: u64,
    /// How far it came in each job, in the order of [`Job::ALL`]: level 0 in one
    /// it never had.
    progress: [JobProgress; 3],
    /// In the job it has.
    earnings: Earnings,
    /// The gold its guild owes it.
    reward: u32,
    safe_trade: SafeTrade,
}

impl Career {
    fn progress_in(&mut self, job: Job) -> &mut JobProgress {
        &mut self.progress[job as usize - 1]
    }

    /// The job and how far the character came in it, as its records say it.
    /// Without a job that is level 1 [V capture, peer vSRO].
    fn shown(&self) -> (u8, JobProgress) {
        match self.job {
            Some(job) => (job as u8, self.progress[job as usize - 1]),
            None => (0, BEGINNER),
        }
    }
}

const BEGINNER: JobProgress = JobProgress {
    level: 1,
    experience: 0,
};

/// The career of the character with the id `character` in the store, a blank one
/// if it never had a job.
fn career(world: &World, character: u32) -> Career {
    let careers = &world.state::<Careers>().0;
    careers.get(character).cloned().unwrap_or_default()
}

fn set_career(world: &mut World, character: u32, career: Career) {
    world.state_mut::<Careers>().0.insert(character, career);
}

fn character(world: &World, uid: u32) -> &Character {
    let player = world.player(uid);
    &player
        .expect("a character in the game has a player")
        .character
}

/// The model of the NPC `npc`, which has to be near the character `uid`.
fn master(world: &World, uid: u32, npc: u32) -> Result<u32, u16> {
    let npc = talk::near(world, uid, npc);
    npc.map(|npc| npc.ref_id).or(Err(job_error::NOT_NEAR))
}

/// An error unless the NPCs of the model `ref_id` are masters of the guild of
/// `job`.
fn serves(world: &World, ref_id: u32, job: Job) -> Result<(), u16> {
    let option = match job {
        Job::Trader => 0x14,
        Job::Thief => 0x15,
        Job::Hunter => 0x16,
    };
    let offered = options(world.refdata(), ref_id).contains(&option);
    offered.then_some(()).ok_or(job_error::OTHER_GUILD)
}

/// The character `uid`, which has as much, pays `price`.
fn pay(world: &mut World, uid: u32, price: u64) {
    let player = world.player_mut(uid);
    let player = player.expect("a character in the game has a player");
    player.character.gold -= price;
    tell_gold(world, uid, 0);
}

/// The job in the character's own record (0x3013).
fn info(world: &World, character: &Character) -> JobInfo {
    let career = career(world, character.id);
    let job_name = career.alias.clone();
    let job_contribution = career.earnings.now().this_week;
    let job_reward = career.reward;
    let (job_type, JobProgress { level, experience }) = career.shown();
    JobInfo {
        job_name,
        job_type,
        job_level: level,
        job_exp: experience,
        job_contribution,
        job_reward,
    }
}

/// Who bought a good, by the alias it has now, where the original keeps the one it had
/// then.
fn buyer(world: &World, item: &Item, record: &mut InventoryItem) {
    if let ItemTypeData::TradeGood { buyer, .. } = &mut record.data {
        *buyer = career(world, item.bought_by).alias;
    }
}

/// The job in the character's record for the others (0x3015).
fn look(world: &World, uid: u32, shown: &mut SpawnedEntity) {
    let career = career(world, character(world, uid).id);
    if let SpawnKind::Player { bytes, .. } = &mut shown.kind {
        let (job, progress) = career.shown();
        (bytes.job, bytes.job_level) = (job, progress.level);
    }
}
