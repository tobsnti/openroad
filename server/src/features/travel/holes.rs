//! The Dimension Holes (TypeIDs 3/3/12/7): who uses one opens a copy of a part of the Forgotten
//! World, and near itself a gate into it, through which it alone may go
//! (`features/npc/teleporter.rs`).
//!
//! Idea: the gate says where it leads, so nothing else is kept. When the copy closes, the gates
//! into it go.

use std::ops::RangeInclusive;

use super::copies::{free, open, way_in};
use crate::layer::Layer;
use crate::placed::{near, Gate, Opened};
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::world::World;

// Why a hole stays in the bag (0xB04C) [F OpenVSRO, e404152d5].
const LEADS_NOWHERE: u16 = 0x183E;
const ON_A_BATTLEFIELD: u16 = 0x184B;
const LEVEL: u16 = 0x1851;
const NONE_FREE: u16 = 0x1852;

/// How far from its user the gate stands [F OpenVSRO, e404152d5].
const AWAY: f32 = 50.0;

pub(super) fn register(r: &mut Registrar) {
    r.item_use((3, 3, 12, 7), may_open, opens);
    r.on_close(closes);
}

/// What the user's data says of a hole.
struct Hole {
    /// The world into which it leads.
    world: u16,
    levels: RangeInclusive<i64>,
    /// The model of the gate.
    gate: u32,
    /// [`Opened::unknown`].
    unknown: u8,
}

/// Its parameters name the world (2), the least and the highest level (3 and 4) and the gate (8)
/// [V PK2, itemdata.txt].
fn hole(refdata: &RefData, ref_id: u32) -> Option<Hole> {
    let item = refdata.item(ref_id)?;
    let (into, through) = (item.param_desc(2)?, item.param_desc(8)?);
    let mut worlds = refdata.worlds.iter();
    let (world, _) = worlds.find(|(_, of)| of.name == into && of.start.is_some())?;
    let mut gates = refdata.teleports().buildings.iter();
    let (gate, _) = gates.find(|(_, gate)| gate.codename == through)?;
    Some(Hole {
        world: *world,
        levels: item.param(3)?..=item.param(4)?,
        gate: (*gate).try_into().ok()?,
        unknown: item.param(7)?.try_into().ok()?,
    })
}

/// Only what the hole itself asks for. A suit, a mount or the wait for the next visit is in the
/// way at the gate ([`super::entry::may_enter`]) [F OpenVSRO, e404152d5].
fn may_open(world: &World, uid: u32, ref_id: u32) -> Result<(), u16> {
    let refdata = world.refdata();
    let player = world.player(uid).expect("a user is a player");
    let c = &player.character;
    if refdata.is_battlefield(c.position.region) {
        return Err(ON_A_BATTLEFIELD);
    }
    let hole = hole(refdata, ref_id).ok_or(LEADS_NOWHERE)?;
    if !hole.levels.contains(&i64::from(c.level)) {
        return Err(LEVEL);
    }
    free(world, hole.world).ok_or(NONE_FREE)?;
    Ok(())
}

fn opens(world: &mut World, uid: u32, ref_id: u32) {
    let hole = hole(world.refdata(), ref_id).expect("may_open found it");
    let row = &world.refdata().worlds[&hole.world];
    let (lasts, lasts_empty) = (row.lasts, row.lasts_empty);
    let copy = open(world, hole.world, lasts, lasts_empty).expect("may_open found it free");
    let to = way_in(world, copy).expect("a hole leads only where one can come in");
    let player = world.player(uid).expect("a user is a player");
    let (by, at) = (player.character.name.clone(), player.character.position);
    let gate = Gate {
        ref_id: hole.gate,
        position: near(world, at, AWAY..=AWAY),
        opened: Some(Opened {
            by,
            item: ref_id,
            unknown: hole.unknown,
            to,
        }),
    };
    world.add_gate(gate);
}

fn closes(world: &mut World, copy: Layer) {
    let into = |gate: &Gate| gate.opened.as_ref().map(|opened| opened.to.layer);
    let gates = world.gates().filter(|(_, gate)| into(gate) == Some(copy));
    let gates: Vec<u32> = gates.map(|(uid, _)| uid).collect();
    for uid in gates {
        world.remove_gate(uid);
    }
}
