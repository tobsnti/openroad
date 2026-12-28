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
use crate::plugins::net::entities::NetworkEntities;
use crate::plugins::net::quest::QuestMarks;
use crate::plugins::textdata::Tables;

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
pub fn show_signs(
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
pub fn place_signs(mut models: Query<(&SignModel, &ChildOf, &mut Transform)>, npcs: Query<Head>) {
    for (sign, npc, mut place) in &mut models {
        if let Ok(head) = npcs.get(npc.parent()) {
            place.set_if_neq(Transform::from_translation(sign.0 + Vec3::Y * head.top()));
        }
    }
}
