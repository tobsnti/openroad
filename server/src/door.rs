//! The doors that stand in a world until what it asks of those in it is done. Each layer has its
//! own, shut at first [F OpenVSRO, e404152d5]: a shut one is in the way of everybody
//! ([`Ground::shut`]), and an open one no client shows, though each that is near still knows it.
//! Only where the user's data lacks what opens them ([`RefData::missing_triggers`]), they stand
//! open from the first.
//!
//! [`Ground::shut`]: crate::ground::Ground::shut

use std::collections::BTreeMap;

use packets::agent::entity_spawn::{SpawnKind, SpawnedEntity};
use packets::agent::structure::{StructureChange, StructureUpdate};
use packets::Packet;

use crate::layer::Layer;
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::sight;
use crate::store::Position;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Doors>();
    r.on_start(|world| put_up(world, Layer::SHARED));
    r.on_open(put_up);
    r.on_close(|world, layer| {
        let doors = &mut world.state_mut::<Doors>().0;
        doors.retain(|_, door| door.position.layer != layer);
    });
}

/// Those there are, by unique id.
#[derive(Default)]
struct Doors(BTreeMap<u32, Door>);

#[derive(Clone, Debug, PartialEq)]
pub struct Door {
    /// The building of its record, one for all doors. What a door looks like follows from its zone.
    pub ref_id: u32,
    /// The number of its zone in `eventzonedata.txt`.
    pub zone: u32,
    /// The name of the zone, and of the object of the map that is where it is.
    pub name: String,
    pub position: Position,
    pub is_open: bool,
}

/// Its record in a spawn.
pub(crate) fn entity(uid: u32, door: &Door) -> SpawnedEntity {
    SpawnedEntity {
        ref_id: door.ref_id,
        unique_id: uid,
        position: door.position.into(),
        name: None,
        guild: None,
        movement: None,
        state: None,
        spawn_rarity: None,
        talk_options: Vec::new(),
        interaction: None,
        kind: SpawnKind::Door {
            zone: door.zone,
            is_open: door.is_open,
        },
    }
}

/// The doors of `layer` stand in it. Nobody is there yet.
fn put_up(world: &mut World, layer: Layer) {
    for door in doors_in(world.refdata(), layer) {
        world.shut_object(layer, &door.name, !door.is_open);
        let uid = world.place(sight::square(door.position));
        world.state_mut::<Doors>().0.insert(uid, door);
    }
}

/// The doors of `layer` at first: in a copy of a world those in the land that one comes into it in,
/// which is all the land that the original gives the worlds with doors. The layer that all share
/// has every one that the map has a place for.
fn doors_in(refdata: &RefData, layer: Layer) -> Vec<Door> {
    let mut buildings = refdata.teleports().buildings.iter();
    let building = buildings.find(|(_, building)| building.is_door());
    let Some(ref_id) = building.and_then(|(id, _)| u32::try_from(*id).ok()) else {
        return Vec::new();
    };
    let start = refdata.world_of(layer).and_then(|world| world.start);
    let land = start.and_then(|start| refdata.land(start.region));
    let doors = refdata.doors.iter().filter_map(|(zone, name)| {
        let position = refdata.ground.named(name)?.in_layer(layer);
        let is_in_it = || land.is_some() && refdata.land(position.region) == land;
        (layer == Layer::SHARED || is_in_it()).then(|| Door {
            ref_id,
            zone: *zone,
            name: name.clone(),
            position,
            is_open: !refdata.missing_triggers.is_empty(),
        })
    });
    doors.collect()
}

impl World {
    pub(crate) fn door(&self, uid: u32) -> Option<&Door> {
        self.state::<Doors>().0.get(&uid)
    }

    /// The door `name` of `layer` opens or shuts, and whoever knows it is told (0x351E).
    pub(crate) fn switch_door(&mut self, layer: Layer, name: &str, is_open: bool) {
        let mut doors = self.state_mut::<Doors>().0.iter_mut();
        let its = doors.find(|(_, door)| door.position.layer == layer && door.name == name);
        let Some((uid, door)) = its.filter(|(_, door)| door.is_open != is_open) else {
            return;
        };
        let unique_id = *uid;
        door.is_open = is_open;
        self.shut_object(layer, name, !is_open);
        let change = StructureChange::Door { is_open };
        let observers = self.observers(unique_id);
        let update = StructureUpdate { unique_id, change };
        self.broadcast(&observers, Packet::StructureUpdate(update));
    }
}
