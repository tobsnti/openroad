//! The height and the volume of a character's body, which its player chooses and
//! every client shows. [`BodyShape`] is on the entity under which the model loads.
//! What the byte says is in [`figure`].

mod figure;

use bevy::ecs::entity::EntityHashSet;
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::prelude::*;
use bevy::transform::TransformSystems;

use crate::assets::bsr::resource::SroResource;
use crate::commands::{SkeletonBinding, SpawnedFromResource};

/// The byte for the body of a character: its height in the low half and its volume
/// in the high one.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[require(Grown)]
pub struct BodyShape(pub u8);

impl BodyShape {
    /// How tall the body is, as a share of the model's height.
    pub fn height(self) -> f32 {
        figure::height(self.0)
    }
}

/// How many times its own height a character has grown to by a skill.
#[derive(Component)]
pub struct Grown {
    pub times: f32,
    /// How much of its height it gains or loses in a second.
    pub speed: f32,
}

impl Default for Grown {
    fn default() -> Self {
        Self {
            times: 1.0,
            speed: 0.0,
        }
    }
}

/// The middle of both, where the sliders of the create window start.
impl Default for BodyShape {
    fn default() -> Self {
        Self(0x22)
    }
}

/// The bind poses that a mesh had before a volume was in them.
#[derive(Component)]
struct ModelPoses(Handle<SkinnedMeshInverseBindposes>);

pub(super) fn plugin(app: &mut App) {
    let systems = (scale_body, scale_skin).before(TransformSystems::Propagate);
    app.add_systems(PostUpdate, systems);
}

/// The height scales all that hangs on the character. Its transform keeps the
/// mirror of `util::mesh`, which is the sign of its scale.
fn scale_body(
    mut bodies: Query<
        (&BodyShape, &Grown, &mut Transform),
        Or<(Changed<BodyShape>, Changed<Grown>)>,
    >,
) {
    for (shape, grown, mut transform) in &mut bodies {
        transform.scale = transform.scale.signum() * shape.height() * grown.times;
    }
}

/// The volume scales the skin of the body and of the clothes at some of its bones,
/// which is a matter of their bind poses. A weapon hangs on a bone with a skeleton
/// of its own, and keeps its size.
#[allow(clippy::too_many_arguments)]
fn scale_skin(
    mut commands: Commands,
    changed: Query<Entity, Changed<BodyShape>>,
    children: Query<&Children>,
    parents: Query<&ChildOf>,
    models: Query<(&SpawnedFromResource, &ChildOf), With<SkeletonBinding>>,
    bodies: Query<&BodyShape>,
    bones: Query<&Name>,
    mut skins: Query<(Entity, &mut SkinnedMesh, Option<&ModelPoses>)>,
    resources: Res<Assets<SroResource>>,
    mut poses: ResMut<Assets<SkinnedMeshInverseBindposes>>,
) {
    let of_changed = changed
        .iter()
        .flat_map(|body| children.iter_descendants(body));
    let new = skins.iter_mut().filter(|(_, skin, _)| skin.is_added());
    let new = new.map(|(mesh, ..)| mesh);
    // Once each, as the first pass changes what the second would start from.
    let meshes: EntityHashSet = of_changed.chain(new).collect();
    for entity in meshes {
        let Ok((_, mut skin, before)) = skins.get_mut(entity) else {
            continue;
        };
        let mut above = parents.iter_ancestors(entity);
        let Some((resource, body)) = above.find_map(|above| models.get(above).ok()) else {
            continue;
        };
        let Ok(shape) = bodies.get(body.parent()) else {
            continue;
        };
        let before = before
            .map_or(&skin.inverse_bindposes, |before| &before.0)
            .clone();
        let (Some(resource), Some(model)) = (resources.get(&resource.0), poses.get(&before)) else {
            continue;
        };
        let woman = resource.object_info.gender == 1;
        let scale = |bone: &Entity| {
            let name = bones.get(*bone).map_or("", Name::as_str);
            Mat4::from_scale(Vec3::splat(figure::skin(shape.0, woman, name)))
        };
        let scaled = skin.joints.iter().zip(model.iter());
        let scaled: Vec<Mat4> = scaled.map(|(bone, pose)| scale(bone) * *pose).collect();
        skin.inverse_bindposes = poses.add(SkinnedMeshInverseBindposes::from(scaled));
        commands.entity(entity).insert(ModelPoses(before));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::mesh::mirrored;

    /// Where every bone is.
    fn pose() -> Mat4 {
        Mat4::from_translation(Vec3::Y)
    }

    /// A woman of the shape `shape`, with skin at the chest and at a hand, and in
    /// that a weapon with a bone that is called like the one of the chest.
    fn woman(world: &mut World, shape: u8) -> (Entity, [Entity; 2]) {
        let mut resource = SroResource::default();
        resource.object_info.gender = 1;
        let resource = world.resource_mut::<Assets<SroResource>>().add(resource);
        let mut poses = world.resource_mut::<Assets<SkinnedMeshInverseBindposes>>();
        let poses = poses.add(SkinnedMeshInverseBindposes::from(vec![pose(); 2]));
        let body = (BodyShape(shape), mirrored(Transform::default()));
        let body = world.spawn(body).id();
        let mut model = |on: Entity| {
            let binding = SkeletonBinding {
                bones: default(),
                bind_poses: default(),
            };
            let model = (SpawnedFromResource(resource.clone()), binding, ChildOf(on));
            let model = world.spawn(model).id();
            let joints = ["Bone01", "Bip01 R HandMid"]
                .map(|bone| world.spawn((Name::from(bone), ChildOf(model))).id());
            let skin = SkinnedMesh {
                inverse_bindposes: poses.clone(),
                joints: joints.to_vec(),
            };
            (joints[1], world.spawn((skin, ChildOf(model))).id())
        };
        let (hand, skin) = model(body);
        let (_, weapon) = model(hand);
        (body, [skin, weapon])
    }

    fn poses(world: &World, mesh: Entity) -> Vec<Mat4> {
        let skin = world.get::<SkinnedMesh>(mesh).unwrap();
        let poses = world.resource::<Assets<SkinnedMeshInverseBindposes>>();
        poses.get(&skin.inverse_bindposes).unwrap().to_vec()
    }

    #[test]
    fn a_body_takes_its_shape_and_can_change_it() {
        let mut app = App::new();
        app.init_resource::<Assets<SroResource>>()
            .init_resource::<Assets<SkinnedMeshInverseBindposes>>()
            .add_plugins(plugin);
        let (body, [skin, weapon]) = woman(app.world_mut(), 0x03);
        for (shape, chest, height) in [(0x03, 0.8, 1.03), (0x40, 1.18, 0.94), (0x22, 1.0, 1.0)] {
            *app.world_mut().get_mut::<BodyShape>(body).unwrap() = BodyShape(shape);
            app.update();
            let world = app.world();
            let scaled = Mat4::from_scale(Vec3::splat(chest)) * pose();
            assert_eq!(poses(world, skin), [scaled, pose()]);
            assert_eq!(poses(world, weapon), [pose(); 2]);
            let transform = world.get::<Transform>(body).unwrap();
            assert_eq!(transform.scale, Vec3::new(-height, height, height));
        }
    }
}
