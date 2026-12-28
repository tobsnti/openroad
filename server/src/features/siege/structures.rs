//! The gates, the towers, the heart and the other structures of the fortresses.
//!
//! Idea: what stands in a fortress comes from the user's data, as the monsters of the nests do:
//! a table says which structure a place has at first ([`SiegePlace`]), and the map where the
//! place is. There it is put as a monster that never does anything ([`crate::monster`]).
//!
//! [`SiegePlace`]: crate::refdata::SiegePlace

use sro_textdata::characterdata::StructureKind;

use crate::monster::{Monster, Structure};
use crate::registrar::Registrar;
use crate::world::World;

/// There is no war for the fortress.
const NO_WAR: u16 = 0x3041;

pub(super) fn register(r: &mut Registrar) {
    r.on_start(settle);
    r.structures(barred, |_, _, _, _| {});
}

/// The world starts: at each place stands the structure that the data names. Only the places for
/// barricades are empty, as players build those [F OpenVSRO, e404152d5].
fn settle(world: &mut World) {
    let refdata = world.refdata();
    let first = refdata.siege_places.iter().filter_map(|place| {
        let (kind, data) = refdata.structure(place.structure)?;
        let position = refdata.ground.named(&place.name)?;
        let structure = Structure {
            kind,
            place: place.id,
            state: 0,
        };
        let monster = Monster {
            still_until: u64::MAX,
            structure: Some(structure),
            ..Monster::new(place.structure, data, position)
        };
        (kind != StructureKind::Barricade).then_some(monster)
    });
    let first: Vec<Monster> = first.collect();
    for structure in first {
        world.put_monster(structure);
    }
}

/// Outside of a war nobody may attack a structure [F OpenVSRO, e404152d5], and there is none yet.
fn barred(_: &World, _: u32, _: u32) -> Option<u16> {
    Some(NO_WAR)
}
