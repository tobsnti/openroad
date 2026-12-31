//! A buff that lies on the ground where it was cast and is on who stands there, a foe of its
//! caster too. The buff of a flag or a structure is only for the guild that it is of.
//!
//! Idea: what lies there is an object of the world, which clients see like any other
//! ([`SkillObject`]). It looks around it every 0.3 s, gives its buff to who came in and
//! takes it from who went out. When its time is up it goes, and the buff with it, and also
//! when its caster is dead, has left the world or lost their end of the link to it. What
//! strikes who comes near ([`Buff::strikes`]) gives them nothing: a fight says what it does
//! [F OpenVSRO, e404152d5].

use std::collections::BTreeMap;

use super::cast::{all, end, give, place, running, tie, Active};
use crate::refdata::Buff;
use crate::sight;
use crate::skill_object::{SkillObject, LOOKS};
use crate::tick::steps;
use crate::walk::air_distance;
use crate::world::World;

/// `buff` of the character `uid` lies where that one stands from here, tied to them if it has
/// a link.
pub(super) fn lay(world: &mut World, uid: u32, buff: &Buff) {
    let caster = world.player(uid).expect("it cast it");
    let object = world.add_skill_object(SkillObject {
        skill: buff.cast.skill,
        caster: uid,
        guild: None,
        position: caster.character.position,
        ends: world.steps() + buff.dura_ms.map_or(0, steps),
        // Clients see it first, for a trap is gone with its strike.
        strikes_at: world.steps() + LOOKS,
    });
    if buff.link.is_some() {
        let instance = world.next_action();
        tie(world, uid, buff, instance, object);
    }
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
        // Whoever has laid one for a guild says when it is over.
        let dead = object.guild.is_none() && caster.is_none_or(|p| p.character.hp == 0);
        let mut ends = running(world, object.caster).iter().filter_map(|b| b.to);
        let loose = buff.link.is_some() && !ends.any(|to| to == uid);
        let over = object.ends <= now || dead || loose;
        let gives = !over && !buff.strikes();
        let is_for = |who| object.guild.is_none() || world.guild_of(who) == object.guild;
        let squares = sight::around(object.position, area.radius);
        let near = squares.flat_map(|square| world.players_in(square));
        let inside = near.map(|(who, _)| who).filter(|who| {
            let character = &world.player(*who).expect("it is there").character;
            let far = air_distance(object.position, character.position);
            gives && character.hp > 0 && far <= area.radius && is_for(*who)
        });
        let mut inside: Vec<u32> = inside.collect();
        // If there is not room for all, the squares do not say who gets it.
        inside.sort_unstable();
        let held = held.remove(&uid).unwrap_or_default().into_iter();
        let (stay, gone): (Vec<u32>, Vec<u32>) = held.partition(|who| inside.contains(who));
        for who in gone {
            end(world, who, |b: &Active| b.of == Some((uid, 0)));
        }
        let mut left = area.most.saturating_sub(stay.len());
        for who in inside {
            // It takes no place of another, not even of one of its own group.
            if left > 0 && !stay.contains(&who) && place(world, who, &buff) == Ok(None) {
                give(world, uid, &buff, (who, 100), Some(0));
                left -= 1;
            }
        }
        if over {
            world.remove_skill_object(uid);
        }
    }
}
