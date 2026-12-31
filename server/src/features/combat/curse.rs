//! The curses: they come on all whom a skill reaches, which hits nobody itself ([`lay`]). And
//! the turns of these and of the auras that strike ([`buff::turns`]), and of what strikes from
//! the ground ([`fields`]): each is a hit of the row of its own on whom the curse is, or around
//! who has the aura, or around where it lies, with all that a hit does, but it costs nothing
//! and is told by itself.

use packets::agent::ingame::{DamageContent, SkillEvent};
use packets::Packet;

use super::attack::{self, resolve, seeing_both};
use super::blow::{self, Toll};
use super::{ailment, stone, target};
use crate::features::buff::api as buff;
use crate::refdata::AttackSkill;
use crate::registrar::Registrar;
use crate::skill_object::LOOKS;
use crate::tick::{steps, Stage};
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.timer(Stage::Combat, step);
}

/// The curse of `skill`, if it has one, comes on all whom that reaches from `by` on `target`:
/// who these are.
pub(super) fn lay(
    world: &mut World,
    by: u32,
    target: Option<u32>,
    skill: &AttackSkill,
) -> Vec<u32> {
    let Some(curse) = skill.curse else {
        return Vec::new();
    };
    let reached = attack::reached(world, by, target, skill, None).into_iter();
    let reached: Vec<u32> = reached.map(|(uid, ..)| uid).collect();
    for uid in &reached {
        match curse.stone {
            Some(_) => stone::turn(world, by, skill, *uid),
            None => buff::curse(world, by, skill, *uid),
        }
    }
    reached
}

/// Each step: the hits of the curses and auras whose turn it is, and of what lies on the ground.
fn step(world: &mut World) {
    for (uid, on, id) in buff::turns(world) {
        let Some(skill) = turn(world, uid, on, id) else {
            continue;
        };
        let hits = match world.monster(uid).is_some() {
            true => blow::hits(world, uid, on, &skill),
            false => attack::hits(world, uid, on, &skill, None),
        };
        land(world, uid, on, &skill, hits);
    }
    if world.steps().is_multiple_of(LOOKS) {
        fields(world);
    }
}

/// What the hits of `skill` of `uid` do, on `on` or on those around: they are told (0xB0BC) if
/// there are any [F OpenVSRO, e404152d5].
fn land(
    world: &mut World,
    uid: u32,
    on: Option<u32>,
    skill: &AttackSkill,
    (damage, tolls): (DamageContent, Vec<(u32, Toll)>),
) {
    if tolls.is_empty() {
        return;
    }
    let turn = SkillEvent::Pulse {
        source: uid,
        ref_skill_id: skill.cast.skill,
        damage,
    };
    let seeing = seeing_both(world, uid, on);
    world.broadcast(&seeing, Packet::SkillEvent(turn));
    match world.monster(uid).is_some() {
        true => blow::landed(world, uid, skill, tolls),
        false => attack::landed(world, uid, skill, tolls),
    }
}

/// What lies on the ground strikes the foes of its caster that are near, if there are any: as
/// soon as one comes, and again no sooner than its row says ([`RefData::pulse`])
/// [F OpenVSRO, e404152d5].
///
/// [`RefData::pulse`]: crate::refdata::RefData::pulse
fn fields(world: &mut World) {
    let now = world.steps();
    let ready = world
        .skill_objects()
        .filter(|(_, object)| object.strikes_at <= now);
    let ready: Vec<_> = ready.map(|(uid, object)| (uid, *object)).collect();
    for (uid, object) in ready {
        let caster = object.caster;
        // What struck before it may just have killed who cast it.
        let pulse = world.refdata().pulse(object.skill);
        let Some((every_ms, skill)) = pulse.filter(|_| ailment::lives(world, caster)) else {
            continue;
        };
        let reached = attack::reached_from(world, caster, &skill, object.position);
        if reached.is_empty() {
            continue;
        }
        let hits = attack::hits_on(world, caster, reached, &skill, None);
        land(world, caster, None, &skill, hits);
        if let Some(object) = world.skill_object_mut(uid) {
            object.strikes_at = now + steps(every_ms);
        }
    }
}

/// What a turn of `id` hits with, a curse of `uid` on `target` or else an aura around `uid`,
/// if it can.
fn turn(world: &World, uid: u32, target: Option<u32>, id: u32) -> Option<AttackSkill> {
    let Some(target) = target else {
        // The turn of another aura may just have killed who has this one.
        let there = ailment::lives(world, uid);
        let (_, skill) = world.refdata().pulse(id).filter(|_| there)?;
        return Some(skill);
    };
    target::aim(world, uid, target, Some(id))?;
    let skill = resolve(world, uid, Some(id))?;
    // Its area told whom the curse came on.
    Some(AttackSkill {
        area: None,
        ..skill
    })
}
