//! What a skill leaves on the ground: a trap or a healing circle. It has no model, only the
//! effect that `skilleffect.txt` names as the skill's "Skill Object". That plays where the
//! object lies until the server takes the object away.

use bevy::prelude::*;

use crate::plugins::effects::EffectCommandsExt;
use crate::plugins::nav::NavLocation;
use crate::plugins::textdata::Tables;

/// The object that the skill with this id left on the ground.
#[derive(Component)]
#[require(NavLocation, Visibility)]
pub struct SkillObject(pub u32);

/// Plays the effect of each new [`SkillObject`].
pub fn show_skill_objects(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    tables: Res<Tables>,
    objects: Query<(Entity, &SkillObject), Added<SkillObject>>,
) {
    for (entity, &SkillObject(skill_id)) in &objects {
        let look = tables.skill_data.look(skill_id);
        let entry = look.and_then(|look| tables.skill_effects.get(look));
        let Some(path) = entry.and_then(|entry| entry.aniset.on_ground.as_ref()) else {
            warn!("skills: no effect for what skill {skill_id} left on the ground");
            continue;
        };
        let effect = asset_server.load(format!("particles://{path}"));
        commands.attach_effect(effect, entity, Transform::IDENTITY);
    }
}
