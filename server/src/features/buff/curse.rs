//! Curses: attacks that tie their caster to each of their targets and hit it again and
//! again ([`Curse`]).
//!
//! Idea: both ends are buffs like those of any link ([`give`]), so they are shown, run out
//! and end with each other as these do. What a turn deals is a hit like any other, which
//! is the combat's.
//!
//! [`Curse`]: crate::refdata::Curse

use super::cast::{all, give, running, Active, HELD, TOO_MANY};
use crate::refdata::{AttackSkill, Buff, Link};
use crate::tick::STEPS_PER_SECOND;
use crate::world::World;

/// Why `uid` may not put the curse `skill` on `target`, if it may not: that has it from
/// `uid`, or as many others as it may have [F OpenVSRO, e404152d5].
pub(crate) fn refused(world: &World, uid: u32, skill: &AttackSkill, target: u32) -> Option<u16> {
    let curse = skill.curse?;
    let there = |b: &&Active| b.to == Some(target) && b.buff.curse.is_some();
    let there = running(world, uid).iter().filter(there);
    let there: Vec<u32> = there.map(|b| b.buff.cast.skill).collect();
    if there.contains(&skill.cast.skill) {
        return Some(HELD);
    }
    (there.len() >= curse.most).then_some(TOO_MANY)
}

/// The curse `skill` of `uid` is on `target` from here, unless it may not be ([`refused`]).
/// It belongs to no group, for a curse takes the place of none [F OpenVSRO, e404152d5].
pub(crate) fn curse(world: &mut World, uid: u32, skill: &AttackSkill, target: u32) {
    if refused(world, uid, skill, target).is_some() {
        return;
    }
    let buff = Buff {
        cast: skill.cast,
        dura_ms: skill.curse.map(|curse| curse.lasts_ms),
        link: Some(Link {
            range: 0.0,
            most: 0,
        }),
        curse: skill.curse,
        ..Buff::default()
    };
    give(world, uid, &buff, (target, 0), None);
}

/// The curses whose turn is in this step, the first as soon as they run: whose it is, on
/// whom, and the skill.
pub(crate) fn turns(world: &World) -> Vec<(u32, u32, u32)> {
    let now = world.steps();
    let steps = |ms: u32| u64::from(ms) * STEPS_PER_SECOND / 1000;
    let turn = |b: &Active| {
        let ran = now - b.since;
        let due = |every| ran.is_multiple_of(steps(every));
        let curse = b.buff.curse;
        curse.is_some_and(|curse| due(curse.every_ms) && ran < steps(curse.lasts_ms))
    };
    let of_casters = all(world).filter(|(_, b)| turn(b));
    let turns = of_casters.filter_map(|(uid, b)| Some((uid, b.to?, b.buff.cast.skill)));
    turns.collect()
}
