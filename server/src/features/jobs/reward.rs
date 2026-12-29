//! What the guilds of the thieves and the hunters pay their members (0x70E5) [F OpenVSRO,
//! e404152d5]. For every trade with a profit a tenth of what the seller is paid goes into a pot,
//! that of the hunters if a trader sold and that of the thieves if a thief did. The seller gets
//! no less for that. The pots are shared out once a week, and a member takes its reward from one
//! of its masters.
//!
//! **Stated deviation:** how the original shares them out is not known, only that it goes by the
//! lists of the best [V PK2, `SRO_GGW_TR2_RANKING`]. Here a member gets as much of the pot as it
//! has of what all of them earned in the week ([`super::earnings`]). A pot is lost if nobody
//! earned anything. A reward waits until it is taken, and the next ones are added to it.

use packets::agent::job::{
    job_error, Job, JobRewardRequest, JobRewardResponse, JOB_REWARD_ASK, JOB_REWARD_TAKE,
};
use packets::Packet;

use super::earnings::{this_week, MOST};
use super::{career, character, master, serves, set_career, Careers};
use crate::features::inventory::api::tell_gold;
use crate::persist::Kept;
use crate::registrar::{Phases, Registrar};
use crate::tick::Stage;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/pots/0001_pots.sql")];
    r.persist::<Pots>("job_pots", steps);
    r.timer(Stage::Timers, share_out);
    r.handle(reward, Phases::GAME);
}

/// By the job of the guild each is for.
pub(super) struct Pots(pub(super) Kept<Pot>);

#[derive(Clone)]
pub(super) struct Pot {
    /// The week it is filled in, since 1970.
    pub(super) week: u32,
    pub(super) gold: u64,
}

/// `gold` goes into the pot of the guild of `job`.
pub(super) fn give(world: &mut World, job: Job, gold: u64) {
    let pots = &mut world.state_mut::<Pots>().0;
    match pots.get_mut(job as u32) {
        Some(pot) => pot.gold += gold,
        None => {
            let week = this_week();
            pots.insert(job as u32, Pot { week, gold });
        }
    }
}

/// Shares out the pots of a week that is over.
fn share_out(world: &mut World) {
    for job in [Job::Thief, Job::Hunter] {
        let pots = &mut world.state_mut::<Pots>().0;
        let pot = pots.get(job as u32).cloned();
        let Some(Pot { week, gold }) = pot.filter(|pot| pot.week < this_week()) else {
            continue;
        };
        pots.remove(job as u32);
        let careers = &mut world.state_mut::<Careers>().0;
        let members = careers.iter().filter(|(_, career)| career.job == Some(job));
        let earned = members.map(|(id, career)| (id, career.earnings.in_week(week)));
        let earned: Vec<(u32, u32)> = earned.filter(|(_, earned)| *earned > 0).collect();
        let by_all: u128 = earned.iter().map(|(_, earned)| u128::from(*earned)).sum();
        for (id, earned) in earned {
            let share = u128::from(gold) * u128::from(earned) / by_all;
            let career = careers.get_mut(id).expect("found above");
            let reward = share + u128::from(career.reward);
            career.reward = u32::try_from(reward).map_or(MOST, |reward| reward.min(MOST));
        }
    }
}

/// 0x70E5.
fn reward(world: &mut World, session: SessionId, request: JobRewardRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let kind = request.kind;
    let answer = match rewarded(world, uid, &request) {
        Ok(gold) => JobRewardResponse::Known { kind, gold },
        Err(code) => JobRewardResponse::Refused { code, kind },
    };
    world.send(session, Packet::JobRewardResponse(answer));
    Ok(())
}

/// The reward that waits for the character `uid`, which has it now if it takes it.
fn rewarded(world: &mut World, uid: u32, request: &JobRewardRequest) -> Result<u32, u16> {
    let npc = master(world, uid, request.npc_unique_id)?;
    let id = character(world, uid).id;
    let mut career = career(world, id);
    let paid = career.job.filter(|job| *job != Job::Trader);
    serves(world, npc, paid.ok_or(job_error::NO_JOB)?)?;
    let gold = career.reward;
    match request.kind {
        JOB_REWARD_ASK => return Ok(gold),
        JOB_REWARD_TAKE if gold > 0 => {}
        JOB_REWARD_TAKE => return Err(job_error::NO_REWARD),
        _ => return Err(job_error::OTHER_GUILD),
    }
    career.reward = 0;
    set_career(world, id, career);
    let player = world.player_mut(uid);
    let player = player.expect("a character in the game has a player");
    player.character.gold += u64::from(gold);
    tell_gold(world, uid, 0);
    Ok(gold)
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// What is in the pot of the guild of `job`.
    pub(crate) fn pot(world: &World, job: Job) -> u64 {
        let pot = world.state::<Pots>().0.get(job as u32);
        pot.map_or(0, |pot| pot.gold)
    }
}
