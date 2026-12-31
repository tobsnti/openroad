//! The copies of worlds that are open: the dungeon of a group, an arena, the place of a
//! quest.
//!
//! Who opens one ([`open`]) says how long it is there. When its time is up, or somebody
//! ends it ([`close`]), everybody in it goes back to where it was before, and once nobody
//! is in it any more it is gone. One that nobody has been in for a while goes as well. All
//! of it is [F OpenVSRO, e404152d5].
//!
//! A layer that was not opened here is not touched.

use std::collections::BTreeMap;

use packets::agent::ingame::NoticeUpdate;
use packets::Packet;

use super::teleport;
use crate::layer::Layer;
use crate::registrar::Registrar;
use crate::store::Position;
use crate::tick::{self, Stage, STEPS_PER_SECOND};
use crate::world::{SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Copies>();
    r.timer(Stage::Timers, tend);
}

/// The open copies.
#[derive(Default)]
struct Copies(BTreeMap<Layer, Times>);

struct Times {
    /// The step its time is up.
    ends: u64,
    /// The last step somebody was in it, or that it opened at, and how many steps it is
    /// there after that.
    last_used: u64,
    lasts_empty: u64,
    /// How many milliseconds before the end those in it are still to be told, the most
    /// first.
    warnings: Vec<u32>,
}

/// The copy of the world `of` that opens next. `None` if as many are open as there may be, or
/// if the user's data does not have the world.
pub(super) fn free(world: &World, of: u16) -> Option<Layer> {
    let row = world.refdata().worlds.get(&of)?;
    let open = &world.state::<Copies>().0;
    let mut layers = (1..=row.copies).map(|copy| Layer::copy(of, copy));
    layers.find(|layer| !open.contains_key(layer))
}

/// Opens the copy that is [`free`] for `lasts` milliseconds, or until nobody was in it for
/// `lasts_empty`.
pub(crate) fn open(world: &mut World, of: u16, lasts: u32, lasts_empty: u32) -> Option<Layer> {
    let layer = free(world, of)?;
    let warnings = world.refdata().worlds[&of].warnings.clone();
    let now = world.steps();
    let times = Times {
        ends: now + tick::steps(lasts),
        last_used: now,
        lasts_empty: tick::steps(lasts_empty),
        warnings,
    };
    world.state_mut::<Copies>().0.insert(layer, times);
    world.open(layer);
    Some(layer)
}

/// The time of the copy `layer` is up now.
pub(crate) fn close(world: &mut World, layer: Layer) {
    let now = world.steps();
    if let Some(times) = world.state_mut::<Copies>().0.get_mut(&layer) {
        times.ends = now;
    }
}

/// How many more characters the copy `layer` takes, if it is open.
pub(super) fn room(world: &World, layer: Layer) -> Option<usize> {
    let times = world.state::<Copies>().0.get(&layer)?;
    let most = world.refdata().world_of(layer)?.players;
    let room = usize::from(most).saturating_sub(world.characters_in(layer).len());
    (times.ends > world.steps()).then_some(room)
}

/// Where characters come into the copy `layer`, if the user's data says it.
pub(crate) fn way_in(world: &World, layer: Layer) -> Option<Position> {
    let start = world.refdata().world_of(layer)?.start?;
    Some(start.in_layer(layer))
}

/// Once a second, each copy whose time is up sends everybody home, and goes once it is
/// empty. Who still loads it goes home when that is done.
fn tend(world: &mut World) {
    let now = world.steps();
    if !tick::fires(now, STEPS_PER_SECOND) {
        return;
    }
    let open: Vec<Layer> = world.state::<Copies>().0.keys().copied().collect();
    for layer in open {
        let inside = world.characters_in(layer);
        let copies = &mut world.state_mut::<Copies>().0;
        let times = copies.get_mut(&layer).expect("only this takes one away");
        if !inside.is_empty() {
            times.last_used = now;
        }
        let left = times.ends.saturating_sub(now);
        let reached = |ms: &u32| left <= tick::steps(*ms);
        let reached = times.warnings.partition_point(reached);
        let warning = times.warnings.drain(..reached).last();
        if inside.is_empty() {
            if left == 0 || times.last_used + times.lasts_empty <= now {
                copies.remove(&layer);
                world.close(layer);
            }
        } else if left == 0 {
            for uid in inside {
                let player = world.player(uid).expect("it is in there");
                teleport::start(world, uid, player.character.lasting_place());
            }
        } else if let Some(ms) = warning {
            warn(world, layer, ms);
        }
    }
}

/// Everybody in the copy `layer` is told that it ends in `ms` milliseconds, in whole
/// minutes: the half minute that some worlds have too is told as 0.
fn warn(world: &mut World, layer: Layer, ms: u32) {
    let players = world.players();
    let here = players.filter(|(_, p)| p.character.position.layer == layer);
    let here: Vec<SessionId> = here.map(|(_, p)| p.session).collect();
    let minutes = (ms / 60_000) as u8;
    let ends = NoticeUpdate::WorldEnds { minutes };
    world.broadcast(&here, Packet::NoticeUpdate(ends));
}
