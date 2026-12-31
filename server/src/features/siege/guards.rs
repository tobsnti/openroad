//! The guards that a guild puts into its fortress, with an item for each (TypeID 3/3/3/7). The
//! checks, their order and their codes are the original's [F OpenVSRO, e404152d5].
//!
//! Idea: a guard is a monster that goes for whoever may attack it, and the war says who may
//! ([`World::structure_barred`]). So nothing here says how it fights. It stands there over a
//! restart too, until it dies, its guild sends it away or another guild takes the fortress.

use packets::agent::prelude::ItemUseRequest;
use packets::agent::siege_request::SiegeDone;
use sro_textdata::characterdata::GuardKind;
use sro_textdata::itemdata::ItemDataRow;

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
pub(super) const NO_GUILD: u16 = 2;
pub(super) const NO_MODEL: u16 = 5;
const NONE_OF_LEVEL: u16 = 0x1811;
const OTHER_FORTRESS: u16 = 0x18D7;
const TOO_FAR: u16 = 0x18D8;
const NO_WAY: u16 = 0x18D9;
const NO_WAR: u16 = 0x18E2;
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
        if let Some(number) = world.monster(uid).and_then(|its| its.guard?.number) {
            world.state_mut::<Guards>().0.remove(number);
        }
    });
}

/// By their numbers.
pub(super) struct Guards(pub(super) Kept<Posted>);

/// A guard that stands in a fortress, or a flag or a monster ([`super::flags`]).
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
        stand(world, Some(number), guard);
    }
}

fn post(world: &mut World, guard: Posted) {
    let guards = &mut world.state_mut::<Guards>().0;
    let last = guards.iter().map(|(number, _)| number).max();
    let number = last.unwrap_or(0) + 1;
    guards.insert(number, guard);
    stand(world, Some(number), guard);
}

/// Puts it into the world, with its number if it is written down; its unique id.
pub(super) fn stand(world: &mut World, number: Option<u32>, its: Posted) -> Option<u32> {
    let (kind, data, tactics) = world.refdata().guard(its.model)?;
    let guard = Guard {
        kind,
        fortress: its.fortress,
        guild: its.guild,
        number,
    };
    let home_radius = match kind {
        GuardKind::Guard => STRAYS,
        GuardKind::Flag | GuardKind::Monster => tactics.home_radius,
    };
    let is_flag = kind == GuardKind::Flag;
    let uid = world.put_monster(Monster {
        hp: its.hp,
        tactics: Tactics {
            home_radius,
            ..tactics
        },
        still_until: if is_flag { u64::MAX } else { 0 },
        guard: Some(guard),
        ..Monster::new(its.model, data, its.position)
    });
    sight::monster_returned(world, uid);
    Some(uid)
}

fn write(world: &mut World, uid: u32) {
    let guard = world
        .monster(uid)
        .and_then(|its| Some((its.hp, its.guard?.number?)));
    let Some((hp, number)) = guard else {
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
    let refdata = world.refdata();
    let item = refdata.item(item).ok_or(NO_MODEL)?;
    is_time(world, item)?;
    let guild = world.guild_of(uid).ok_or(NO_GUILD)?;
    // It may be another fortress than the one that the guard is for.
    if !holds(world, guild) {
        return Err(NO_FORTRESS);
    }
    has_right(world, uid, item)?;
    let (fortress, position) = spot(world, uid, item, request)?;
    let model = of_level(world, uid, item, fortress)?;
    is_inside(world, fortress, position)?;
    let mut rows = refdata.fortresses().iter();
    let row = rows.find(|row| row.id == fortress).ok_or(OTHER_FORTRESS)?;
    let posted = world.state::<Guards>().0.iter();
    let posted = posted.filter(|(_, its)| its.fortress == fortress).count();
    if posted >= row.guards as usize {
        return Err(ALL_POSTED);
    }
    let (_, data, _) = refdata.guard(model).ok_or(NO_MODEL)?;
    Ok(Posted {
        fortress,
        guild,
        model,
        hp: data.max_hp,
        position,
    })
}

/// Whether `item` may be used now: its parameter 3 is 1 for only in a war, 2 for only outside
/// of one.
pub(super) fn is_time(world: &World, item: &ItemDataRow) -> Result<(), u16> {
    match (item.param(3), war::is_on(world)) {
        (Some(1), false) => Err(NO_WAR),
        (Some(2), true) => Err(IN_WAR),
        _ => Ok(()),
    }
}

/// The guild of the character `uid`, whose post must be among those in parameter 5 of `item`.
pub(super) fn has_right(world: &World, uid: u32, item: &ItemDataRow) -> Result<u32, u16> {
    let guild = world.guild_of(uid).ok_or(NO_GUILD)?;
    let post = post_of(world, uid).unwrap_or(0);
    let may = item.param(5).unwrap_or(0) & i64::from(post) != 0;
    may.then_some(guild).ok_or(NO_RIGHT)
}

/// The fortress and the spot that the client of the character `uid` names, if `item` reaches it.
pub(super) fn spot(
    world: &World,
    uid: u32,
    item: &ItemDataRow,
    request: &ItemUseRequest,
) -> Result<(u32, Position), u16> {
    let ItemUseRequest::WithSpot {
        fortress,
        region,
        spot: [x, y, z],
        ..
    } = *request
    else {
        return Err(NO_WAY);
    };
    let from = world.player(uid).ok_or(NO_GUILD)?.character.position;
    let spot = Position::at(region, x, y, z);
    if distance(from, spot) > item.attack_reach().unwrap_or(0.0) {
        return Err(TOO_FAR);
    }
    let way = world.refdata().ground.way(from, in_world(spot));
    let y = way.map_err(|_| NO_WAY)?;
    Ok((fortress, Position { y, ..spot }))
}

/// The model that may stand in the fortress for `item`, of the level of the character `uid`.
pub(super) fn of_level(
    world: &World,
    uid: u32,
    item: &ItemDataRow,
    fortress: u32,
) -> Result<u32, u16> {
    let level = world.player(uid).ok_or(NO_GUILD)?.character.level;
    let kind = item.param_desc(1).ok_or(NO_MODEL)?;
    let guards = world.refdata().guards_of(fortress, kind);
    let its = guards.iter().find(|(its, _)| *its == u32::from(level));
    let (_, model) = *its.ok_or(match guards.is_empty() {
        true => NOT_HERE,
        false => NONE_OF_LEVEL,
    })?;
    Ok(model)
}

/// The original has no word on a spot outside of the fortress that the client names, where what
/// is put there would stand in the town.
pub(super) fn is_inside(world: &World, fortress: u32, spot: Position) -> Result<(), u16> {
    let is_inside = world.refdata().fortress_at(spot.region) == Some(fortress);
    is_inside.then_some(()).ok_or(OTHER_FORTRESS)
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
