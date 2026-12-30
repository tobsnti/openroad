//! What a skill leaves on the ground: a trap or a healing circle. `skilleffect.txt` names it as
//! the skill's "Skill Object": an effect that plays where the object lies until the server
//! takes the object away, or for the trap of a quest a model that lies there.

use bevy::prelude::*;

use crate::plugins::dynamic_resource_loader::{MirroredResource, UnloadedResource};
use crate::plugins::effects::EffectCommandsExt;
use crate::plugins::nav::NavLocation;
use crate::plugins::textdata::Tables;

/// The object that the skill with this id left on the ground.
#[derive(Component)]
#[require(NavLocation, Visibility)]
pub struct SkillObject(pub u32);

/// Shows each new [`SkillObject`].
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
        if path.ends_with(".bsr") {
            let model = asset_server.load(format!("data://{path}"));
            let model = (UnloadedResource(model), MirroredResource);
            commands.entity(entity).insert(model);
            continue;
        }
        let effect = asset_server.load(format!("particles://{path}"));
        commands.attach_effect(effect, entity, Transform::IDENTITY);
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::TaskPoolPlugin;
    use bevy::asset::AssetPlugin;

    use super::*;
    use crate::assets::bsr::resource::SroResource;
    use crate::assets::efp::JMXVEFF;
    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::assets::textdata::test_row;
    use crate::plugins::effects::components::EffectInstance;
    use crate::plugins::textdata::{ClientSkillData, ClientSkillEffects};

    #[test]
    fn a_circle_is_an_effect_and_the_trap_of_a_quest_a_model() {
        let row = |skill: &str, object: &str| {
            let mut row = [""; 27];
            (row[0], row[2], row[23]) = ("1", skill, object);
            row.join("\t")
        };
        let sheet = [
            "#section\tskillaniset2".to_string(),
            row("CIRCLE", "circle.efp"),
            row("TRAP", "etc\\trap.bsr"),
        ];
        let effects = parse_skilleffect(&sheet.join("\n")).unwrap();
        let skill = |id: i32, name: &str| {
            let mut columns = vec!["0".to_string(); 119];
            (columns[1], columns[5]) = (id.to_string(), name.to_string());
            (id, test_row(columns))
        };
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<JMXVEFF>()
            .init_asset::<SroResource>()
            .insert_resource(Tables {
                skill_data: ClientSkillData::from_rows([skill(1, "CIRCLE"), skill(2, "TRAP")]),
                skill_effects: ClientSkillEffects::from_table(effects),
                ..default()
            })
            .add_systems(Update, show_skill_objects);
        let world = app.world_mut();
        let [circle, trap] = [1, 2].map(|skill| world.spawn(SkillObject(skill)).id());
        app.update();
        let world = app.world_mut();
        let mut effects = world.query_filtered::<&ChildOf, With<EffectInstance>>();
        assert_eq!(effects.single(world).unwrap().parent(), circle);
        assert!(!world.entity(circle).contains::<UnloadedResource>());
        assert!(world.entity(trap).contains::<MirroredResource>());
        let model = world.get::<UnloadedResource>(trap).unwrap().0.path();
        assert_eq!(model.unwrap().to_string(), "data://etc/trap.bsr");
    }
}
