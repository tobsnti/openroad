//! What is seen where a monster was caught for a quest (0x330F).
//!
//! The monster is gone in the same frame, and a companion of its owner stands there. So the
//! burst hangs on neither: it stays at the place.

use bevy::prelude::*;
use packets::agent::pet::MonsterCaught;

use super::cast::spawn_impact_effect;
use crate::plugins::net::entities::NetworkEntities;
use crate::plugins::textdata::Tables;

/// Its rows in `skilleffect.txt`, as if it were a skill [F OpenVSRO, e404152d5].
const CODENAME: &str = "SYSTEM_MONSTER_CAPTURE";

/// Runs before what the server takes from the view goes.
pub(super) fn show_catches(
    mut caught: MessageReader<MonsterCaught>,
    net: Res<NetworkEntities>,
    places: Query<&GlobalTransform>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for caught in caught.read() {
        let place = net.get(caught.monster).and_then(|it| places.get(it).ok());
        let Some((place, rows)) = place.zip(tables.skill_effects.get(CODENAME)) else {
            continue;
        };
        for row in &rows.emissions {
            let at = place.translation() + row.start_offset;
            let efp = &row.efp_path;
            spawn_impact_effect(&mut commands, &asset_server, efp, Quat::IDENTITY, at, 0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::TaskPoolPlugin;
    use bevy::asset::AssetPlugin;

    use super::*;
    use crate::assets::efp::JMXVEFF;
    use crate::plugins::effects::components::OneShotEffect;
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::textdata::ClientSkillEffects;

    #[test]
    fn the_burst_outlasts_the_monster_where_it_stood() {
        fn take_away(monsters: Query<Entity, With<NetworkId>>, mut commands: Commands) {
            for monster in &monsters {
                commands.entity(monster).despawn();
            }
        }
        let burst = [CODENAME, "ACT_S", "caught.efp", "none"];
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<JMXVEFF>()
            .init_resource::<NetworkEntities>()
            .insert_resource(Tables {
                skill_effects: ClientSkillEffects::from_emissions(&[burst]),
                ..default()
            })
            .add_message::<MonsterCaught>()
            .add_systems(Update, (show_catches, take_away).chain());
        let there = Vec3::new(3.0, 4.0, 5.0);
        let place = GlobalTransform::from_translation(there);
        app.world_mut().spawn((NetworkId(7), place));
        for monster in [7, 8] {
            app.world_mut().write_message(MonsterCaught {
                skill_object: 0,
                monster,
            });
        }
        app.update();
        let world = app.world_mut();
        assert_eq!(world.query::<&NetworkId>().iter(world).count(), 0);
        let mut bursts = world.query_filtered::<&Transform, With<OneShotEffect>>();
        let bursts: Vec<Vec3> = bursts.iter(world).map(|it| it.translation).collect();
        assert_eq!(bursts, [there]);
    }
}
