//! The traps: one lies where it was cast until an enemy of its caster comes near ([`step`]).
//!
//! Idea: a trap is what a skill leaves on the ground ([`SkillObject`]), so clients see it like
//! any other there, and it goes with its time or its caster as the buffs that lie there do. Who
//! springs it takes a hit of its caster, others around it less, and then it is gone
//! [F OpenVSRO, e404152d5].
//!
//! [`SkillObject`]: crate::skill_object::SkillObject

use packets::agent::ingame::SkillEvent;
use packets::Packet;

use super::{ailment, attack, target};
use crate::registrar::Registrar;
use crate::skill_object::LOOKS;
use crate::tick::Stage;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.timer(Stage::Combat, step);
}

/// Every trap looks for the first enemy that is near enough to spring it. The area it strikes
/// is around itself; the original takes that around the caster, so that whoever steps on the
/// trap is spared if another enemy stands there [F OpenVSRO, e404152d5].
fn step(world: &mut World) {
    let now = world.steps();
    if !now.is_multiple_of(LOOKS) {
        return;
    }
    let objects = world.skill_objects().map(|(uid, object)| (uid, *object));
    let ready = objects.filter(|(_, object)| object.strikes_at <= now);
    for (uid, object) in ready.collect::<Vec<_>>() {
        let caster = object.caster;
        // What went off before it may just have killed who cast it.
        let trap = world.refdata().trap(object.skill);
        let Some((radius, skill)) = trap.filter(|_| ailment::lives(world, caster)) else {
            continue;
        };
        let near = |radius| target::near(world, caster, object.skill, object.position, radius);
        let (Some(first), Some(area)) = (near(radius).next(), skill.area) else {
            continue;
        };
        let others = near(area.radius).filter(|other| *other != first);
        let mut share = 100;
        let reached = std::iter::once(first).chain(others).take(area.most);
        let reached = reached.map(|other| {
            let takes = share;
            share = share * area.share / 100;
            (other, takes, false)
        });
        let reached = reached.collect();
        let (damage, tolls) = attack::hits_on(world, caster, reached, &skill, None);
        let struck = SkillEvent::Object {
            object: uid,
            damage,
        };
        world.broadcast(&world.observers(uid), Packet::SkillEvent(struck));
        attack::landed(world, caster, &skill, tolls);
        world.remove_skill_object(uid);
    }
}
