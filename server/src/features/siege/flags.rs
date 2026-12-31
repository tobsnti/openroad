//! What a guild puts into a fortress for a while, with an item for each: in a war a flag (TypeID
//! 3/3/3/9) or a monster that fights for the guild (3/3/3/6), and outside of one a monster that
//! anybody may hunt (3/3/3/11). The checks, their order, their codes and the times are the
//! original's [F OpenVSRO, e404152d5].
//!
//! Idea: a flag and a monster of the guild are guards ([`super::guards`]) that are not written
//! down. This module only knows when each has to go. What a flag does for its guild is in
//! [`super::auras`].

use std::collections::BTreeMap;

use packets::agent::prelude::ItemUseRequest;
use sro_textdata::characterdata::GuardKind;

use super::guards::{self, has_right, is_inside, is_time, of_level, spot, Posted};
use super::guards::{NO_GUILD, NO_MODEL};
use super::war;
use crate::features::combat::api as combat;
use crate::registrar::Registrar;
use crate::sight;
use crate::store::Position;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::World;

/// A monster is only called in the world of a fortress.
const NOT_IN_A_FORTRESS: u16 = 0x18E1;

/// For how many steps they stand.
const FLAG_STANDS: u64 = 120 * STEPS_PER_SECOND;
const MONSTER_STANDS: u64 = 1200 * STEPS_PER_SECOND;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Passing>();
    for kind in [(3, 3, 3, 6), (3, 3, 3, 9)] {
        let may_put = |world: &World, uid, item, request: &_| {
            let its = chosen(world, uid, item, request);
            its.map(|_| ())
        };
        r.item_with(kind, may_put, |world, uid, item, request| {
            if let Ok(its) = chosen(world, uid, item, &request) {
                put(world, its);
            }
        });
    }
    let may_call = |world: &World, uid, item| called(world, uid, item).map(|_| ());
    r.item_use((3, 3, 3, 11), may_call, |world, uid, item| {
        if let Ok((model, position)) = called(world, uid, item) {
            call(world, model, position);
        }
    });
    r.timer(Stage::World, tick);
}

/// By the unique id of each the step that it goes at.
#[derive(Default)]
struct Passing(BTreeMap<u32, u64>);

/// The flag that the character `uid` puts there with `item`, or the monster of the character's
/// own level.
fn chosen(world: &World, uid: u32, item: u32, request: &ItemUseRequest) -> Result<Posted, u16> {
    let refdata = world.refdata();
    let item = refdata.item(item).ok_or(NO_MODEL)?;
    is_time(world, item)?;
    let guild = has_right(world, uid, item)?;
    let (fortress, position) = spot(world, uid, item, request)?;
    let flag = refdata.flag_named(item.param_desc(1).ok_or(NO_MODEL)?);
    let model = flag.map_or_else(|| of_level(world, uid, item, fortress), Ok)?;
    is_inside(world, fortress, position)?;
    let hp = refdata.guard(model).map_or(0, |(_, data, _)| data.max_hp);
    Ok(Posted {
        fortress,
        guild,
        model,
        hp,
        position,
    })
}

/// Some monsters of the tablets are uniques, which are of no guild and stay until they die.
fn put(world: &mut World, its: Posted) {
    let stands = match world.refdata().guard(its.model) {
        Some((GuardKind::Flag, ..)) => FLAG_STANDS,
        Some(_) => MONSTER_STANDS,
        None => return call(world, its.model, its.position),
    };
    let until = world.steps() + stands;
    if let Some(uid) = guards::stand(world, None, its) {
        world.state_mut::<Passing>().0.insert(uid, until);
    }
}

/// The monster that the character `uid` calls to itself with `item`, of its own level.
fn called(world: &World, uid: u32, item: u32) -> Result<(u32, Position), u16> {
    let refdata = world.refdata();
    let item = refdata.item(item).ok_or(NO_MODEL)?;
    has_right(world, uid, item)?;
    let character = &world.player(uid).ok_or(NO_GUILD)?.character;
    let kind = item.param_desc(1).ok_or(NO_MODEL)?;
    let model = refdata.of_kind(kind, u32::from(character.level));
    let model = model.ok_or(NO_MODEL)?;
    is_time(world, item)?;
    let fortress = refdata.fortress_at(character.position.region);
    fortress.ok_or(NOT_IN_A_FORTRESS)?;
    Ok((model, character.position))
}

fn call(world: &mut World, model: u32, position: Position) {
    if let Some(uid) = world.place_monster(model, position) {
        sight::monster_returned(world, uid);
    }
}

/// Those whose time is up go, and all with the war. The original takes them away; here they fall,
/// so that whoever stands there sees where they went.
fn tick(world: &mut World) {
    let (now, in_war) = (world.steps(), war::is_on(world));
    let passing = &mut world.state_mut::<Passing>().0;
    let over = passing.extract_if(.., |_, until| !in_war || *until <= now);
    let over: Vec<u32> = over.map(|(uid, _)| uid).collect();
    for uid in over {
        combat::slay(world, None, uid);
    }
}

/// The flags that stand, each with the number of its guild.
pub(super) fn standing(world: &World) -> impl Iterator<Item = (u32, u32)> + '_ {
    let all = world.state::<Passing>().0.keys();
    all.filter_map(move |uid| {
        let its = world.monster(*uid).filter(|its| its.hp > 0)?;
        let guard = its.guard.filter(|its| its.kind == GuardKind::Flag)?;
        Some((*uid, guard.guild))
    })
}
