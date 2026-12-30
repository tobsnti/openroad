//! The snares of quests: a tool that lies on the ground until a monster steps into it.
//!
//! Idea: a snare is what a skill leaves on the ground ([`SkillObject`]). It looks around it every
//! 0.3 s. A living monster that the skill is for springs it, unless it fights someone else than
//! who laid it. What comes of that is the tool's ([`super::tools`]), and only if something does
//! the monster is gone, which is no death. In a snare for a trial ([`super::trial`]) it stands
//! still for a while instead. The snare goes in any case, and also when its time is up or its
//! owner dead, too far away or on its way to another place. Nobody has two of them
//! [F OpenVSRO, e404152d5].

use packets::agent::pet::MonsterCaught;
use packets::Packet;

use super::{tools, trial};
use crate::features::combat::api::hold;
use crate::monster::Monster;
use crate::refdata::Snare;
use crate::registrar::Registrar;
use crate::sight;
use crate::skill_object::SkillObject;
use crate::store::Position;
use crate::tick::{steps, Stage};
use crate::walk::air_distance;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.timer(Stage::Timers, look);
    r.on_leave(leaves);
}

/// How many steps pass before a snare looks around it again, 0.3 s.
const LOOKS: u64 = 9;

/// How many times as far as it reaches a snare must be from every monster when it is laid
/// [F OpenVSRO, e404152d5].
const CLEAR: f32 = 5.0;

/// What the client shows of a place where no snare can lie, for another one is there or a
/// monster too near [V PK2].
const TAKEN: &str = "UIIT_MSG_QUEST_ERR_CANNOT_MAKE_TRAP";
const WATCHED: &str = "UIIT_MSG_QUEST_ERR_CANNOT_MAKE_TRAP_EXIST_MONSTER";

/// The skill of the `item`, and the snare that it lays, if it does.
fn of(world: &World, item: u32) -> Option<(u32, Snare)> {
    let skill = world.refdata().skill_of_item(item)?;
    Some((skill, world.refdata().snare(skill)?))
}

/// Whether the character `uid` can lay the snare of the `item` where it stands, or the key of
/// what its client shows. Any other item can be used anywhere.
pub(super) fn fits(world: &World, uid: u32, item: u32) -> Result<(), &'static str> {
    let (Some((skill, snare)), Some(player)) = (of(world, item), world.player(uid)) else {
        return Ok(());
    };
    let here = player.character.position;
    let taken = world.skill_objects().any(|(_, object)| {
        let own = object.caster == uid && object.skill == skill;
        own || air_distance(here, object.position) <= snare.radius
    });
    if taken {
        return Err(TAKEN);
    }
    match monsters(world, here, CLEAR * snare.radius).next() {
        Some(_) => Err(WATCHED),
        None => Ok(()),
    }
}

/// The character `uid` lays the snare of the `item` where it stands, if the item has one.
pub(super) fn lay(world: &mut World, uid: u32, item: u32) -> bool {
    let (Some((skill, snare)), Some(player)) = (of(world, item), world.player(uid)) else {
        return false;
    };
    world.add_skill_object(SkillObject {
        skill,
        caster: uid,
        position: player.character.position,
        ends: world.steps() + steps(snare.lasts_ms),
    });
    true
}

/// Every snare looks around it.
fn look(world: &mut World) {
    let now = world.steps();
    if !now.is_multiple_of(LOOKS) {
        return;
    }
    let refdata = world.refdata();
    let snares = world.skill_objects().filter_map(|(uid, object)| {
        let snare = refdata.snare(object.skill)?;
        Some((uid, *object, snare))
    });
    for (uid, object, snare) in snares.collect::<Vec<_>>() {
        let owner = world.player(object.caster);
        let held = owner.is_some_and(|owner| {
            let far = air_distance(object.position, owner.character.position);
            !owner.dead && now < object.ends && far <= snare.leash
        });
        if !held {
            world.remove_skill_object(uid);
            continue;
        }
        let prey = monsters(world, object.position, snare.radius).find(|(monster, its)| {
            let foe = world.foe_of(*monster);
            its.hp > 0
                && snare.monsters.contains(&its.ref_id)
                && foe.is_none_or(|foe| foe == object.caster)
        });
        if let Some(monster) = prey.map(|(monster, _)| monster) {
            spring(world, uid, &object, monster);
        }
    }
}

/// The character `uid` leaves its place, where its snares do not stay without it.
fn leaves(world: &mut World, uid: u32) {
    let refdata = world.refdata();
    let own = world
        .skill_objects()
        .filter(|(_, object)| object.caster == uid && refdata.snare(object.skill).is_some());
    for snare in own.map(|(snare, _)| snare).collect::<Vec<_>>() {
        world.remove_skill_object(snare);
    }
}

/// The `monster` stepped into the snare `uid`. In one for a trial it only stands still for a while.
fn spring(world: &mut World, uid: u32, object: &SkillObject, monster: u32) {
    if let Some(stands) = trial::stands(world, object.caster, object.skill) {
        world.remove_skill_object(uid);
        return hold(world, monster, world.steps() + steps(stands));
    }
    let caught = tools::sprung(world, object.caster, object.skill);
    if caught {
        // The client shows what the skill of the snare does, so this comes before that is gone.
        let caught = MonsterCaught {
            skill_object: uid,
            monster,
        };
        world.broadcast(&world.observers(monster), Packet::MonsterCaught(caught));
    }
    world.remove_skill_object(uid);
    if caught {
        world.dismiss(monster);
    }
}

/// The monsters at most `reach` from `here`, and their unique ids.
fn monsters(
    world: &World,
    here: Position,
    reach: f32,
) -> impl Iterator<Item = (u32, &Monster)> + '_ {
    let placed = sight::around(here, reach).flat_map(move |square| world.placed_in(square));
    placed.filter_map(move |uid| {
        let monster = world.monster(*uid)?;
        (air_distance(here, monster.position) <= reach).then_some((*uid, monster))
    })
}
