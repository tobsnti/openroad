//! The worlds of the shrines, and the gates that lead into them and out of them
//! [F OpenVSRO, e404152d5].
//!
//! Idea: each shrine is a copy of one world, or of two, that is there while the shrine is open. The
//! gates are plain gate buildings, one in the hall in front of the shrines for each copy and one
//! in each copy; what is here only says where they lead and who may go through
//! ([`Registrar::passage`]). The copies end by themselves when their time is up
//! ([`travel::close`]). Nothing is kept: a server that starts while a shrine is open puts its
//! worlds up again.

use std::collections::BTreeMap;

use packets::agent::job::Job;

use super::{career, character, Shrine};
use crate::clock::unix_now;
use crate::features::travel::api as travel;
use crate::layer::Layer;
use crate::placed::Gate;
use crate::registrar::{Passage, Registrar};
use crate::store::Position;
use crate::timetable::Opening;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Temples>();
    r.passage(passage);
}

/// The code names of the worlds of each shrine [F OpenVSRO, e404152d5].
fn worlds_of(shrine: Shrine) -> &'static [&'static str] {
    match shrine {
        Shrine::Anubis => &["INS_TEMPLE_ANUB", "INS_TEMPLE_ISIS"],
        Shrine::Haroeris => &["INS_TEMPLE_HARO"],
        Shrine::Selkis => &["INS_TEMPLE_SELK", "INS_TEMPLE_NEIT"],
    }
}

/// The model of every gate of the shrines, `teleportbuilding.txt`.
const GATE: &str = "INS_TEMPLE_TELEPORT";

/// What is up for each shrine that is open, by its number.
#[derive(Default)]
struct Temples(BTreeMap<u8, Temple>);

struct Temple {
    /// The opening that it is for, by when that began, in seconds since 1970.
    began: u64,
    /// The copies of its worlds.
    copies: Vec<Layer>,
    /// Its gates by their unique ids: those in the hall, which go when it ends, and those in
    /// its copies.
    gates: BTreeMap<u32, Way>,
}

/// Where a gate leads, and the side that may go through it, as `Standing::side` says it.
struct Way {
    to: Position,
    side: u8,
}

const TRADERS_AND_HUNTERS: u8 = 1;
const THIEVES: u8 = 2;
const ALL: u8 = 3;

/// What a character that may not go through a gate of the shrines is told [F OpenVSRO, e404152d5].
const NOT_ALLOWED: u16 = 0x1C2F;

/// The shrine is open for `side` during `opening`: its worlds are up, with the gates that lead
/// in and out. A server that starts in the middle of an opening calls this too; one that has put
/// the shrine up for this opening does nothing. If a world is missing in the data, there is no
/// temple, and it is not tried again for this opening.
pub(super) fn keep(world: &mut World, shrine: Shrine, side: u8, opening: Opening) {
    let number = shrine as u8;
    let there = world.state::<Temples>().0.get(&number);
    if there.is_some_and(|temple| temple.began == opening.from) {
        return;
    }
    end(world, shrine);
    let mut temple = Temple {
        began: opening.from,
        copies: Vec::new(),
        gates: BTreeMap::new(),
    };
    let seconds = opening.until.saturating_sub(unix_now());
    let lasts = u32::try_from(seconds * 1000).unwrap_or(u32::MAX);
    for name in worlds_of(shrine) {
        if !open_one(world, &mut temple, name, side, lasts) {
            take_down(world, &mut temple);
            break;
        }
    }
    world.state_mut::<Temples>().0.insert(number, temple);
}

/// A copy of the world `name` for `lasts` milliseconds, and its gates, in `temple`. Whether it
/// opened.
fn open_one(world: &mut World, temple: &mut Temple, name: &str, side: u8, lasts: u32) -> bool {
    let mut worlds = world.refdata().worlds.iter();
    let Some((id, row)) = worlds.find(|(_, row)| row.name == name) else {
        return false;
    };
    let (id, gates, empty) = (*id, row.gates, row.lasts_empty);
    let Some(layer) = travel::open(world, id, lasts, empty) else {
        return false;
    };
    temple.copies.push(layer);
    let model = building(world, GATE);
    if let (Some(gates), Some(ref_id)) = (gates, model) {
        let (stands, leads) = (gates.enter, gates.leave);
        let leaves = leads.at.in_layer(layer);
        for (at, way) in [
            (
                stands.at,
                Way {
                    to: stands.to.in_layer(layer),
                    side,
                },
            ),
            (
                leaves,
                Way {
                    to: leads.to,
                    side: ALL,
                },
            ),
        ] {
            let gate = Gate {
                ref_id,
                position: at,
                opened: None,
            };
            temple.gates.insert(world.add_gate(gate), way);
        }
    }
    true
}

/// The model of the gate building with the code name `name`.
fn building(world: &World, name: &str) -> Option<u32> {
    let mut buildings = world.refdata().teleports().buildings.iter();
    let (owner, _) = buildings.find(|(_, building)| building.codename == name)?;
    u32::try_from(*owner).ok()
}

/// The gates of `temple` go at once, and its copies end now: who is in them is sent out.
fn take_down(world: &mut World, temple: &mut Temple) {
    for gate in std::mem::take(&mut temple.gates).into_keys() {
        world.remove_gate(gate);
    }
    for layer in temple.copies.drain(..) {
        travel::close(world, layer);
    }
}

/// The shrine is closed.
pub(super) fn end(world: &mut World, shrine: Shrine) {
    if let Some(mut temple) = world.state_mut::<Temples>().0.remove(&(shrine as u8)) {
        take_down(world, &mut temple);
    }
}

/// Where the gates of the shrines lead the character `uid`, and whether it may go through.
fn passage(world: &World, uid: u32, gate: u32) -> Option<Passage> {
    let mut temples = world.state::<Temples>().0.values();
    let way = temples.find_map(|temple| temple.gates.get(&gate))?;
    let barred = (!may_pass(world, uid, way.side)).then_some(NOT_ALLOWED);
    Some(Passage {
        ways: vec![way.to],
        barred,
    })
}

/// Whether the character `uid` is of the side that may go through: the traders and the hunters
/// are one, the thieves the other, and one without a job is of none [F OpenVSRO, e404152d5].
fn may_pass(world: &World, uid: u32, side: u8) -> bool {
    let job = career(world, character(world, uid).id).job;
    match (side, job) {
        (ALL, _) => true,
        (TRADERS_AND_HUNTERS, Some(Job::Trader | Job::Hunter)) => true,
        (THIEVES, Some(Job::Thief)) => true,
        _ => false,
    }
}
