//! The worlds of the shrines, and the gates that lead into them and out of them
//! [F OpenVSRO, e404152d5].
//!
//! Idea: each shrine is a copy of one world, or of two, that is there while the shrine is open. The
//! gates are plain gate buildings, one in the hall in front of the shrines for each copy and one
//! in each copy; what is here only says where they lead and who may go through
//! ([`Registrar::passage`]). The copies end by themselves when their time is up
//! ([`travel::close`]). Nothing is kept: a server that starts while a shrine is open puts its
//! worlds up again.
//!
//! The temple of Haroeris is the one that leads on. Its boss stands in it from the start, and when
//! it dies, a copy of the temple of Seth opens, with a gate to it in the temple of Haroeris, for
//! all. That copy ends with the others.

use std::collections::BTreeMap;

use bytes::BytesMut;
use packets::agent::ingame::SethGateUsers;
use packets::agent::job::Job;

use super::{career, character, Shrine};
use crate::clock::unix_now;
use crate::features::travel::api as travel;
use crate::gameworld::Gates;
use crate::layer::Layer;
use crate::placed::Gate;
use crate::refdata::RefData;
use crate::registrar::{Passage, Registrar};
use crate::store::Position;
use crate::timetable::Opening;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Temples>();
    r.passage(passage);
    r.greeting(greeting);
    r.on_kill(fell);
}

/// The code names of the worlds of each shrine [F OpenVSRO, e404152d5].
fn worlds_of(shrine: Shrine) -> &'static [&'static str] {
    match shrine {
        Shrine::Anubis => &["INS_TEMPLE_ANUB", "INS_TEMPLE_ISIS"],
        Shrine::Haroeris => &["INS_TEMPLE_HARO"],
        Shrine::Selkis => &["INS_TEMPLE_SELK", "INS_TEMPLE_NEIT"],
    }
}

/// The model of every gate of the shrines but the one to Seth, `teleportbuilding.txt`.
const GATE: &str = "INS_TEMPLE_TELEPORT";
/// The model of the gate to Seth, in the temple of Haroeris.
const SETH_GATE: &str = "INS_TEMPLE_SETH_TELEPORT";
/// The temple of Seth is not the one of a shrine: it opens when the boss of Haroeris dies.
const SETH: &str = "INS_TEMPLE_SETH";

/// The boss of the temple of Haroeris, and where it stands in its copy, in region -32754
/// [F OpenVSRO, e404152d5].
const BOSS: &str = "MOB_SD_HAROERIS";
const BOSS_AT: Position = Position::at(0x800E, 9919.0, 100.0, 24.0);

/// What is up for each shrine that is open, by its number.
#[derive(Default)]
struct Temples(BTreeMap<u8, Temple>);

struct Temple {
    /// The opening that it is for, by when that began, in seconds since 1970, and when it ends.
    began: u64,
    until: u64,
    /// The copies of its worlds, that of Seth too once it is up.
    copies: Vec<Layer>,
    /// Its gates by their unique ids: those in the hall, which go when it ends, and those in
    /// its copies.
    gates: BTreeMap<u32, Way>,
    /// The boss of Haroeris until it dies, and the copy of its temple that it is in.
    boss: Option<(u32, Layer)>,
}

/// Where a gate leads, and the side that may go through it, as `Standing::side` says it.
struct Way {
    to: Position,
    side: u8,
    /// Whether it tells who selects it how many are in the copy that it leads to.
    tells: bool,
}

/// Where the gate into a temple stands, and what it is.
#[derive(Clone, Copy)]
struct Door {
    /// The layer it stands in: that of the hall, or a copy of the temple of Haroeris.
    layer: Layer,
    /// The code name of its building.
    model: &'static str,
    tells: bool,
}

/// The gate into the temple of a shrine, in the hall.
const IN_THE_HALL: Door = Door {
    layer: Layer::SHARED,
    model: GATE,
    tells: false,
};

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
        until: opening.until,
        copies: Vec::new(),
        gates: BTreeMap::new(),
        boss: None,
    };
    for name in worlds_of(shrine) {
        if !open_one(world, &mut temple, name, side, IN_THE_HALL) {
            take_down(world, &mut temple);
            break;
        }
    }
    if shrine == Shrine::Haroeris {
        raise_boss(world, &mut temple);
    }
    world.state_mut::<Temples>().0.insert(number, temple);
}

/// A copy of the world `name` for what is left of the opening of `temple`, and its gates: the one
/// in, where `door` says, for `side`, and the one out. Whether it opened.
fn open_one(world: &mut World, temple: &mut Temple, name: &str, side: u8, door: Door) -> bool {
    let mut worlds = world.refdata().worlds.iter();
    let Some((id, row)) = worlds.find(|(_, row)| row.name == name) else {
        return false;
    };
    let (id, gates, empty) = (*id, row.gates, row.lasts_empty);
    let left = temple.until.saturating_sub(unix_now());
    let lasts = u32::try_from(left * 1000).unwrap_or(u32::MAX);
    let Some(layer) = travel::open(world, id, lasts, empty) else {
        return false;
    };
    temple.copies.push(layer);
    let Some(Gates { enter, leave }) = gates else {
        return true;
    };
    let into = Way {
        to: enter.to.in_layer(layer),
        side,
        tells: door.tells,
    };
    let out = Way {
        to: leave.to,
        side: ALL,
        tells: false,
    };
    for (model, at, way) in [
        (door.model, enter.at.in_layer(door.layer), into),
        (GATE, leave.at.in_layer(layer), out),
    ] {
        if let Some(ref_id) = building(world, model) {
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

/// The boss of Haroeris stands in the first copy of its temple, once. Nobody else puts it there
/// again, not even when it dies.
fn raise_boss(world: &mut World, temple: &mut Temple) {
    let Some(&layer) = temple.copies.first() else {
        return;
    };
    let model = model_named(world.refdata(), BOSS);
    let boss = model.and_then(|model| world.place_monster(model, BOSS_AT.in_layer(layer)));
    temple.boss = boss.map(|uid| (uid, layer));
}

/// The model of the character with the code name `name`.
fn model_named(refdata: &RefData, name: &str) -> Option<u32> {
    (0..=u32::from(u16::MAX)).find(|id| refdata.code_name(*id) == Some(name))
}

/// The boss of Haroeris fell: the temple of Seth opens behind it, with a gate to it in the temple
/// of Haroeris for all, and it stays up as long as the others [F OpenVSRO, e404152d5].
fn fell(world: &mut World, _: u32, monster: u32) {
    let was_it = |temple: &Temple| temple.boss.filter(|(uid, _)| *uid == monster);
    let mut temples = world.state::<Temples>().0.iter();
    let found = temples.find_map(|(number, temple)| Some((*number, was_it(temple)?.1)));
    let Some((number, layer)) = found else {
        return;
    };
    let temples = &mut world.state_mut::<Temples>().0;
    let mut temple = temples.remove(&number).expect("it was found");
    temple.boss = None;
    let door = Door {
        layer,
        model: SETH_GATE,
        tells: true,
    };
    open_one(world, &mut temple, SETH, ALL, door);
    world.state_mut::<Temples>().0.insert(number, temple);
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

/// What the gate of Seth tells whoever selects it: how many are in the copy that it leads to, and
/// how many may be there [F OpenVSRO, e404152d5].
fn greeting(world: &World, _: u32, gate: u32) -> Vec<u8> {
    let mut temples = world.state::<Temples>().0.values();
    let way = temples.find_map(|temple| temple.gates.get(&gate));
    let Some(layer) = way.filter(|way| way.tells).map(|way| way.to.layer) else {
        return Vec::new();
    };
    let room = world.refdata().world_of(layer).map_or(0, |row| row.players);
    let count = |number: usize| u8::try_from(number).unwrap_or(u8::MAX);
    let users = SethGateUsers {
        inside: count(world.characters_in(layer).len()),
        room: count(usize::from(room)),
    };
    let mut tail = BytesMut::new();
    users.write(&mut tail);
    tail.to_vec()
}
