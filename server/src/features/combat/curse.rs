//! The turns of the curses ([`buff::turns`]): each is a hit of the curse's own row on whom it
//! is on, with all that a hit does, but it costs nothing and is told by itself.

use packets::agent::ingame::SkillEvent;
use packets::Packet;

use super::attack::{hits, landed, resolve, seeing_both};
use super::target;
use crate::features::buff::api as buff;
use crate::refdata::AttackSkill;
use crate::registrar::Registrar;
use crate::tick::Stage;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.timer(Stage::Combat, step);
}

/// Each step: the hits of the curses whose turn it is (0xB0BC) [F OpenVSRO, e404152d5].
fn step(world: &mut World) {
    for (uid, target, skill) in buff::turns(world) {
        let there = target::aim(world, uid, target, Some(skill)).is_some();
        let Some(skill) = resolve(world, uid, Some(skill)).filter(|_| there) else {
            continue;
        };
        // Its area told whom the curse came on.
        let skill = AttackSkill {
            area: None,
            ..skill
        };
        let (damage, tolls) = hits(world, uid, Some(target), &skill, None);
        let turn = SkillEvent::Pulse {
            source: uid,
            ref_skill_id: skill.cast.skill,
            damage,
        };
        let both = seeing_both(world, uid, Some(target));
        world.broadcast(&both, Packet::SkillEvent(turn));
        landed(world, uid, &skill, tolls);
    }
}
