//! The gates, the towers, the heart and the other structures of the fortresses.
//!
//! Idea: what stands in a fortress comes from the user's data, as the monsters of the nests do:
//! a table says which structure a place has at first ([`SiegePlace`]), and the map where the
//! place is. There it is put as a monster that never does anything ([`crate::monster`]).
//!
//! What is built up, damaged or destroyed stays so, over a restart too, until somebody builds it
//! or a guild takes the fortress: a war begins with what the last one has left ([`Works`])
//! [V Shard].
//!
//! [`SiegePlace`]: crate::refdata::SiegePlace

use std::collections::BTreeMap;

use packets::agent::entity_spawn::STRUCTURE_DESTROYED;
use packets::agent::siege::{LastName, SiegeUpdate, StructureStatus};
use sro_textdata::characterdata::StructureKind;

use super::tell_those_in;
use crate::clock::unix_now;
use crate::monster::{Monster, Structure};
use crate::persist::Kept;
use crate::refdata::SiegePlace;
use crate::registrar::Registrar;
use crate::sight;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0004_structures.sql")];
    r.persist::<Works>("siege_structures", steps);
    r.state::<Standing>();
    r.on_start(settle);
}

/// What stands at the places, by their numbers. One without a record has what it has at first.
pub(super) struct Works(pub(super) Kept<Built>);

/// The structure at a place.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Built {
    /// Its model, a row of characterdata.
    pub(super) model: u32,
    /// The number of the guild whose players have built it, 0 for what the fortress has itself.
    pub(super) guild: u32,
    /// Of what it loses in a war it is written at its end.
    pub(super) hp: u32,
    pub(super) state: u16,
    /// Since when it stands there, in seconds since 1970.
    pub(super) since: u64,
}

/// The unique ids of the structures, by their fortresses and the places in them.
#[derive(Default)]
struct Standing(BTreeMap<(u32, u32), u32>);

/// The world starts.
fn settle(world: &mut World) {
    for place in world.refdata().siege_places.clone() {
        let built = world.state::<Works>().0.get(place.id).copied();
        let built = built.or_else(|| at_first(world, &place));
        stand(world, &place, built);
    }
}

/// The structure that the data names for the place, whole. Only the places for barricades are
/// empty, as players build those [F OpenVSRO, e404152d5].
fn at_first(world: &World, place: &SiegePlace) -> Option<Built> {
    let is_empty = kind_of(world, place) == Some(StructureKind::Barricade);
    (!is_empty).then(|| whole(world, place.structure, 0))
}

/// The structure `model` of `guild`, built just now.
fn whole(world: &World, model: u32, guild: u32) -> Built {
    let data = world.refdata().structure(model);
    Built {
        model,
        guild,
        hp: data.map_or(0, |(_, data)| data.max_hp),
        state: 0,
        since: unix_now(),
    }
}

/// What kind of structure the place is for.
pub(super) fn kind_of(world: &World, place: &SiegePlace) -> Option<StructureKind> {
    Some(world.refdata().structure(place.structure)?.0)
}

/// The place of a fortress with this number.
pub(super) fn place_of(world: &World, id: u32) -> Option<&SiegePlace> {
    let mut places = world.refdata().siege_places.iter();
    places.find(|place| place.id == id)
}

/// The places of the fortress.
fn places(world: &World, fortress: u32) -> Vec<SiegePlace> {
    let places = world.refdata().siege_places.iter();
    let places = places.filter(|place| place.fortress_id == fortress);
    places.cloned().collect()
}

/// `built` stands at the place from now on instead of what does.
fn put(world: &mut World, place: &SiegePlace, built: Built) {
    let works = &mut world.state_mut::<Works>().0;
    works.insert(place.id, built);
    stand(world, place, Some(built));
}

/// The place has what it has at first.
fn reset(world: &mut World, place: &SiegePlace) {
    world.state_mut::<Works>().0.remove(place.id);
    let first = at_first(world, place);
    stand(world, place, first);
}

/// Who sees the place, sees `built` there instead of what stood there.
fn stand(world: &mut World, place: &SiegePlace, built: Option<Built>) {
    let standing = &mut world.state_mut::<Standing>().0;
    if let Some(uid) = standing.remove(&(place.fortress_id, place.id)) {
        for session in world.observers(uid) {
            world.hide(session, uid);
        }
        world.remove_monster(uid);
        world.shut_structure(place.id, false);
    }
    let refdata = world.refdata();
    let position = refdata.ground.named(&place.name);
    let there = built.and_then(|built| Some((built, refdata.structure(built.model)?, position?)));
    let Some((built, (kind, data), position)) = there else {
        return;
    };
    let structure = Structure {
        kind,
        fortress: place.fortress_id,
        place: place.id,
        state: built.state,
        guild: built.guild,
    };
    let uid = world.put_monster(Monster {
        hp: built.hp,
        still_until: u64::MAX,
        structure: Some(structure),
        ..Monster::new(built.model, data, position)
    });
    let standing = &mut world.state_mut::<Standing>().0;
    standing.insert((place.fortress_id, place.id), uid);
    world.shut_structure(place.id, is_shut(structure));
    sight::monster_returned(world, uid);
}

/// The structure `uid` is written as it is now.
fn keep(world: &mut World, uid: u32) {
    let monster = world.monster(uid);
    let Some((monster, structure)) = monster.and_then(|m| Some((m, m.structure?))) else {
        return;
    };
    let built = Built {
        model: monster.ref_id,
        guild: structure.guild,
        hp: monster.hp,
        state: structure.state,
        since: since(world, structure.place),
    };
    let works = &mut world.state_mut::<Works>().0;
    works.insert(structure.place, built);
}

/// Since when the structure stands at the place ([`Built::since`]), 0 for the one that it has at
/// first.
pub(super) fn since(world: &World, place: u32) -> u64 {
    let built = world.state::<Works>().0.get(place);
    built.map_or(0, |built| built.since)
}

/// A player of the guild has built at the place: a barricade, or the command post of the guild.
pub(super) fn build(world: &mut World, place: &SiegePlace, guild: u32) {
    // Of these two only the place for a command post has a structure before.
    let post = world.refdata().built_up(place.structure, 0);
    let built = whole(world, post.unwrap_or(place.structure), guild);
    put(world, place, built);
    tell(world, place.fortress_id);
}

/// The structure at the place is `model` from now on, whole.
pub(super) fn build_up(world: &mut World, place: &SiegePlace, model: u32) {
    let built = whole(world, model, 0);
    put(world, place, built);
    tell(world, place.fortress_id);
}

/// The structure `uid` is whole again, and a gate shut.
pub(super) fn repair(world: &mut World, uid: u32) {
    if let Some(monster) = world.monster_mut(uid) {
        monster.hp = monster.data.max_hp;
        turn(world, uid, 0);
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
pub(super) fn of(world: &World, fortress: u32) -> impl Iterator<Item = (u32, &Monster, Structure)> {
    let standing = &world.state::<Standing>().0;
    let standing = standing.range((fortress, 0)..=(fortress, u32::MAX));
    standing.filter_map(|(_, uid)| {
        let monster = world.monster(*uid)?;
        Some((*uid, monster, monster.structure?))
    })
}

/// What stands at the place, with its unique id.
pub(super) fn at<'a>(
    world: &'a World,
    place: &SiegePlace,
) -> Option<(u32, &'a Monster, Structure)> {
    let id = place.id;
    of(world, place.fortress_id).find(|(.., structure)| structure.place == id)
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
    keep(world, uid);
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
    let place = place_of(world, structure.place).filter(|place| is_players(world, place));
    if let Some(place) = place.cloned() {
        reset(world, &place);
    }
}

/// What players have built at the place is gone, if they have.
fn take_down(world: &mut World, place: &SiegePlace) {
    if world.state::<Works>().0.get(place.id).is_some() {
        reset(world, place);
    }
}

/// Whether players build at the place in a war, and not the fortress.
fn is_players(world: &World, place: &SiegePlace) -> bool {
    let kind = kind_of(world, place);
    matches!(
        kind,
        Some(StructureKind::CommandPost | StructureKind::Barricade)
    )
}

/// A guild has taken the fortress in the war: what players have built is gone, and every other
/// structure is one step back, but whole [V Shard].
pub(super) fn set_back(world: &mut World, fortress: u32) {
    for place in places(world, fortress) {
        let model = at(world, &place).map(|(_, monster, _)| monster.ref_id);
        match model {
            _ if is_players(world, &place) => take_down(world, &place),
            Some(model) => {
                let step = world.refdata().built_down(model).unwrap_or(model);
                let since = since(world, place.id);
                let whole = whole(world, step, 0);
                put(world, &place, Built { since, ..whole });
            }
            None => {}
        }
    }
    tell(world, fortress);
}

/// The war is over, and the fortress is held as before: what players have built is gone. The
/// other structures stay as they are, and what is destroyed stays so until it is repaired
/// [V Shard].
pub(super) fn rest(world: &mut World, fortress: u32) {
    for place in places(world, fortress) {
        let uid = at(world, &place).map(|(uid, ..)| uid);
        match uid {
            _ if is_players(world, &place) => take_down(world, &place),
            Some(uid) => keep(world, uid),
            None => {}
        }
    }
    tell(world, fortress);
}

/// The fortress has a new holder after the war: its structures are the first ones again, whole
/// [V Shard].
pub(super) fn renew(world: &mut World, fortress: u32) {
    for place in places(world, fortress) {
        reset(world, &place);
    }
    tell(world, fortress);
}

/// Everybody in the fortress is told how its structures are.
pub(super) fn tell(world: &mut World, fortress: u32) {
    let list = list(world, fortress);
    tell_those_in(world, fortress, list);
}

/// How the structures of the fortress are.
pub(super) fn list(world: &World, fortress: u32) -> SiegeUpdate {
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
    SiegeUpdate::Structures {
        fortress_id: fortress,
        structures: structures.collect(),
    }
}
