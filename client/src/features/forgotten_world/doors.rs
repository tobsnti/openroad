//! The doors that bar the way in a world until somebody has earned it
//! [F OpenVSRO, e404152d5: CIEventRuntimeObj].
//!
//! Idea: a shut door has a body, an open one has none. So nobody sees an open one, and nobody
//! runs against it. In a ship the floor itself holds people back where the door is ([`ShutPlace`]).

use bevy::prelude::*;
use packets::agent::structure::{StructureChange, StructureUpdate};

use crate::commands::SpawnedFromResource;
use crate::plugins::dynamic_resource_loader::{MirroredResource, UnloadedResource};
use crate::plugins::nav::ShutPlace;
use crate::plugins::net::entities::{Door, NetworkEntities};
use crate::plugins::textdata::Tables;
use crate::util::mesh::needs_winding_reversal;

pub(super) fn hear(
    mut updates: MessageReader<StructureUpdate>,
    index: Res<NetworkEntities>,
    mut doors: Query<&mut Door>,
) {
    for update in updates.read() {
        let StructureChange::Door { is_open } = update.change;
        let door = index.get(update.unique_id);
        if let Some(mut door) = door.and_then(|door| doors.get_mut(door).ok()) {
            door.is_open = is_open;
        }
    }
}

pub(super) fn bar(
    doors: Query<(Entity, &Door), Changed<Door>>,
    tables: Res<Tables>,
    mut commands: Commands,
) {
    for (entity, door) in &doors {
        let mut entity = commands.entity(entity);
        match tables.event_zones.get(door.zone) {
            Some(zone) if !door.is_open => entity.insert(ShutPlace(zone.name.clone())),
            _ => entity.try_remove::<ShutPlace>(),
        };
    }
}

/// The body can still be loading when the door opens.
pub(super) fn show(
    doors: Query<(
        Entity,
        &Door,
        &Transform,
        Has<UnloadedResource>,
        Option<&Children>,
    )>,
    bodies: Query<(), With<SpawnedFromResource>>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (entity, door, place, is_loading, children) in &doors {
        let mut children = children.into_iter().flat_map(|children| children.iter());
        let body = children.find(|child| bodies.contains(*child));
        if door.is_open {
            if is_loading {
                commands.entity(entity).try_remove::<UnloadedResource>();
            }
            if let Some(body) = body {
                commands.entity(body).try_despawn();
            }
        } else if body.is_none() && !is_loading {
            let Some(model) = model(&tables, door.zone) else {
                continue;
            };
            let mut door = commands.entity(entity);
            if needs_winding_reversal(&place.to_matrix()) {
                door.insert(MirroredResource);
            }
            door.insert(UnloadedResource(asset_server.load(model)));
        }
    }
}

/// What the door at this place looks like.
fn model(tables: &Tables, zone: u32) -> Option<String> {
    let looks = &tables.event_zones.get(zone)?.object;
    let looks = tables.character_index.id(looks)?;
    let characters = &tables.character_data;
    characters.model_path(characters.get(&looks)?)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use sro_textdata::Table;

    use super::*;
    use crate::assets::bsr::resource::SroResource;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::test_row;
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::textdata::{ClientCharacterData, ClientCharacterIndex};
    use crate::util::mesh::mirrored;

    const DOOR: u32 = 7;
    const ZONE: u32 = 236;

    fn turns(app: &mut App, is_open: bool) {
        let change = StructureChange::Door { is_open };
        let unique_id = DOOR;
        app.world_mut()
            .write_message(StructureUpdate { unique_id, change });
        app.update();
    }

    #[test]
    fn a_door_has_a_body_while_it_is_shut() {
        let mut looks = vec!["0".to_owned(); 105];
        (looks[2], looks[52]) = ("GATE".to_owned(), "Dun\\gate.bsr".to_owned());
        let looks = CharacterData(HashMap::from([(1, test_row(looks))]));
        let zones = format!("1\t{ZONE}\tPOS_GATE\tOBJECT\t4\t2\t0\t0\t0\tGATE\txxx\txxx\txxx\txxx");
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<SroResource>()
            .init_resource::<NetworkEntities>()
            .insert_resource(Tables {
                character_data: ClientCharacterData::from_table(looks),
                character_index: ClientCharacterIndex::from_pairs([("GATE".to_owned(), 1)]),
                event_zones: Table::parse(&zones).unwrap(),
                ..default()
            })
            .add_message::<StructureUpdate>()
            .add_systems(Update, (hear, bar, show).chain());
        let (zone, is_open) = (ZONE, false);
        let door = (Door { zone, is_open }, mirrored(Transform::IDENTITY));
        let door = app.world_mut().spawn((NetworkId(DOOR), door)).id();

        app.update();
        let model = &app.world().get::<UnloadedResource>(door).unwrap().0;
        assert_eq!(model.path().unwrap().to_string(), "data://res/Dun/gate.bsr");
        assert!(app.world().get::<MirroredResource>(door).is_some());
        assert_eq!(app.world().get::<ShutPlace>(door).unwrap().0, "POS_GATE");

        // The body is not there yet.
        turns(&mut app, true);
        assert!(app.world().get::<UnloadedResource>(door).is_none());
        assert!(app.world().get::<ShutPlace>(door).is_none());

        turns(&mut app, false);
        let mut shut = app.world_mut().entity_mut(door);
        assert!(shut.take::<UnloadedResource>().is_some());
        let body = (SpawnedFromResource(Handle::default()), ChildOf(door));
        let body = app.world_mut().spawn(body).id();
        app.update();
        assert!(app.world().get::<UnloadedResource>(door).is_none());

        turns(&mut app, true);
        assert!(app.world().get_entity(body).is_err());
        assert!(app.world().get_entity(door).is_ok());
    }
}
