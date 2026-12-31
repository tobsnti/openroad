//! The guards that a guild puts into its fortress, with an item for each (TypeID 3/3/3/7). The
//! checks, their order and their codes are the original's [F OpenVSRO, e404152d5].
//!
//! Idea: a guard is a monster that goes for whoever may attack it, and the war says who may
//! ([`World::structure_barred`]). So nothing here says how it fights. It stands there over a
//! restart too, until it dies, its guild sends it away or another guild takes the fortress.

use packets::agent::prelude::ItemUseRequest;
use packets::agent::siege_request::SiegeDone;
use sro_textdata::characterdata::GuardKind;

use super::officers::post_of;
use super::winch::may;
use super::{holds, war};
use crate::features::combat::api as combat;
use crate::monster::{Guard, Monster};
use crate::nest::Tactics;
use crate::persist::Kept;
use crate::registrar::Registrar;
use crate::sight;
use crate::store::Position;
use crate::walk::{distance, in_world};
use crate::world::World;

/// Why an item posts no guard.
const NO_GUILD: u16 = 2;
const NO_MODEL: u16 = 5;
const NONE_OF_LEVEL: u16 = 0x1811;
const OTHER_FORTRESS: u16 = 0x18D7;
const TOO_FAR: u16 = 0x18D8;
const NO_WAY: u16 = 0x18D9;
const NO_FORTRESS: u16 = 0x18E5;
const NO_RIGHT: u16 = 0x18E6;
const NOT_HERE: u16 = 0x18E7;
const IN_WAR: u16 = 0x18EE;
const ALL_POSTED: u16 = 0x18EF;

/// Why none is sent away.
const UNKNOWN: u16 = 3;
const NO_GUARD: u16 = 0x282A;
const NOT_SENT_AWAY: u16 = 0x282E;

/// How far from its place a guard strays, and by how much its HP changes before it is written
/// again, both [F OpenVSRO, e404152d5].
const STRAYS: f32 = 5.0;
const WRITTEN_HP: u32 = 100;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0007_guards.sql")];
    r.persist::<Guards>("siege_guards", steps);
    r.on_start(settle);
    let may_post = |world: &World, uid, item, request: &_| {
        let guard = chosen(world, uid, item, request);
        guard.map(|_| ())
    };
    r.item_with((3, 3, 3, 7), may_post, |world, uid, item, request| {
        if let Ok(guard) = chosen(world, uid, item, &request) {
            post(world, guard);
        }
    });
    r.on_hurt(|world, _, uid, _| write(world, uid));
    r.on_kill(|world, _, uid| {
        if let Some(guard) = world.monster(uid).and_then(|its| its.guard) {
            world.state_mut::<Guards>().0.remove(guard.number);
        }
    });
}

/// By their numbers.
pub(super) struct Guards(pub(super) Kept<Posted>);

/// A guard that stands in a fortress.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Posted {
    pub(super) fortress: u32,
    /// The number of the guild that has put it there.
    pub(super) guild: u32,
    pub(super) model: u32,
    pub(super) hp: u32,
    pub(super) position: Position,
}

/// The world starts.
fn settle(world: &mut World) {
    let guards = world.state::<Guards>().0.iter();
    let guards: Vec<(u32, Posted)> = guards.map(|(number, its)| (number, *its)).collect();
    for (number, guard) in guards {
        stand(world, number, guard);
    }
}

fn post(world: &mut World, guard: Posted) {
    let guards = &mut world.state_mut::<Guards>().0;
    let last = guards.iter().map(|(number, _)| number).max();
    let number = last.unwrap_or(0) + 1;
    guards.insert(number, guard);
    stand(world, number, guard);
}

fn stand(world: &mut World, number: u32, its: Posted) {
    let Some((kind, data, tactics)) = world.refdata().guard(its.model) else {
        return;
    };
    let guard = Guard {
        kind,
        fortress: its.fortress,
        guild: its.guild,
        number,
    };
    let uid = world.put_monster(Monster {
        hp: its.hp,
        tactics: Tactics {
            home_radius: STRAYS,
            ..tactics
        },
        guard: Some(guard),
        ..Monster::new(its.model, data, its.position)
    });
    sight::monster_returned(world, uid);
}

fn write(world: &mut World, uid: u32) {
    let guard = world
        .monster(uid)
        .and_then(|its| Some((its.hp, its.guard?)));
    let Some((hp, Guard { number, .. })) = guard else {
        return;
    };
    let guards = &mut world.state_mut::<Guards>().0;
    let written = guards.get(number).copied();
    if let Some(its) = written.filter(|its| its.hp.abs_diff(hp) > WRITTEN_HP) {
        guards.insert(number, Posted { hp, ..its });
    }
}

/// The guard that the character `uid` posts with `item`, of the character's own level.
fn chosen(world: &World, uid: u32, item: u32, request: &ItemUseRequest) -> Result<Posted, u16> {
    if war::is_on(world) {
        return Err(IN_WAR);
    }
    let guild = world.guild_of(uid).ok_or(NO_GUILD)?;
    // It may be another fortress than the one that the guard is for.
    if !holds(world, guild) {
        return Err(NO_FORTRESS);
    }
    let refdata = world.refdata();
    let item = refdata.item(item).ok_or(NO_MODEL)?;
    let post = post_of(world, uid).unwrap_or(0);
    if item.param(5).unwrap_or(0) & i64::from(post) == 0 {
        return Err(NO_RIGHT);
    }
    let ItemUseRequest::WithSpot {
        fortress,
        region,
        spot: [x, y, z],
        ..
    } = *request
    else {
        return Err(NO_WAY);
    };
    let character = &world.player(uid).ok_or(NO_GUILD)?.character;
    let spot = Position::at(region, x, y, z);
    if distance(character.position, spot) > item.attack_reach().unwrap_or(0.0) {
        return Err(TOO_FAR);
    }
    let way = refdata.ground.way(character.position, in_world(spot));
    let y = way.map_err(|_| NO_WAY)?;
    let guards = refdata.guards_of(fortress, item.param_desc(1).ok_or(NO_MODEL)?);
    let level = u32::from(character.level);
    let its = guards.iter().find(|(its, _)| *its == level);
    let (_, model) = *its.ok_or(match guards.is_empty() {
        true => NOT_HERE,
        false => NONE_OF_LEVEL,
    })?;
    let mut rows = refdata.fortresses().iter();
    let row = rows.find(|row| row.id == fortress).ok_or(OTHER_FORTRESS)?;
    let posted = world.state::<Guards>().0.iter();
    let posted = posted.filter(|(_, its)| its.fortress == fortress).count();
    // The original has no word on a spot outside of the fortress, where its guards would stand
    // in the town.
    if refdata.fortress_at(region) != Some(fortress) {
        return Err(OTHER_FORTRESS);
    }
    if posted >= row.guards as usize {
        return Err(ALL_POSTED);
    }
    let (_, data, _) = refdata.guard(model).ok_or(NO_MODEL)?;
    Ok(Posted {
        fortress,
        guild,
        model,
        hp: data.max_hp,
        position: Position { y, ..spot },
    })
}

/// Its guild sends the guard `guard` away, by one with a post that is up to it. Only the client of
/// the original asks for the post.
pub(super) fn send_away(
    world: &mut World,
    uid: u32,
    guard: u32,
    fortress_id: u32,
) -> Result<SiegeDone, u16> {
    let its = world.monster(guard).filter(|its| its.hp > 0);
    let its = its.and_then(|its| its.guard).ok_or(NO_GUARD)?;
    may(world, uid, Some(its.guild))?;
    if its.kind != GuardKind::Guard {
        return Err(NOT_SENT_AWAY);
    }
    if its.fortress != fortress_id {
        return Err(UNKNOWN);
    }
    combat::slay(world, None, guard);
    Ok(SiegeDone::GuardRemoved)
}

/// Another guild has the fortress: all guards there are gone.
pub(super) fn dismiss(world: &mut World, fortress: u32) {
    let is_there = |its: &Monster| its.guard.is_some_and(|its| its.fortress == fortress);
    let guards = world.monsters().filter(|(_, its)| is_there(its));
    let guards: Vec<u32> = guards.map(|(uid, _)| uid).collect();
    for uid in guards {
        combat::slay(world, None, uid);
    }
}
