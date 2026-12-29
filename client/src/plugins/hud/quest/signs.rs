//! The sign over an NPC that has something to do with the quests of the player.
//!
//! The server says which NPC has which mark (`net/quest.rs`). Each mark has an effect in
//! `skilleffect.txt`, whose model hangs over the head of the NPC [F OpenVSRO, e404152d5].

use std::collections::HashMap;

use bevy::prelude::*;
use packets::agent::quest::{QUEST_MARK_COMPLETE, QUEST_MARK_HARD, QUEST_MARK_OPEN};

use crate::plugins::dynamic_resource_loader::{MirroredResource, UnloadedResource};
use crate::plugins::hud::head::Head;
use crate::plugins::hud::nameplates::NAME_GAP;
use crate::plugins::net::entities::{NetworkEntities, NetworkId};
use crate::plugins::net::quest::QuestMarks;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// The sign is over the name. In the original a name hangs 2 over the head
/// [F OpenVSRO, e404152d5], ours hangs higher, and the sign with it.
const RAISED: f32 = NAME_GAP - 2.0;

/// The mark an NPC shows now, a `QUEST_MARK_*`.
#[derive(Component)]
struct QuestSign(u8);

/// A model of a sign, a child of its NPC, and where it is over the head.
#[derive(Component)]
struct SignModel(Vec3);

/// The rows of a mark in `skilleffect.txt` [F OpenVSRO, e404152d5].
fn codename(mark: u8) -> &'static str {
    match mark {
        QUEST_MARK_OPEN => "SYSTEM_EXCLAMATION_GOING",
        QUEST_MARK_COMPLETE => "SYSTEM_EXCLAMATION_END",
        QUEST_MARK_HARD => "SYSTEM_QUEST_MARK2",
        _ => "SYSTEM_EXCLAMATION_START",
    }
}

/// An NPC that comes back into view is another entity and gets its sign anew.
#[allow(clippy::too_many_arguments)]
fn show_signs(
    marks: Res<QuestMarks>,
    entities: Res<NetworkEntities>,
    signs: Query<(Entity, &QuestSign)>,
    models: Query<(Entity, &ChildOf), With<SignModel>>,
    mirrored: Query<(), With<MirroredResource>>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let in_view = |(npc, mark)| Some((entities.get(npc)?, mark));
    let mut marked: HashMap<Entity, u8> = marks.over_npcs().filter_map(in_view).collect();
    for (npc, sign) in &signs {
        if marked.get(&npc) == Some(&sign.0) {
            marked.remove(&npc);
            continue;
        }
        for (model, _) in models.iter().filter(|(_, at)| at.parent() == npc) {
            commands.entity(model).try_despawn();
        }
        commands.entity(npc).try_remove::<QuestSign>();
    }
    for (npc, mark) in marked {
        commands.entity(npc).try_insert(QuestSign(mark));
        let rows = tables.skill_effects.get(codename(mark));
        for row in rows.into_iter().flat_map(|rows| &rows.emissions) {
            let mut model = commands.spawn((
                Name::from("quest sign"),
                SignModel(row.start_offset + Vec3::Y * RAISED),
                UnloadedResource(asset_server.load(format!("data://{}", row.efp_path))),
                Transform::default(),
                Visibility::default(),
                ChildOf(npc),
            ));
            if mirrored.contains(npc) {
                model.insert(MirroredResource);
            }
        }
    }
}

/// How tall an NPC is gets known with its model, which may come after the sign.
fn place_signs(mut models: Query<(&SignModel, &ChildOf, &mut Transform)>, npcs: Query<Head>) {
    for (sign, npc, mut place) in &mut models {
        if let Ok(head) = npcs.get(npc.parent()) {
            place.set_if_neq(Transform::from_translation(sign.0 + Vec3::Y * head.top()));
        }
    }
}

pub struct QuestSignsPlugin;

impl Plugin for QuestSignsPlugin {
    fn build(&self, app: &mut App) {
        let someone_new = any_match_filter::<Added<NetworkId>>;
        let news = resource_changed::<QuestMarks>.or_eager(someone_new);
        app.add_systems(
            Update,
            (show_signs.run_if(news), place_signs)
                .chain()
                .run_if(in_state(SceneState::GameWorld)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::bsr::resource::SroResource;
    use crate::plugins::hud::head::MAN;
    use crate::plugins::net::entities::NetworkEntitiesPlugin;
    use crate::plugins::net::quest::QuestMarkPlugin;
    use crate::plugins::textdata::ClientSkillEffects;
    use bevy::state::app::StatesPlugin;
    use packets::agent::ingame::CharacterDataBegin;
    use packets::agent::quest::{QuestMarkAdd, QuestMarkRemove, QUEST_MARK_NEW};

    const NPC: u32 = 243;

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            StatesPlugin,
            AssetPlugin::default(),
            NetworkEntitiesPlugin,
            QuestMarkPlugin,
            QuestSignsPlugin,
        ))
        .insert_state(SceneState::GameWorld)
        .init_asset::<SroResource>()
        .insert_resource(Tables {
            skill_effects: ClientSkillEffects::from_emissions(&[
                ["SYSTEM_EXCLAMATION_START", "ACT_S", "start.bsr", "*"],
                ["SYSTEM_EXCLAMATION_END", "ACT_S", "end.bsr", "*"],
            ]),
            ..default()
        })
        .add_message::<CharacterDataBegin>()
        .add_message::<QuestMarkAdd>()
        .add_message::<QuestMarkRemove>();
        app
    }

    fn comes_into_view(app: &mut App) -> Entity {
        let npc = (NetworkId(NPC), Transform::default());
        app.world_mut().spawn(npc).id()
    }

    fn mark(app: &mut App, mark_id: u32, mark: u8) {
        app.world_mut().write_message(QuestMarkAdd {
            mark_id,
            flags: 0x82,
            mark,
            region: 25000,
            x: 1584,
            y: 0,
            z: 1407,
            target_unique_id: Some(NPC),
        });
    }

    /// The models over this NPC, and how high each is.
    fn over(app: &mut App, npc: Entity) -> Vec<(String, f32)> {
        // A mark may come after the signs had their turn.
        app.update();
        app.update();
        let mut models = app
            .world_mut()
            .query::<(&UnloadedResource, &Transform, &ChildOf)>();
        models
            .iter(app.world())
            .filter(|(.., at)| at.parent() == npc)
            .map(|(model, place, _)| {
                let file = model.0.path().unwrap().path().display();
                (file.to_string(), place.translation.y)
            })
            .collect()
    }

    #[test]
    fn a_marked_npc_has_the_sign_of_its_mark_over_its_name() {
        let mut app = app();
        let npc = comes_into_view(&mut app);
        assert!(over(&mut app, npc).is_empty());

        let sign = |file: &str| [(file.to_string(), MAN + RAISED)];
        mark(&mut app, 1, QUEST_MARK_NEW);
        assert_eq!(over(&mut app, npc), sign("start.bsr"));

        let done = QuestMarkRemove { mark_id: 1 };
        app.world_mut().write_message(done);
        mark(&mut app, 2, QUEST_MARK_COMPLETE);
        assert_eq!(over(&mut app, npc), sign("end.bsr"));

        app.world_mut().despawn(npc);
        let npc = comes_into_view(&mut app);
        assert_eq!(over(&mut app, npc), sign("end.bsr"));

        let paid = QuestMarkRemove { mark_id: 2 };
        app.world_mut().write_message(paid);
        assert!(over(&mut app, npc).is_empty());
    }
}
