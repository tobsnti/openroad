//! What is seen where a monster was caught for a quest (0x330F).
//!
//! The monster is gone in the same frame, and a companion of its owner stands there. So the
//! burst hangs on neither: it stays at the place.

use bevy::prelude::*;
use packets::agent::pet::MonsterCaught;

use super::cast::spawn_impact_effect;
use super::ground::SkillObject;
use crate::plugins::net::entities::NetworkEntities;
use crate::plugins::textdata::Tables;

/// Its rows in `skilleffect.txt`, as if it were a skill, where no trap on the ground caught
/// the monster. One that did has rows of its own [F OpenVSRO, e404152d5].
const CODENAME: &str = "SYSTEM_MONSTER_CAPTURE";

/// Runs before what the server takes from the view goes.
pub(super) fn show_catches(
    mut caught: MessageReader<MonsterCaught>,
    net: Res<NetworkEntities>,
    places: Query<&GlobalTransform>,
    traps: Query<&SkillObject>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for caught in caught.read() {
        let place = net.get(caught.monster).and_then(|it| places.get(it).ok());
        let trap = net
            .get(caught.skill_object)
            .and_then(|it| traps.get(it).ok());
        let skill = match trap {
            Some(SkillObject(skill)) => tables.skill_data.look(*skill),
            None => Some(CODENAME),
        };
        let rows = skill.and_then(|skill| tables.skill_effects.get(skill));
        let Some((place, rows)) = place.zip(rows) else {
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
    use crate::assets::textdata::test_row;
    use crate::plugins::effects::components::OneShotEffect;
    use crate::plugins::effects::spawn::DelayedEffect;
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::textdata::{ClientSkillData, ClientSkillEffects};

    const TRAP: u32 = 9;
    const THERE: Vec3 = Vec3::new(3.0, 4.0, 5.0);

    /// The bursts and where they are, when the `skill_object` caught two monsters. The client
    /// was shown only one of them, [`THERE`]. All are gone in the same frame.
    fn bursts(skill_object: u32) -> Vec<(String, Vec3)> {
        fn take_away(all: Query<Entity, With<NetworkId>>, mut commands: Commands) {
            for entity in &all {
                commands.entity(entity).despawn();
            }
        }
        let emissions = [
            [CODENAME, "ACT_S", "caught.efp", "none"],
            ["TRAP", "ACT_S", "trapped.efp", "none"],
        ];
        let mut columns = vec!["0".to_string(); 119];
        (columns[1], columns[5]) = ("1".to_string(), "TRAP".to_string());
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<JMXVEFF>()
            .init_resource::<NetworkEntities>()
            .insert_resource(Tables {
                skill_data: ClientSkillData::from_rows([(1, test_row(columns))]),
                skill_effects: ClientSkillEffects::from_emissions(&emissions),
                ..default()
            })
            .add_message::<MonsterCaught>()
            .add_systems(Update, (show_catches, take_away).chain());
        let place = GlobalTransform::from_translation(THERE);
        app.world_mut().spawn((NetworkId(7), place));
        app.world_mut().spawn((NetworkId(TRAP), SkillObject(1)));
        for monster in [7, 8] {
            app.world_mut().write_message(MonsterCaught {
                skill_object,
                monster,
            });
        }
        app.update();
        let world = app.world_mut();
        assert_eq!(world.query::<&NetworkId>().iter(world).count(), 0);
        let mut bursts =
            world.query_filtered::<(&DelayedEffect, &Transform), With<OneShotEffect>>();
        let bursts = bursts.iter(world).map(|(effect, at)| {
            let file = effect.handle.path().unwrap().to_string();
            (file, at.translation)
        });
        bursts.collect()
    }

    #[test]
    fn the_burst_outlasts_the_monster_where_it_stood() {
        let burst = ("particles://caught.efp".to_string(), THERE);
        assert_eq!(bursts(0), [burst]);
    }

    #[test]
    fn a_trap_has_a_burst_of_its_own() {
        let burst = ("particles://trapped.efp".to_string(), THERE);
        assert_eq!(bursts(TRAP), [burst]);
    }
}
