//! The glow of a character in berserk: a burst when it begins, and loops that
//! last until its body state is another one [F OpenVSRO, e404152d5].
//!
//! A character with a hwan level (0x30DF) glows in another way, and so does one
//! whose party is in berserk beside it. Our server gives no level, so neither is
//! shown.

use bevy::prelude::*;
use packets::agent::prelude::BODY_STATE_BERSERK;

use super::status::spawn_buff_auras;
use crate::commands::SkeletonBinding;
use crate::plugins::net::entities::BodyState;
use crate::plugins::textdata::Tables;

/// Its rows in `skilleffect.txt`.
const GLOW: &str = "SYSTEM_CH_HWANMODE";

/// The loops of the glow a character shows.
#[derive(Component)]
pub(super) struct BerserkGlow(Vec<Entity>);

pub(super) fn show_berserk(
    characters: Query<(Entity, &BodyState, &Children, Option<&BerserkGlow>)>,
    skeletons: Query<&SkeletonBinding>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (who, state, children, glow) in characters.iter() {
        match (state.0 == BODY_STATE_BERSERK, glow) {
            (true, None) => {
                // Until its body is there, nothing can hang on its bones.
                let Some(body) = children.iter().find(|child| skeletons.contains(*child)) else {
                    continue;
                };
                let rows = tables.skill_effects.get(GLOW);
                let loops = rows.map(|rows| {
                    spawn_buff_auras(rows, body, &skeletons, &asset_server, &mut commands)
                });
                let glow = BerserkGlow(loops.unwrap_or_default());
                commands.entity(who).try_insert(glow);
            }
            (false, Some(glow)) => {
                for effect in &glow.0 {
                    commands.entity(*effect).try_despawn();
                }
                commands.entity(who).try_remove::<BerserkGlow>();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use bevy::app::TaskPoolPlugin;
    use bevy::asset::AssetPlugin;
    use packets::agent::prelude::BODY_STATE_NONE;

    use super::*;
    use crate::assets::efp::JMXVEFF;
    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::plugins::textdata::ClientSkillEffects;

    fn row(width: usize, cells: &[(usize, &str)]) -> String {
        let mut row = vec![""; width];
        for &(at, cell) in cells {
            row[at] = cell;
        }
        row.join("\t")
    }

    /// Tables with a glow of one burst and one loop.
    fn tables() -> Tables {
        let effect = |phase: &str, file: &str, bone: &str| {
            row(28, &[(1, GLOW), (2, phase), (18, file), (19, bone)])
        };
        let sheet = [
            "#section\tskillaniset2".to_string(),
            row(27, &[(0, "1"), (2, GLOW)]),
            "#section\tskilleffectset".to_string(),
            effect("ACT_S", "burst.efp", "Bip01"),
            effect("ACT_L", "keep.efp", "Bip01 Spine"),
        ];
        let effects = parse_skilleffect(&sheet.join("\n")).expect("two sections of a sheet");
        Tables {
            skill_effects: ClientSkillEffects::from_table(effects),
            ..default()
        }
    }

    /// A body comes later than the state its character spawned with. The burst
    /// ends by itself, the loop with the berserk.
    #[test]
    fn a_character_glows_as_long_as_its_berserk_lasts() {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<JMXVEFF>()
            .insert_resource(tables())
            .add_systems(Update, show_berserk);
        let world = app.world_mut();
        let hero = world.spawn(BodyState(BODY_STATE_BERSERK)).id();
        let [root, spine] = [(); 2].map(|()| world.spawn_empty().id());
        app.update();

        let bones = [("Bip01", root), ("Bip01 Spine", spine)];
        let bones = bones.map(|(name, bone)| (name.to_string(), bone));
        let body = SkeletonBinding {
            bones: HashMap::from(bones),
            bind_poses: HashMap::new(),
        };
        app.world_mut().spawn((body, ChildOf(hero)));
        let effects = |app: &App| {
            [root, spine].map(|bone| app.world().get::<Children>(bone).map_or(0, |at| at.len()))
        };
        for _ in 0..3 {
            app.update();
            assert_eq!(effects(&app), [1, 1]);
        }

        let mut hero = app.world_mut().entity_mut(hero);
        hero.insert(BodyState(BODY_STATE_NONE));
        app.update();
        assert_eq!(effects(&app), [1, 0]);
    }
}
