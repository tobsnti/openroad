//! The effects that a creature gives off as long as it is there, its corpse as well. They are
//! the rows `EFFECT_AM_<codename>` of `skilleffect.txt`, as if they were a skill
//! [F OpenVSRO, e404152d5].

use bevy::prelude::*;

use super::status::spawn_buff_auras;
use crate::commands::SkeletonBinding;
use crate::plugins::net::entities::CharacterRef;
use crate::plugins::textdata::Tables;

/// Hangs them on the bones of every body that has loaded, with which they go.
pub(super) fn show_kept(
    bodies: Query<(Entity, &ChildOf), Added<SkeletonBinding>>,
    skeletons: Query<&SkeletonBinding>,
    characters: Query<&CharacterRef>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (body, child_of) in &bodies {
        let Ok(character) = characters.get(child_of.parent()) else {
            continue;
        };
        let row = tables.character_data.get(&(character.0 as i32));
        let effects = tables.skill_effects.character(row);
        if let Some(rows) = effects.and_then(|effects| tables.skill_effects.get(&effects.keep)) {
            spawn_buff_auras(rows, body, &skeletons, &asset_server, &mut commands);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use bevy::app::TaskPoolPlugin;
    use bevy::asset::AssetPlugin;

    use super::*;
    use crate::assets::efp::JMXVEFF;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::test_row;
    use crate::plugins::textdata::{ClientCharacterData, ClientSkillEffects};

    const SNAKE: u32 = 4;
    const WOLF: u32 = 5;

    fn tables() -> Tables {
        let kinds = [(SNAKE, "SNAKE"), (WOLF, "WOLF")].map(|(id, name)| {
            let mut row = vec![String::from("0"); 105];
            row[2] = name.to_string();
            (id as i32, test_row(row))
        });
        let glow = ["EFFECT_AM_SNAKE", "ACT_L", "glow.efp", "Tail"];
        Tables {
            character_data: ClientCharacterData::from_table(CharacterData(kinds.into())),
            skill_effects: ClientSkillEffects::from_emissions(&[glow]),
            ..default()
        }
    }

    /// Both have a tail, and only the snake glows there.
    #[test]
    fn a_creature_gives_off_the_effects_of_its_kind() {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<JMXVEFF>()
            .insert_resource(tables())
            .add_systems(Update, show_kept);
        let tails = [SNAKE, WOLF].map(|kind| {
            let world = app.world_mut();
            let tail = world.spawn_empty().id();
            let body = SkeletonBinding {
                bones: HashMap::from([("Tail".to_string(), tail)]),
                bind_poses: HashMap::new(),
            };
            let creature = world.spawn(CharacterRef(kind)).id();
            world.spawn((body, ChildOf(creature)));
            tail
        });
        app.update();
        app.update();
        let glows = tails.map(|tail| app.world().get::<Children>(tail).map_or(0, |at| at.len()));
        assert_eq!(glows, [1, 0]);
    }
}
