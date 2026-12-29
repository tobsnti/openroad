//! The gates, the towers, the heart and the other structures of the fortresses.
//!
//! Idea: what stands in a fortress comes from the user's data, as the monsters of the nests do:
//! a table says which structure a place has at first ([`SiegePlace`]), and the map where the
//! place is. There it is put as a monster that never does anything ([`crate::monster`]).
//!
//! [`SiegePlace`]: crate::refdata::SiegePlace

use std::collections::BTreeMap;

use packets::agent::siege::{LastName, SiegeUpdate, StructureStatus};
use sro_textdata::characterdata::StructureKind;

use super::tell_those_in;
use crate::monster::{Monster, Structure};
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Standing>();
    r.on_start(settle);
}

/// The unique ids of the structures of each fortress, in the order of their places.
#[derive(Default)]
struct Standing(BTreeMap<u32, Vec<u32>>);

/// The world starts: at each place stands the structure that the data names. Only the places for
/// barricades are empty, as players build those [F OpenVSRO, e404152d5].
fn settle(world: &mut World) {
    let refdata = world.refdata();
    let first = refdata.siege_places.iter().filter_map(|place| {
        let (kind, data) = refdata.structure(place.structure)?;
        let position = refdata.ground.named(&place.name)?;
        let structure = Structure {
            kind,
            fortress: place.fortress_id,
            place: place.id,
            state: 0,
        };
        let monster = Monster {
            still_until: u64::MAX,
            structure: Some(structure),
            ..Monster::new(place.structure, data, position)
        };
        (kind != StructureKind::Barricade).then_some((structure, monster))
    });
    let first: Vec<(Structure, Monster)> = first.collect();
    for (structure, monster) in first {
        let uid = world.put_monster(monster);
        let standing = &mut world.state_mut::<Standing>().0;
        standing.entry(structure.fortress).or_default().push(uid);
        world.shut_structure(structure.place, is_shut(structure));
    }
}

/// Whether nobody comes onto `structure` from beside it. Only a gate that is open or destroyed
/// and a barricade that is gone let people through, the others never do, as the data has it for
/// each place too (`eventzonedata.txt`, column 5) [F OpenVSRO, e404152d5].
fn is_shut(structure: Structure) -> bool {
    let opens = matches!(
        structure.kind,
        StructureKind::Gate | StructureKind::Barricade
    );
    !opens || structure.state == 0
}

/// The structures of the fortress, with their unique ids.
fn of(world: &World, fortress: u32) -> impl Iterator<Item = (u32, &Monster, Structure)> {
    let standing = world.state::<Standing>().0.get(&fortress);
    let standing = standing.into_iter().flatten();
    standing.filter_map(|uid| {
        let monster = world.monster(*uid)?;
        Some((*uid, monster, monster.structure?))
    })
}

/// Whether a tower of the fortress still holds the seal of its heart.
pub(super) fn is_sealed(world: &World, fortress: u32) -> bool {
    of(world, fortress).any(|(_, tower, s)| s.kind == StructureKind::Tower && tower.hp > 0)
}

/// The structure `uid` is destroyed, opens or shuts, and everybody in its fortress is told.
pub(super) fn turn(world: &mut World, uid: u32, state: u16) {
    let Some(structure) = world.monster_mut(uid).and_then(|m| m.structure.as_mut()) else {
        return;
    };
    structure.state = state;
    let structure = *structure;
    world.shut_structure(structure.place, is_shut(structure));
    let changed = SiegeUpdate::StructureChanged {
        fortress_id: structure.fortress,
        uid,
        place: structure.place,
        state,
        guild: LastName(None),
    };
    tell_those_in(world, structure.fortress, changed);
}

/// All structures of the fortress stand whole again, its gates shut.
pub(super) fn renew(world: &mut World, fortress: u32) {
    let all: Vec<(u32, u16)> = of(world, fortress)
        .map(|(uid, _, s)| (uid, s.state))
        .collect();
    for (uid, state) in all {
        let monster = world.monster_mut(uid).expect("just seen");
        monster.hp = monster.data.max_hp;
        monster.hurt_by.clear();
        if state != 0 {
            turn(world, uid, 0);
        }
    }
    tell(world, fortress);
}

/// Everybody in the fortress is told how its structures are.
pub(super) fn tell(world: &mut World, fortress: u32) {
    let structures = of(world, fortress).map(|(_, monster, structure)| StructureStatus {
        place: structure.place,
        ref_id: monster.ref_id,
        hp: monster.hp,
        state: structure.state,
        guild: None,
    });
    let list = SiegeUpdate::Structures {
        fortress_id: fortress,
        structures: structures.collect(),
    };
    tell_those_in(world, fortress, list);
}
