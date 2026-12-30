//! Hits that throw: one with `'ko'` knocks down, one with `'kb'` pushes back. Who is hit so
//! slides away from the attacker and does nothing for a while; who was knocked down lies on
//! the ground then, where only some skills reach it ([`taken`]). The hit alone tells where it
//! slid to, and each client lets it get up by itself [F OpenVSRO, e404152d5].

use std::collections::BTreeMap;

use packets::agent::ingame::{HitEffect, SkillPartDamage, HIT_ARM_BACK, HIT_ARM_DOWN};

use super::ailment::hold;
use super::damage::Fall;
use super::target;
use crate::features::movement::api::{motion, Motion};
use crate::registrar::Registrar;
use crate::sight;
use crate::tick::steps;
use crate::walk::in_world;
use crate::world::World;

/// The motions of who lies and of who was pushed back, by their numbers in the dimension
/// `movement` of `server/data/msgfilter.tsv`.
const MOTION_LYING: u8 = 8;
const MOTION_PUSHED: u8 = 16;

/// How far a hit throws whom it knocks down, in world units [F OpenVSRO, e404152d5].
const FAR: f32 = 20.0;

/// The most that the chance to knock down comes to, in percent [F OpenVSRO, e404152d5].
const MOST: i64 = 75;

/// How much longer one lies than its model takes to recover and the skill lasts, in ms
/// [F OpenVSRO, e404152d5].
const LONGER_MS: u32 = 500;

/// For how long who is pushed back does nothing, in ms [F OpenVSRO, e404152d5].
const PUSHED_MS: u32 = 2_000;

/// How each monster or character was thrown ([`Fall::arm`]), and the step until which it does
/// nothing.
#[derive(Default)]
struct Thrown(BTreeMap<u32, (u8, u64)>);

pub(super) fn register(r: &mut Registrar) {
    r.state::<Thrown>();
    r.dimension("movement", |world, uid| match thrown(world, uid) {
        Some(HIT_ARM_DOWN) => MOTION_LYING,
        Some(_) => MOTION_PUSHED,
        None => 0,
    });
    r.on_leave(rise);
}

/// How `uid` was thrown ([`Fall::arm`]), while that lasts.
pub(super) fn thrown(world: &World, uid: u32) -> Option<u8> {
    let (arm, until) = world.state::<Thrown>().0.get(&uid)?;
    (world.steps() < *until).then_some(*arm)
}

/// Whether `uid` lies on the ground.
pub(super) fn lies(world: &World, uid: u32) -> bool {
    thrown(world, uid) == Some(HIT_ARM_DOWN)
}

/// What `uid` takes of a hit of `by` with `skill`, in percent, if that reaches it: a
/// character reaches who lies only with `'da'`, which says how much, and nobody else with
/// `'reqc'` 1. No blow of a monster or a companion looks at that [F OpenVSRO, e404152d5].
pub(super) fn taken(world: &World, by: u32, uid: u32, skill: Option<u32>) -> Option<u32> {
    if world.player(by).is_none() {
        return Some(100);
    }
    let row = skill.and_then(|skill| world.refdata().skill(skill));
    let first = |key| row.and_then(|row| row.param_after(key));
    if lies(world, uid) {
        return u32::try_from(first("da")?).ok();
    }
    let wants_lying = first("reqc").is_some_and(|wants| wants & 1 != 0);
    (!wants_lying).then_some(100)
}

/// `uid` lies no more: it died or left.
pub(super) fn rise(world: &mut World, uid: u32) {
    world.state_mut::<Thrown>().0.remove(&uid);
}

/// How a hit of `by` with `skill` may throw `uid`: nobody in the saddle or sitting, no mount
/// under its rider, no model whose `Knockdown` does not have the bit for it, and down nobody
/// who lies. The first argument of `'ko'` is the level at which the chance is the second, in
/// percent; those of `'kb'` are the chance and how far. The original slides through walls,
/// where here one ends the way, and it pushes back who rides or sits as well.
pub(super) fn fall(world: &World, by: u32, uid: u32, skill: u32) -> Option<Fall> {
    let refdata = world.refdata();
    let row = refdata.skill(skill)?;
    let (down, back) = (row.param("ko"), row.param("kb"));
    down.or(back)?;
    let (model, walk, at) = if let Some(monster) = world.monster(uid) {
        (monster.ref_id, monster.walk, monster.position)
    } else if let Some(companion) = world.companion(uid) {
        (companion.ref_id, companion.walk, companion.position)
    } else {
        let sits = matches!(motion(world, uid), Motion::Sits | Motion::Changes);
        let player = world.player(uid).filter(|_| !sits && !world.rides(uid))?;
        let character = &player.character;
        (character.ref_id, player.walk, character.position)
    };
    let at = refdata.ground.place(walk, at);
    let body = refdata.row(model)?;
    let (arm, chance, far, lasts_ms) = match (down, back) {
        (Some(&[level, percent]), _) if !lies(world, uid) => {
            let its_level = i64::from(target::level(world, uid));
            let chance = 2 * level * percent / (its_level + level).max(1);
            let lies_ms = body.knockdown_recover_ms()? + row.action_duration_ms() + LONGER_MS;
            (HIT_ARM_DOWN, chance.min(MOST), FAR, lies_ms)
        }
        (_, Some(&[percent, far])) if body.can_be_pushed() => {
            (HIT_ARM_BACK, percent, far as f32, PUSHED_MS)
        }
        _ => return None,
    };
    let (from, _) = target::at(world, by)?;
    let (from, here) = (in_world(from), in_world(at));
    let away = (here.z - from.z).atan2(here.x - from.x);
    let to = refdata.ground.beside(at, away, far);
    Some(Fall {
        arm,
        chance: chance.clamp(0, 100) as i32,
        to: to.unwrap_or_else(|before_wall| before_wall),
        lasts_ms,
    })
}

/// Throws `uid` as `fall` says, if one of the `hits` that it took does.
pub(super) fn throw(world: &mut World, uid: u32, fall: Option<Fall>, hits: &[SkillPartDamage]) {
    let throws = |hit: &SkillPartDamage| matches!(hit.effect, HitEffect::Displaced { .. });
    if let Some(fall) = fall.filter(|_| hits.iter().any(throws)) {
        fell(world, uid, fall);
    }
}

/// A hit threw `uid`. A character breaks off what it does. The original only takes the
/// target from whoever attacks one that lies; that a monster does nothing then is [S].
pub(super) fn fell(world: &mut World, uid: u32, fall: Fall) {
    let now = world.steps();
    let until = now + steps(fall.lasts_ms);
    hold(world, uid, until);
    sight::put(world, uid, fall.to);
    let thrown = &mut world.state_mut::<Thrown>().0;
    thrown.retain(|_, (_, until)| *until > now);
    thrown.insert(uid, (fall.arm, until));
}
