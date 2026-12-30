//! What one of the other side teaches who kills it, and what a character forgets that falls to
//! one.

use packets::agent::ingame::CharacterDied;
use packets::agent::job::{Job, JobProgress, JobProgressUpdate};

use super::super::{career, earned, has_job};
use crate::features::testing::fight::{add_robbers, died, lair, HUNTER, THIEF};
use crate::features::testing::transport::{add_transport, SUITS};
use crate::features::testing::{character, found_party, frames, shard, teleport, wire};
use crate::outfit::SUIT_SLOT;
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

/// The least and the most gold of a level. Level 8 is worth 50 by it, level 10 80, level 16 100
/// and level 20 200.
const GOLD: &str = "8\t40\t80\r\n10\t64\t128\r\n16\t80\t160\r\n20\t160\t320";

/// How far everybody has come, in an experience that no loss of the tests uses up.
const BEFORE: JobProgress = JobProgress {
    level: 2,
    experience: 1_000,
};

/// Characters 5 units apart, each of its level and in the suit of its job.
pub(super) fn suited(cast: &[(Job, u8)]) -> (World, Vec<(SessionId, u32)>) {
    let mut refdata = lair("", "0");
    add_robbers(&mut refdata);
    add_transport(&mut refdata, "1");
    refdata.add_level_gold(GOLD);
    let wearer = |(at, &(job, level)): (usize, &(Job, u8))| Character {
        level,
        max_level: level,
        equipment: vec![Item::one(SUIT_SLOT, SUITS[job as usize - 1])],
        ..character(&format!("No{at}"), 969.0 + 5.0 * at as f32, 1419.0)
    };
    let wearers = cast.iter().enumerate().map(wearer).collect();
    let (mut world, who) = shard(refdata, |_| {}, wearers);
    for (&(job, _), &(_, uid)) in cast.iter().zip(&who) {
        world.act(|world| has_job(world, uid, job, BEFORE));
    }
    (world, who)
}

/// How much more than [`BEFORE`] the experience of the character `uid` is.
fn learnt(world: &World, uid: u32) -> i64 {
    let mut career = career(world, world.player(uid).unwrap().character.id);
    let job = career.job.expect("everybody has a job here");
    i64::from(career.progress_in(job).experience) - i64::from(BEFORE.experience)
}

/// The character `uid` kills a robber of the model `robber`, which is of level 16.
fn kills(world: &mut World, uid: u32, robber: u32) {
    let at = world.player(uid).unwrap().character.position;
    let robber = world.place_monster(robber, at).unwrap();
    world.act(|world| world.killed(uid, robber));
}

/// Hunters and traders learn by a robber of the thieves, and thieves by one of the hunters: the
/// 100 it is worth, more if they are of a lower level and less if of a higher, though never more
/// than 150 or less than 50, and a trader half of it.
#[test]
fn who_kills_a_robber_of_the_other_side_learns_by_it() {
    for (job, level, robber, learns) in [
        (Job::Hunter, 16, THIEF, 100),
        (Job::Hunter, 10, THIEF, 125),
        (Job::Hunter, 8, THIEF, 150),
        (Job::Hunter, 20, THIEF, 50),
        (Job::Trader, 10, THIEF, 62),
        (Job::Thief, 16, HUNTER, 100),
        (Job::Thief, 16, THIEF, 0),
        (Job::Hunter, 16, HUNTER, 0),
    ] {
        let (mut world, who) = suited(&[(job, level)]);
        kills(&mut world, who[0].1, robber);
        assert_eq!(learnt(&world, who[0].1), learns);
    }
}

/// A trader of level 16 has learnt 50 alone and a hunter of level 8 150. Together they learn 16
/// and 8 parts of 24 of that and 5 % more, by a robber that the trader kills. By the hunter's the
/// trader learns nothing. A hunter that is far away learns by neither.
#[test]
fn a_party_shares_what_a_robber_teaches() {
    let (mut world, who) = suited(&[(Job::Trader, 16), (Job::Hunter, 8), (Job::Hunter, 8)]);
    found_party(&mut world, &who, 0);
    let far = teleport(&mut world, who[2].0, 1900.0, 1900.0);
    let all = [who[0].1, who[1].1, far];
    kills(&mut world, all[0], THIEF);
    assert_eq!(all.map(|uid| learnt(&world, uid)), [35, 52, 0]);
    kills(&mut world, all[1], THIEF);
    assert_eq!(all.map(|uid| learnt(&world, uid)), [35, 52 + 150, 0]);
}

/// A trader of level 16 that falls to a foe of its job, or to a robber, forgets 300, but no more
/// than it has, and stays at its level. A thief of level 10 learns 125 by it each time.
#[test]
fn who_falls_to_the_other_side_forgets() {
    let (mut world, who) = suited(&[(Job::Trader, 16), (Job::Thief, 10)]);
    let [(session, trader), (_, thief)] = who[..] else {
        panic!("two came in");
    };
    let at = world.player(trader).unwrap().character.position;
    let robber = world.place_monster(THIEF, at).unwrap();
    let mut after = |experience, by| {
        frames(&mut world, session);
        let progress = JobProgress {
            experience,
            ..BEFORE
        };
        world.act(|world| {
            has_job(world, trader, Job::Trader, progress);
            died(world, trader, by, CharacterDied::JOB);
        });
        let mut told = frames(&mut world, session);
        told.retain(|(opcode, _)| *opcode == 0x30E6);
        told
    };
    let told = |experience| {
        vec![wire(JobProgressUpdate {
            job: Job::Trader as u8,
            progress: JobProgress {
                experience,
                ..BEFORE
            },
        })]
    };
    assert_eq!(after(1_000, thief), told(700));
    assert_eq!(after(200, robber), told(0));
    assert!(after(0, thief).is_empty());
    assert_eq!(learnt(&world, thief), 2 * 125);
}

/// A thief of level 10 has earned the 125 that it learnt by a trader, and forgets 240 when that
/// one kills it. It never earned less than nothing.
#[test]
fn who_falls_loses_what_it_earned_too() {
    let (mut world, who) = suited(&[(Job::Trader, 16), (Job::Thief, 10)]);
    let [trader, thief] = [who[0].1, who[1].1];
    world.act(|world| died(world, trader, thief, CharacterDied::JOB));
    assert_eq!(earned(&world, thief), 125);
    world.act(|world| died(world, thief, trader, CharacterDied::JOB));
    let now = (learnt(&world, thief), earned(&world, thief));
    assert_eq!(now, (125 - 240, 0));
}

/// The transport of a trader teaches a thief as much as the trader itself, and a hunter nothing.
#[test]
fn a_companion_teaches_a_foe_of_its_owner() {
    let (mut world, who) = suited(&[(Job::Trader, 16), (Job::Thief, 16), (Job::Hunter, 16)]);
    let [trader, thief, hunter] = [who[0].1, who[1].1, who[2].1];
    for by in [thief, hunter] {
        world.act(|world| world.companion_died(trader, by));
    }
    assert_eq!([thief, hunter].map(|uid| learnt(&world, uid)), [100, 0]);
}
