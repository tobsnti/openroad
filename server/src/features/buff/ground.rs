//! A buff that lies on the ground where it was cast and is on who stands there, a foe of its
//! caster too.
//!
//! Idea: what lies there is an object of the world, which clients see like any other
//! ([`SkillObject`]). It looks around it every 0.3 s, gives its buff to who came in and
//! takes it from who went out. When its time is up it goes, and the buff with it, and also
//! when its caster is dead or has left the world. What strikes who comes near
//! ([`Buff::pulse_ms`]) gives them nothing: a fight says what it does [F OpenVSRO, e404152d5].

use super::cast::{all, end, give, place, Active};
use crate::refdata::Buff;
use crate::skill_object::{SkillObject, LOOKS};
use crate::tick::steps;
use crate::walk::air_distance;
use crate::world::World;

/// `buff` of the character `uid` lies where that one stands from here.
pub(super) fn lay(world: &mut World, uid: u32, buff: &Buff) {
    let caster = world.player(uid).expect("it cast it");
    world.add_skill_object(SkillObject {
        skill: buff.cast.skill,
        caster: uid,
        position: caster.character.position,
        ends: world.steps() + buff.dura_ms.map_or(0, steps),
        strikes_at: 0,
    });
}

pub(super) fn step(world: &mut World) {
    let now = world.steps();
    if !now.is_multiple_of(LOOKS) {
        return;
    }
    let objects = world.skill_objects().map(|(uid, object)| (uid, *object));
    for (uid, object) in objects.collect::<Vec<_>>() {
        let buff = world.refdata().buff(object.skill);
        let Some((buff, area)) = buff.and_then(|buff| Some((buff, buff.area?))) else {
            continue;
        };
        let caster = world.player(object.caster);
        let over = object.ends <= now || caster.is_none_or(|p| p.character.hp == 0);
        let gives = !over && buff.pulse_ms.is_none();
        let inside = world.players().filter(|(_, p)| {
            let far = air_distance(object.position, p.character.position);
            gives && p.character.hp > 0 && far <= area.radius
        });
        let inside: Vec<u32> = inside.map(|(who, _)| who).collect();
        let of = Some((uid, 0));
        let on = all(world).filter(|(_, b)| b.of == of).map(|(who, _)| who);
        let (stay, gone): (Vec<u32>, Vec<u32>) = on.partition(|who| inside.contains(who));
        for who in gone {
            end(world, who, |b: &Active| b.of == of);
        }
        for who in inside {
            // It takes no place of another, not even of one of its own group.
            if !stay.contains(&who) && place(world, who, &buff) == Ok(None) {
                give(world, uid, &buff, (who, 100), Some(0));
            }
        }
        if over {
            world.remove_skill_object(uid);
        }
    }
}
