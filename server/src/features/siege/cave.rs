//! The Cave of Discipline (0x705E 29 to 32): the guild that holds a fortress opens it, so often a
//! day, and whoever of it or of its union pays goes in.
//!
//! Idea: a cave is a copy of a world, and [`crate::features::travel`] looks after its time, its
//! end and who is in it. This knows only which copy a fortress has open, who paid for it and how
//! often one was opened today. The checks, their order, their codes and the prices are the
//! original's [F OpenVSRO, e404152d5].

use std::collections::BTreeSet;

use packets::agent::guild_leadership::GP_FOR_CAVE;
use packets::agent::siege::SiegeUpdate;
use packets::agent::siege_request::SiegeDone;
use sro_textdata::siegefortress::FortressCave;

use super::applications::{row, tell_union};
use super::calendar::war_is_near;
use super::officers::post_of;
use super::upgrade::pay;
use super::winch::POSTS;
use super::{holder, kin};
use crate::clock::today;
use crate::features::travel::api::{self as travel, start_teleport};
use crate::layer::Layer;
use crate::persist::Kept;
use crate::placed::{CAVE_EXIT, MANAGER};
use crate::registrar::Registrar;
use crate::talk::counter;
use crate::world::World;

const NOT_THERE: u16 = 3;
const OTHER_GUILD: u16 = 0x2806;
const NO_GUILD: u16 = 0x280B;
const NOT_ENOUGH_POINTS: u16 = 0x280E;
const NOT_ENOUGH_GOLD: u16 = 0x280F;
const NOT_OF_THE_UNION: u16 = 0x283D;
const NO_RIGHT: u16 = 0x283E;
const NO_CAVE: u16 = 0x2842;
const NOT_AGAIN_TODAY: u16 = 0x2843;
const IS_OPEN: u16 = 0x2844;
const NO_COPY_LEFT: u16 = 0x2845;
const IS_SHUT: u16 = 0x2847;
/// It wears the suit of a job, rides and so on: the text names them all.
const MAY_NOT_ENTER: u16 = 0x2848;
const FULL: u16 = 0x2849;
/// From 30 minutes before a war until it is over [V PK2, `UIIT_MSG_FORTRESS_DUNGEON_INTRODUCE`].
const WAR: u16 = 0x284B;

pub(super) fn register(r: &mut Registrar) {
    r.persist::<Caves>("siege_caves", &[include_str!("migrations/0008_caves.sql")]);
    r.on_close(closes);
}

/// By the fortresses' ids. One whose guild never opened its cave has no entry.
pub(super) struct Caves(pub(super) Kept<Cave>);

#[derive(Clone, Default)]
pub(super) struct Cave {
    /// The day it was last opened on, and how often on that day. The original counts by the day
    /// it closed, which differs only around midnight.
    pub(super) day: u32,
    pub(super) openings: u8,
    /// The store does not have it: no copy outlives the server.
    pub(super) open: Option<Open>,
}

#[derive(Clone)]
pub(super) struct Open {
    copy: Layer,
    /// How often somebody went in. Who comes back counts again, and once it is as many as a copy
    /// takes nobody goes in any more, however few are left.
    pub(super) entered: u8,
    /// Who paid, by their ids in the store: they come back for free. In the original only who
    /// was in no other copy since does.
    paid: BTreeSet<u32>,
}

impl Cave {
    fn openings_today(&self) -> u8 {
        if self.day == today() {
            self.openings
        } else {
            0
        }
    }
}

fn cave(world: &World, fortress: u32) -> Cave {
    let cave = world.state::<Caves>().0.get(fortress);
    cave.cloned().unwrap_or_default()
}

fn data(world: &World, fortress: u32) -> Result<FortressCave, u16> {
    let data = world.refdata().fortress_cave(fortress);
    data.cloned().ok_or(NO_CAVE)
}

/// The guild of the character `uid`, if it holds the fortress or is of the union that does.
pub(super) fn guild(world: &World, uid: u32, fortress: u32, without: u16) -> Result<u32, u16> {
    let own = world.guild_of(uid).ok_or(without)?;
    let holds = holder(world, fortress).is_some_and(|holder| kin(world, own, holder));
    holds.then_some(own).ok_or(NOT_OF_THE_UNION)
}

pub(super) fn show(world: &World, uid: u32, npc: u32, fortress: u32) -> Result<SiegeDone, u16> {
    counter(world, uid, npc, MANAGER)?;
    row(world, fortress).ok_or(NOT_THERE)?;
    guild(world, uid, fortress, NO_GUILD)?;
    data(world, fortress)?;
    let id = world.player(uid).ok_or(NOT_THERE)?.character.id;
    let cave = cave(world, fortress);
    let paid = cave
        .open
        .as_ref()
        .is_some_and(|open| open.paid.contains(&id));
    Ok(SiegeDone::Cave {
        created: cave.openings_today(),
        open: cave.open.is_some().into(),
        counter: cave.open.map(|open| open.entered),
        entry: paid.into(),
    })
}

/// Opens the cave. All of the union are told.
pub(super) fn open(world: &mut World, uid: u32, npc: u32, fortress: u32) -> Result<(), u16> {
    counter(world, uid, npc, MANAGER)?;
    row(world, fortress).ok_or(NOT_THERE)?;
    let own = world.guild_of(uid).ok_or(NO_GUILD)?;
    if holder(world, fortress) != Some(own) {
        return Err(OTHER_GUILD);
    }
    if post_of(world, uid).unwrap_or(0) & POSTS == 0 {
        return Err(NO_RIGHT);
    }
    let data = data(world, fortress)?;
    let of = world.refdata().worlds.get(&data.world).ok_or(NO_CAVE)?;
    let (lasts, lasts_empty) = (of.lasts, of.lasts_empty);
    let cave = cave(world, fortress);
    if cave.open.is_some() {
        return Err(IS_OPEN);
    }
    let openings = cave.openings_today();
    if data.openings != 0 && openings >= data.openings {
        return Err(NOT_AGAIN_TODAY);
    }
    if war_is_near(world) {
        return Err(WAR);
    }
    let copy = travel::open(world, data.world, lasts, lasts_empty).ok_or(NO_COPY_LEFT)?;
    let cave = Cave {
        day: today(),
        openings: openings.saturating_add(1),
        open: Some(Open {
            copy,
            entered: 0,
            paid: BTreeSet::new(),
        }),
    };
    world.state_mut::<Caves>().0.insert(fortress, cave);
    Ok(())
}

/// Takes the character `uid` into the open cave, for gold of its own and points of its guild.
pub(super) fn enter(world: &mut World, uid: u32, npc: u32, fortress: u32) -> Result<(), u16> {
    counter(world, uid, npc, MANAGER)?;
    let player = world.player(uid).ok_or(NOT_THERE)?;
    let (id, gold) = (player.character.id, player.character.gold);
    row(world, fortress).ok_or(NOT_THERE)?;
    let own = guild(world, uid, fortress, OTHER_GUILD)?;
    let data = data(world, fortress)?;
    let mut open = cave(world, fortress).open.ok_or(IS_SHUT)?;
    let of = world.refdata().world_of(open.copy).ok_or(NO_CAVE)?;
    if u16::from(open.entered) >= of.players {
        return Err(FULL);
    }
    travel::may_enter(world, uid, open.copy).map_err(|_| MAY_NOT_ENTER)?;
    if war_is_near(world) {
        return Err(WAR);
    }
    let place = travel::way_in(world, open.copy).ok_or(NO_CAVE)?;
    if open.paid.insert(id) {
        if gold < data.gold {
            return Err(NOT_ENOUGH_GOLD);
        }
        if world.known_guild(own).ok_or(OTHER_GUILD)?.points < data.guild_points {
            return Err(NOT_ENOUGH_POINTS);
        }
        world.spend_guild_points(own, uid, data.guild_points, GP_FOR_CAVE);
        pay(world, uid, data.gold);
    }
    open.entered += 1;
    let caves = &mut world.state_mut::<Caves>().0;
    if let Some(cave) = caves.get_mut(fortress) {
        cave.open = Some(open);
    }
    start_teleport(world, uid, place);
    Ok(())
}

/// Takes the character `uid` back to where it was before. The original refuses one whose guild
/// lost the fortress meanwhile; here the way out is open to everybody.
pub(super) fn leave(world: &mut World, uid: u32, npc: u32) -> Result<(), u16> {
    counter(world, uid, npc, CAVE_EXIT)?;
    let player = world.player(uid).ok_or(NOT_THERE)?;
    start_teleport(world, uid, player.character.lasting_place());
    Ok(())
}

/// The time of the copy is up, or nobody was in it for too long.
fn closes(world: &mut World, copy: Layer) {
    let is_its = |cave: &Cave| cave.open.as_ref().is_some_and(|open| open.copy == copy);
    let caves = &mut world.state_mut::<Caves>().0;
    let its = caves.iter().find(|(_, cave)| is_its(cave));
    let Some(fortress) = its.map(|(fortress, _)| fortress) else {
        return;
    };
    caves.get_mut(fortress).expect("it was just found").open = None;
    if let Some(holder) = holder(world, fortress) {
        tell_union(world, holder, SiegeUpdate::CaveClosed);
    }
}
