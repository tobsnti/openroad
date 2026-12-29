//! The two sides of the jobs: a thief in its suit is an enemy of whoever wears that of a
//! trader or a hunter, and so are the robbers of the other side. Neither needs a cape for it,
//! nor a level, and nobody becomes a murderer by it. Who kills one learns for its job, and who
//! dies by one forgets some of that [F OpenVSRO, e404152d5].

use packets::agent::ingame::CharacterDied;
use packets::agent::job::Job;

use super::character;
use super::experience::{change, gain};
use super::log::{self, Event};
use crate::features::progress::api as progress;
use crate::outfit::{is_robbed_by, partners, rivals, worn_suit};
use crate::refdata::RefData;
use crate::registrar::{Death, Registrar};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.foes(CharacterDied::JOB, foes);
    r.on_death(fell);
    r.on_companion_death(lost_companion);
    r.on_kill(beat);
}

/// Whether the suits of the characters `a` and `b` make them enemies.
fn foes(world: &World, a: u32, b: u32) -> bool {
    let character = |uid| world.player(uid).map(|player| &player.character);
    let both = character(a).zip(character(b));
    both.is_some_and(|(a, b)| rivals(world.refdata(), a, b))
}

/// Who fell to a foe of its job forgets 3 times what its level is worth. Unless that is a
/// robber, it learns by it, and gains the EXP of 3 monsters of the lower level of the two, all
/// for itself.
fn fell(world: &mut World, death: Death) {
    if death.cause != CharacterDied::JOB {
        return;
    }
    let (uid, by, lost) = (death.uid, death.by, death.level);
    let worth = world.refdata().worth_of(lost) as i32;
    change(world, uid, -3 * worth);
    let Some(won) = world.player(by).map(|player| player.character.level) else {
        return;
    };
    let loser = character(world, uid).id;
    log::add(world, by, Event::Killed, loser);
    learn(world, by, lost);
    let exp = world.refdata().levels().mob_exp(won.min(lost));
    progress::gain(world, by, uid, 3 * exp.unwrap_or(0), 0);
}

/// A blow of `by` killed a companion of the character `owner`. A foe of its job learns by that
/// as by the owner.
fn lost_companion(world: &mut World, owner: u32, by: u32) {
    if foes(world, owner, by) {
        let level = character(world, owner).level;
        learn(world, by, level);
    }
}

/// The character `by` killed `monster`, and learns by it if that is a robber of the other side.
fn beat(world: &mut World, by: u32, monster: u32) {
    let robber = world.monster(monster).map(|monster| &monster.data);
    let robber = robber.and_then(|robber| Some((robber.side?, robber.level)));
    let Some(((side, level), player)) = robber.zip(world.player(by)) else {
        return;
    };
    if is_robbed_by(world.refdata(), &player.character, side) {
        learn(world, by, level);
    }
}

/// The character `uid` killed one of the other side, of `level`, and learns by it. Its party
/// shares that by level, and all learn 5 % more for each but the first: with a trader its hunters
/// too, but with a hunter no trader.
fn learn(world: &mut World, uid: u32, level: u8) {
    let Some(job) = worn_suit(world.refdata(), character(world, uid)) else {
        return;
    };
    let mut learners = partners(world, uid, job);
    if job == Job::Trader {
        learners.extend(partners(world, uid, Job::Hunter));
    }
    let n = learners.len() as u64;
    let levels = learners.iter().map(|uid| character(world, *uid).level);
    let levels: u64 = levels.map(u64::from).sum();
    for uid in learners {
        let learner = character(world, uid);
        let (own, job) = (learner.level, worn_suit(world.refdata(), learner));
        let whole = lesson(world.refdata(), job == Some(Job::Trader), own, level);
        let part = whole * u64::from(own) * (19 + n) / (20 * levels);
        gain(world, uid, part);
    }
}

/// What a character of the level `own` learns by one of the level `other`: what that is worth,
/// up to half as much again if it is higher, and down to half if it is lower. A trader learns
/// half of that.
fn lesson(refdata: &RefData, is_trader: bool, own: u8, other: u8) -> u64 {
    let [own, other] = [own, other].map(|level| refdata.worth_of(level) as f32);
    let part = if is_trader { 0.5 } else { 1.0 };
    let learnt = other * (other / own).clamp(0.5, 1.5) * part;
    (learnt as u64).max(1)
}
