//! How high over its feet the labels of a character hang: its name, the numbers of
//! a hit, what it says. A wolf is not as tall as a man, and Kerberos is taller.
//!
//! The height is in the data. Every model has a box around its body as it stands
//! (`collision_mesh.box_0` of the `.bsr`), which knows that a raven flies and that
//! the woman of the storage sits on her chest. The vertices of its meshes do not.

use bevy::ecs::query::QueryData;
use bevy::prelude::*;

use crate::assets::bsr::resource::SroResource;
use crate::commands::{SkeletonBinding, SpawnedFromResource};
use crate::plugins::net::entities::RemoteEntity;
use crate::plugins::player::Player;

/// The height of a man, for a model that has not loaded yet and for a building,
/// whose name stays where one can read it.
pub const MAN: f32 = 18.0;
/// The tallest creature is the Roc, with 116. What is taller is a tower, or the ship
/// of the ferryman with him on it.
const TALLEST: f32 = 120.0;

/// How tall the model of a character is, before the character's own scale.
#[derive(Component)]
pub struct ModelHeight(f32);

/// A character that something hangs over.
#[derive(QueryData)]
pub struct Head {
    pub feet: &'static GlobalTransform,
    height: Option<&'static ModelHeight>,
}

impl HeadItem<'_, '_> {
    /// How far its top is over its feet, before the character's own scale.
    pub fn top(&self) -> f32 {
        self.height.map_or(MAN, |height| height.0)
    }

    /// The point `gap` over the top of the character.
    pub fn over(&self, gap: f32) -> Vec3 {
        self.feet.transform_point(Vec3::Y * self.top()) + Vec3::Y * gap
    }
}

/// The top of the creature in this box, `None` if there is none in it.
fn height((low, high): (Vec3, Vec3)) -> Option<f32> {
    // The tiger woman and Uruchi have the box around the middle of their body.
    let around_middle = -low.y > high.y;
    let top = if around_middle {
        high.y - low.y
    } else {
        high.y
    };
    (1.0 < top && top < TALLEST).then_some(top)
}

/// A character gets its height with its model, and a new one with each change of it.
/// Weapons have a skeleton too, but hang on a bone.
fn measure(
    models: Query<(&SpawnedFromResource, &ChildOf), Added<SkeletonBinding>>,
    characters: Query<(), Or<(With<Player>, With<RemoteEntity>)>>,
    resources: Res<Assets<SroResource>>,
    mut commands: Commands,
) {
    for (model, character) in &models {
        let character = character.parent();
        let Some(model) = resources.get(&model.0) else {
            continue;
        };
        if !characters.contains(character) {
            continue;
        }
        let mut character = commands.entity(character);
        match height(model.collision_mesh.box_0) {
            Some(height) => character.try_insert(ModelHeight(height)),
            None => character.try_remove::<ModelHeight>(),
        };
    }
}

pub struct HeadPlugin;

impl Plugin for HeadPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, measure.run_if(super::hud_scenes));
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;

    /// A wolf, a raven in the air, the tiger woman, the ship of the ferryman and a
    /// bear whose box is flat.
    #[test]
    fn a_creature_reaches_as_high_as_its_box() {
        let top = |low: f32, high: f32| height((Vec3::Y * low, Vec3::Y * high));
        assert_eq!(top(0.0, 5.0), Some(5.0));
        assert_eq!(top(19.0, 21.0), Some(21.0));
        assert_eq!(top(-19.0, 8.0), Some(27.0));
        assert_eq!(top(-19.0, 176.0), None);
        assert_eq!(top(0.0, 1.0), None);
    }

    #[test]
    fn a_label_hangs_over_the_model_and_not_over_its_sword() {
        let mut world = World::new();
        let mut resources = Assets::<SroResource>::default();
        let mut model = |high: f32| {
            let mut bsr = SroResource::default();
            bsr.collision_mesh.box_0.1.y = high;
            let skeleton = SkeletonBinding {
                bones: default(),
                bind_poses: default(),
            };
            (SpawnedFromResource(resources.add(bsr)), skeleton)
        };
        let (wolf, sword) = (model(5.0), model(40.0));
        world.insert_resource(resources);
        let twice = Transform::from_xyz(10.0, 0.0, 0.0).with_scale(Vec3::splat(2.0));
        let monster = (RemoteEntity::Monster, GlobalTransform::from(twice));
        let monster = world.spawn(monster).id();
        let mut heads = world.query::<Head>();

        let label = heads.get(&world, monster).unwrap().over(3.0);
        assert_eq!(label, Vec3::new(10.0, 2.0 * MAN + 3.0, 0.0));

        let body = world.spawn((wolf, ChildOf(monster))).id();
        world.spawn((sword, ChildOf(body)));
        world.run_system_once(measure).unwrap();
        let label = heads.get(&world, monster).unwrap().over(3.0);
        assert_eq!(label, Vec3::new(10.0, 13.0, 0.0));
    }
}
