//! The curses: they come on all whom a skill reaches, which hits nobody itself ([`lay`]). And
//! the turns of these and of the auras that strike ([`buff::turns`]): each is a hit of
//! the row of its own on whom the curse is, or around who has the aura, with all that a hit
//! does, but it costs nothing and is told by itself.

use packets::agent::ingame::SkillEvent;
use packets::Packet;

use super::attack::{self, resolve, seeing_both};
use super::{ailment, blow, stone, target};
use crate::features::buff::api as buff;
use crate::refdata::AttackSkill;
use crate::registrar::Registrar;
use crate::tick::Stage;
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

/// Each step: the hits of the curses and auras whose turn it is (0xB0BC). Nobody is told of
/// an aura that hits nobody [F OpenVSRO, e404152d5].
fn step(world: &mut World) {
    for (uid, on, id) in buff::turns(world) {
        let Some(skill) = turn(world, uid, on, id) else {
            continue;
        };
        let is_monster = world.monster(uid).is_some();
        let (damage, tolls) = match is_monster {
            true => blow::hits(world, uid, on, &skill),
            false => attack::hits(world, uid, on, &skill, None),
        };
        if tolls.is_empty() {
            continue;
        }
        let turn = SkillEvent::Pulse {
            source: uid,
            ref_skill_id: id,
            damage,
        };
        let seeing = seeing_both(world, uid, on);
        world.broadcast(&seeing, Packet::SkillEvent(turn));
        match is_monster {
            true => blow::landed(world, uid, &skill, tolls),
            false => attack::landed(world, uid, &skill, tolls),
        }
    }
}

/// What a turn of `id` hits with, a curse of `uid` on `target` or else an aura around `uid`,
/// if it can.
fn turn(world: &World, uid: u32, target: Option<u32>, id: u32) -> Option<AttackSkill> {
    let Some(target) = target else {
        // The turn of another aura may just have killed who has this one.
        let there = ailment::lives(world, uid);
        return world.refdata().pulse(id).filter(|_| there);
    };
    target::aim(world, uid, target, Some(id))?;
    let skill = resolve(world, uid, Some(id))?;
    // Its area told whom the curse came on.
    Some(AttackSkill {
        area: None,
        ..skill
    })
}
