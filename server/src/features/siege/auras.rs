//! What a flag does for its guild, and a defensive position of a fortress for the guild that holds
//! it: each has a skill whose buff is on their people as long as they stand near. The original has
//! a skill of a command post too (21250), which works for nobody [F OpenVSRO, e404152d5].
//!
//! Idea: such a buff lies on the ground like any other ([`crate::skill_object`]), only without an
//! end. So this module compares once a second what has to lie there with what does.

use std::collections::{BTreeMap, BTreeSet};

use sro_textdata::characterdata::StructureKind;

use super::{flags, holder, structures};
use crate::registrar::Registrar;
use crate::skill_object::SkillObject;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Auras>();
    r.timer(Stage::World, tick);
}

/// The skill object of each: by the unique id of the flag or the structure, and the guild that it
/// is for.
#[derive(Default)]
struct Auras(BTreeMap<(u32, u32), u32>);

fn tick(world: &mut World) {
    if !world.steps().is_multiple_of(STEPS_PER_SECOND) {
        return;
    }
    let mut wanted: BTreeSet<(u32, u32)> = flags::standing(world).collect();
    wanted.extend(positions(world));
    let auras = &mut world.state_mut::<Auras>().0;
    let over: Vec<_> = auras.extract_if(.., |of, _| !wanted.contains(of)).collect();
    wanted.retain(|of| !auras.contains_key(of));
    for (_, object) in over {
        world.end_skill_object(object);
    }
    for (uid, guild) in wanted {
        if let Some(object) = lay(world, uid, guild) {
            world.state_mut::<Auras>().0.insert((uid, guild), object);
        }
    }
}

/// The defensive positions that stand, each with the guild that holds the fortress.
fn positions(world: &World) -> impl Iterator<Item = (u32, u32)> + '_ {
    let fortresses = world.refdata().fortresses().iter();
    let held = fortresses.filter_map(move |row| Some((row.id, holder(world, row.id)?)));
    held.flat_map(move |(fortress, guild)| {
        let all = structures::of(world, fortress);
        let stand = all
            .filter(|(_, monster, its)| its.kind == StructureKind::Defence && !monster.is_vacant());
        stand.map(move |(uid, ..)| (uid, guild))
    })
}

fn lay(world: &mut World, uid: u32, guild: u32) -> Option<u32> {
    let its = world.monster(uid)?;
    let object = SkillObject {
        skill: world.refdata().aura_of(its.ref_id)?,
        caster: uid,
        guild: Some(guild),
        position: its.position,
        ends: u64::MAX,
        strikes_at: 0,
    };
    Some(world.add_skill_object(object))
}
