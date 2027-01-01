//! Curses: attacks that hit nobody themselves, but are on each of their targets for a time
//! ([`Curse`]).
//!
//! Idea: a curse is a buff like any other ([`give`]), so it is shown, runs out and takes from
//! the values of who has it as these do. One with turns ties its caster to its target like a
//! link, and what a turn deals is a hit like any other, which is the combat's. The auras that
//! strike have turns too ([`turns`]).
//!
//! [`Curse`]: crate::refdata::Curse

use super::cast::{all, end, give, on, place, running, tied, Active, HELD, TOO_MANY};
use crate::boosts::Boosts;
use crate::refdata::{AttackSkill, Buff, Link};
use crate::tick::{steps, STEPS_PER_SECOND};
use crate::world::World;

/// The curse `skill` as it is on its targets. One with turns belongs to no group, for it
/// takes the place of none [F OpenVSRO, e404152d5].
fn on_targets(world: &World, skill: &AttackSkill) -> Option<Buff> {
    let curse = skill.curse?;
    let row = world.refdata().skill(skill.cast.skill)?;
    let link = Link {
        kind: 0,
        range: 0.0,
        most: 0,
    };
    let turns = curse.turns.is_some();
    let longer_ms = curse.lasts_ms - row.duration_ms()?;
    Some(Buff {
        cast: skill.cast,
        group_id: if turns { 0 } else { row.group_id() },
        level: row.basic_level(),
        dura_ms: Some(curse.lasts_ms),
        longer_ms: row.carries("DTDR").then_some(longer_ms),
        stays: row.param("nbuf").is_some(),
        link: curse.traces.or((turns || curse.baits).then_some(link)),
        curse: Some(curse),
        boosts: Boosts::of(row),
        ..Buff::default()
    })
}

/// Why `uid` may not put the curse `skill` on `target`, if it may not: no link may tie the two
/// ([`tied`]), or that has a stronger one of its group. One with turns it may not have from
/// `uid` already, nor as many others as it may have [F OpenVSRO, e404152d5].
pub(crate) fn refused(world: &World, uid: u32, skill: &AttackSkill, target: u32) -> Option<u16> {
    let buff = on_targets(world, skill)?;
    let Some(turns) = skill.curse?.turns else {
        let tied = tied(world, uid, &buff, Some(target));
        return tied.or_else(|| place(world, target, &buff).err());
    };
    let turns_too = |b: &Active| b.buff.curse.is_some_and(|curse| curse.turns.is_some());
    let there = |b: &&Active| b.to == Some(target) && turns_too(b);
    let there = running(world, uid).iter().filter(there);
    let there: Vec<u32> = there.map(|b| b.buff.cast.skill).collect();
    if there.contains(&skill.cast.skill) {
        return Some(HELD);
    }
    (there.len() >= turns.most).then_some(TOO_MANY)
}

/// The curse `skill` of `uid` is on `target` from here, unless it may not be ([`refused`]). One
/// that baits takes the place of any other that does [F OpenVSRO, e404152d5].
pub(crate) fn curse(world: &mut World, uid: u32, skill: &AttackSkill, target: u32) {
    let free = refused(world, uid, skill, target).is_none();
    if let Some(buff) = on_targets(world, skill).filter(|_| free) {
        if skill.curse.is_some_and(|curse| curse.baits) {
            end(world, target, baits);
        }
        give(world, uid, &buff, (target, 0), None);
    }
}

/// The curses, and the auras that strike ([`Buff::pulse_ms`]), whose turn is in this step:
/// whose it is, on whom, nobody for an aura, and the skill. The first is as soon as they run,
/// for an aura in the next step, as a monster has it only after the turns of this one.
pub(crate) fn turns(world: &World) -> Vec<(u32, Option<u32>, u32)> {
    let now = world.steps();
    let steps = |ms: u32| u64::from(ms) * STEPS_PER_SECOND / 1000;
    let turn = |uid, b: &Active| {
        let ran = now - b.since;
        let curse = || b.buff.curse.filter(|_| b.to.is_some())?.turns;
        let (every_ms, ran) = match b.buff.pulse_ms {
            Some(every_ms) => (every_ms, ran.checked_sub(1)?),
            None => (curse()?.every_ms, ran),
        };
        let due = ran < steps(b.buff.dura_ms?) && ran.is_multiple_of(steps(every_ms));
        due.then_some((uid, b.to, b.buff.cast.skill))
    };
    all(world).filter_map(|(uid, b)| turn(uid, b)).collect()
}

/// Whom alone `uid` can aim at, if a curse baits it ([`Curse::baits`]).
///
/// [`Curse::baits`]: crate::refdata::Curse::baits
pub(crate) fn baited(world: &World, uid: u32) -> Option<u32> {
    on(world, uid).find(|b| baits(b)).map(|b| b.by)
}

fn baits(b: &Active) -> bool {
    b.to.is_none() && b.buff.curse.is_some_and(|curse| curse.baits)
}

/// Whether a curse has turned `uid` to stone ([`Stone`]).
///
/// [`Stone`]: crate::refdata::Stone
pub(crate) fn petrified(world: &World, uid: u32) -> bool {
    let is_stone = |b: &Active| b.buff.curse.is_some_and(|curse| curse.stone.is_some());
    on(world, uid).any(is_stone)
}

/// Who is a stone and loses HP to its curse in this step: who that is, who cursed it, with
/// which skill, and how much in percent of its most HP.
pub(crate) fn stones(world: &World) -> Vec<(u32, u32, u32, u32)> {
    let now = world.steps();
    let loses = |(uid, b): (u32, &Active)| {
        let stone = b.buff.curse?.stone?;
        let ran = (now - b.since).checked_sub(steps(stone.first_ms))?;
        let takes = ran.is_multiple_of(steps(stone.every_ms));
        takes.then_some((uid, b.by, b.buff.cast.skill, stone.percent))
    };
    all(world).filter_map(loses).collect()
}
