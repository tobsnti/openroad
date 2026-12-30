//! The gates, the towers, the heart and the other structures of the fortresses.
//!
//! Idea: what stands in a fortress comes from the user's data, as the monsters of the nests do:
//! a table says which structure a place has at first ([`SiegePlace`]), and the map where the
//! place is. There it is put as a monster that never does anything ([`crate::monster`]).
//!
//! [`SiegePlace`]: crate::refdata::SiegePlace

use std::collections::BTreeMap;

use packets::agent::entity_spawn::STRUCTURE_DESTROYED;
use packets::agent::siege::{LastName, SiegeUpdate, StructureStatus};
use sro_textdata::characterdata::StructureKind;

use super::tell_those_in;
use crate::monster::{Monster, Structure};
use crate::refdata::SiegePlace;
use crate::registrar::Registrar;
use crate::sight;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Standing>();
    r.on_start(settle);
}

/// The unique ids of the structures, by their fortresses and the places in them.
#[derive(Default)]
struct Standing(BTreeMap<(u32, u32), u32>);

/// The world starts.
fn settle(world: &mut World) {
    for place in world.refdata().siege_places.clone() {
        settle_at(world, &place);
    }
}

/// At the place stands what the data names, and it is whole. Only the places for barricades are
/// empty, as players build those [F OpenVSRO, e404152d5].
fn settle_at(world: &mut World, place: &SiegePlace) {
    match kind_of(world, place) {
        Some(StructureKind::Barricade) => clear(world, place),
        _ => put(world, place, place.structure, 0),
    }
}

/// What kind of structure the place is for.
pub(super) fn kind_of(world: &World, place: &SiegePlace) -> Option<StructureKind> {
    Some(world.refdata().structure(place.structure)?.0)
}

/// Nothing stands at the place any more, and who knows what did is told.
fn clear(world: &mut World, place: &SiegePlace) {
    let standing = &mut world.state_mut::<Standing>().0;
    if let Some(uid) = standing.remove(&(place.fortress_id, place.id)) {
        for session in world.observers(uid) {
            world.hide(session, uid);
        }
        world.remove_monster(uid);
        world.shut_structure(place.id, false);
    }
}

/// The structure `model` stands at the place instead of what does, a command post for `guild`,
/// and who sees the place is shown it.
fn put(world: &mut World, place: &SiegePlace, model: u32, guild: u32) {
    clear(world, place);
    let refdata = world.refdata();
    let position = refdata.ground.named(&place.name);
    let Some(((kind, data), position)) = refdata.structure(model).zip(position) else {
        return;
    };
    let structure = Structure {
        kind,
        fortress: place.fortress_id,
        place: place.id,
        state: 0,
        guild,
    };
    let uid = world.put_monster(Monster {
        still_until: u64::MAX,
        structure: Some(structure),
        ..Monster::new(model, data, position)
    });
    let standing = &mut world.state_mut::<Standing>().0;
    standing.insert((place.fortress_id, place.id), uid);
    world.shut_structure(place.id, is_shut(structure));
    sight::monster_returned(world, uid);
}

/// A player of the guild has built up the place: a barricade, or the command post of the guild.
pub(super) fn build(world: &mut World, place: &SiegePlace, guild: u32) {
    match kind_of(world, place) {
        Some(StructureKind::CommandPost) => {
            put(world, place, place.next.unwrap_or(place.structure), guild);
        }
        _ => put(world, place, place.structure, 0),
    }
    tell(world, place.fortress_id);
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
pub(super) fn of(world: &World, fortress: u32) -> impl Iterator<Item = (u32, &Monster, Structure)> {
    let standing = &world.state::<Standing>().0;
    let standing = standing.range((fortress, 0)..=(fortress, u32::MAX));
    standing.filter_map(|(_, uid)| {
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
    let guild = world.known_guild(structure.guild);
    let changed = SiegeUpdate::StructureChanged {
        fortress_id: structure.fortress,
        uid,
        place: structure.place,
        state,
        guild: LastName(guild.map(|guild| guild.name.to_owned())),
    };
    tell_those_in(world, structure.fortress, changed);
}

/// The structure `uid` has lost its last HP. What players have built is gone then, and another
/// can be built there; the others lie in ruins [F OpenVSRO, e404152d5].
pub(super) fn destroy(world: &mut World, uid: u32) {
    let Some(structure) = world.monster(uid).and_then(|m| m.structure) else {
        return;
    };
    let is_post = structure.kind == StructureKind::CommandPost;
    // Of a command post it is told with the state that it has had [F OpenVSRO, e404152d5].
    turn(world, uid, if is_post { 0 } else { STRUCTURE_DESTROYED });
    let is_built = is_post || structure.kind == StructureKind::Barricade;
    let mut places = world.refdata().siege_places.iter();
    let place = places.find(|place| is_built && place.id == structure.place);
    if let Some(place) = place.cloned() {
        settle_at(world, &place);
    }
}

/// The structures of the fortress stand as at first, whole and its gates shut. Ours for what
/// players have built, which is gone: what becomes of it when a war ends or a guild takes the
/// fortress is in the database of the original [U].
pub(super) fn renew(world: &mut World, fortress: u32) {
    let places = world.refdata().siege_places.iter();
    let places = places.filter(|place| place.fortress_id == fortress);
    for place in places.cloned().collect::<Vec<_>>() {
        settle_at(world, &place);
    }
    tell(world, fortress);
}

/// Everybody in the fortress is told how its structures are.
pub(super) fn tell(world: &mut World, fortress: u32) {
    let structures = of(world, fortress).map(|(_, monster, structure)| {
        let guild = world.known_guild(structure.guild);
        StructureStatus {
            place: structure.place,
            ref_id: monster.ref_id,
            hp: monster.hp,
            state: structure.state,
            guild: guild.map(|guild| guild.name.to_owned()),
        }
    });
    let list = SiegeUpdate::Structures {
        fortress_id: fortress,
        structures: structures.collect(),
    };
    tell_those_in(world, fortress, list);
}
