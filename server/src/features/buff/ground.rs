//! A buff that lies on the ground where it was cast and is on who stands there, a foe of its
//! caster too.
//!
//! Idea: what lies there is an object of the world, which clients see like any other
//! ([`SkillObject`]). It looks around it every 0.3 s, gives its buff to who came in and
//! takes it from who went out. When its time is up it goes, and the buff with it, and also
//! when its caster is dead or has left the world [F OpenVSRO, e404152d5].

use std::collections::BTreeMap;

use super::cast::{all, end, give, place, Active};
use crate::refdata::Buff;
use crate::sight;
use crate::skill_object::SkillObject;
use crate::tick::steps;
use crate::walk::air_distance;
use crate::world::World;

/// How many steps pass before it looks around it again, 0.3 s.
const LOOKS: u64 = 9;

/// `buff` of the character `uid` lies where that one stands from here.
pub(super) fn lay(world: &mut World, uid: u32, buff: &Buff) {
    let caster = world.player(uid).expect("it cast it");
    world.add_skill_object(SkillObject {
        skill: buff.cast.skill,
        caster: uid,
        position: caster.character.position,
        ends: world.steps() + buff.dura_ms.map_or(0, steps),
    });
}

pub(super) fn step(world: &mut World) {
    let now = world.steps();
    if !now.is_multiple_of(LOOKS) {
        return;
    }
    // Whom each of them has its buff on.
    let mut held: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (who, buff) in all(world) {
        if let Some((object, 0)) = buff.of {
            held.entry(object).or_default().push(who);
        }
    }
    let objects = world.skill_objects().map(|(uid, object)| (uid, *object));
    for (uid, object) in objects.collect::<Vec<_>>() {
        let buff = world.refdata().buff(object.skill);
        let Some((buff, area)) = buff.and_then(|buff| Some((buff, buff.area?))) else {
            continue;
        };
        let caster = world.player(object.caster);
        let over = object.ends <= now || caster.is_none_or(|p| p.character.hp == 0);
        let squares = sight::around(object.position, area.radius);
        let near = squares.flat_map(|square| world.players_in(square));
        let inside = near.map(|(who, _)| who).filter(|who| {
            let character = &world.player(*who).expect("it is there").character;
            let far = air_distance(object.position, character.position);
            !over && character.hp > 0 && far <= area.radius
        });
        let inside: Vec<u32> = inside.collect();
        let held = held.remove(&uid).unwrap_or_default().into_iter();
        let (stay, gone): (Vec<u32>, Vec<u32>) = held.partition(|who| inside.contains(who));
        for who in gone {
            end(world, who, |b: &Active| b.of == Some((uid, 0)));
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
