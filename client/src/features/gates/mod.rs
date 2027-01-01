//! What the player sees of a gate. A building stands on the map already and gets something to
//! click on. What an item opened has a model of its own, and only the character that opened it
//! sees it [F OpenVSRO, e404152d5: CITeleportGate].

use bevy::prelude::*;

use packets::agent::entity_spawn::Pass;

use crate::plugins::dynamic_resource_loader::{load_creature, MirroredResource};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::net::entities::{CharacterRef, Gate, GateVolumeNeeded};
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;
use crate::util::mesh::needs_winding_reversal;

#[derive(Default)]
pub struct GatesPlugin;

impl Plugin for GatesPlugin {
    fn build(&self, app: &mut App) {
        let in_the_world = in_state(SceneState::GameWorld).and_then(own_name_is_known);
        app.add_systems(Update, show_gates.run_if(in_the_world));
    }
}

/// A gate can come into view before the player's own data.
fn own_name_is_known(player: Res<PlayerVitals>) -> bool {
    !player.name.is_empty()
}

fn show_gates(
    gates: Query<(Entity, &Gate, &CharacterRef, &Transform), Added<Gate>>,
    player: Res<PlayerVitals>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (entity, gate, building, place) in &gates {
        let mut entity = commands.entity(entity);
        if matches!(&gate.pass, Pass::Character(name) if *name != player.name) {
            entity.despawn();
            continue;
        }
        let Some(model) = tables.teleport.owner_model(building.0 as i32) else {
            entity.insert(GateVolumeNeeded);
            continue;
        };
        if needs_winding_reversal(&place.to_matrix()) {
            entity.insert(MirroredResource);
        }
        load_creature(&mut entity, &asset_server, model.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::bsr::resource::SroResource;
    use crate::assets::cpd::CpdAsset;
    use crate::assets::textdata::teleport::{GateBuilding, TeleportTable};
    use crate::plugins::dynamic_resource_loader::UnloadedResource;
    use crate::plugins::textdata::ClientTeleport;
    use crate::util::mesh::mirrored;

    const TOWN_GATE: u32 = 2094;
    const HOLE: u32 = 19556;

    fn building(codename: &str, model: Option<&str>) -> GateBuilding {
        GateBuilding {
            codename: codename.into(),
            name_key: format!("SN_{codename}"),
            kind: 0,
            place: None,
            height: 0.0,
            radius: 0.0,
            model: model.map(str::to_owned),
            fortress: None,
        }
    }

    #[test]
    fn a_gate_that_an_item_opened_is_there_for_who_opened_it() {
        let buildings = [
            (TOWN_GATE as i32, building("STORE_CH_GATE", None)),
            (
                HOLE as i32,
                building("INS_QUEST_TELEPORT", Some("data://hole.bsr")),
            ),
        ];
        let table = TeleportTable {
            buildings: buildings.into(),
            ..default()
        };
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<SroResource>()
            .init_asset::<CpdAsset>()
            .insert_resource(Tables {
                teleport: ClientTeleport::from_table(table),
                ..default()
            })
            .init_resource::<PlayerVitals>()
            .add_systems(Update, show_gates.run_if(own_name_is_known));
        let mut comes = |building, pass| {
            let place = mirrored(Transform::IDENTITY);
            let opened_with = 0;
            let gate = Gate { pass, opened_with };
            let gate = (gate, CharacterRef(building), place);
            app.world_mut().spawn(gate).id()
        };
        let town = comes(TOWN_GATE, Pass::EVERYBODY);
        let own = comes(HOLE, Pass::Character("Ada".into()));
        let foreign = comes(HOLE, Pass::Character("Bo".into()));

        app.update();
        app.world_mut().resource_mut::<PlayerVitals>().name = "Ada".into();
        app.update();

        let world = app.world();
        assert!(world.get::<GateVolumeNeeded>(town).is_some());
        assert!(world.get::<UnloadedResource>(town).is_none());
        let model = &world.get::<UnloadedResource>(own).unwrap().0;
        assert_eq!(model.path().unwrap().to_string(), "data://hole.bsr");
        assert!(world.get::<MirroredResource>(own).is_some());
        assert!(world.get::<GateVolumeNeeded>(own).is_none());
        assert!(world.get_entity(foreign).is_err());
    }
}
