//! Parts of the map that walk off. A goldfish swims 100 around its anchor in a box of 4, and the
//! picture drops a part by its box, so it vanished in plain view. Bevy can follow the bones with
//! the box, in every frame; here the clips tell which few parts need that.

use std::collections::HashMap;

use bevy::mesh::skinning::SkinnedMeshBounds;
use bevy::prelude::*;
use bevy::shape::{Aabb3d, BoundingVolume};

use crate::assets::ban::JMXVBAN;

/// The share of its own size that a part may leave its box by. Reeds in the wind stay below it;
/// around Jangan 24 of 1,129 parts with bones are above, fish, chickens and lanterns.
const LEEWAY: f32 = 0.25;

/// The bones of a model as they are spawned, parents first: where each rests, its name, its parent.
pub(super) type Bones = [(Transform, String, String)];

/// Whether the box of a part with this `mesh` has to follow its bones, because one of the `clips`
/// takes it out of its box. Then the mesh gets what Bevy needs for that. `joints` are the bones
/// its vertices count by.
pub(super) fn has_to_follow<'a>(
    mesh: &Handle<Mesh>,
    meshes: &mut Assets<Mesh>,
    joints: &[String],
    bones: &Bones,
    bind_poses: &HashMap<String, Mat4>,
    clips: impl Iterator<Item = &'a JMXVBAN>,
) -> bool {
    let Some(data) = meshes.get(mesh) else {
        return false;
    };
    // The first part with this mesh decides for all: later its vertices are gone to the GPU.
    if data.skinned_mesh_bounds().is_some() {
        return true;
    }
    if data.try_attribute(Mesh::ATTRIBUTE_POSITION).is_err() {
        return false;
    }
    let Ok(bounds) = SkinnedMeshBounds::from_mesh(data) else {
        return false;
    };
    let follows = walks_off(&bounds, joints, bones, bind_poses, clips);
    if let Some(mut data) = meshes.get_mut(mesh).filter(|_| follows) {
        data.set_skinned_mesh_bounds(Some(bounds));
    }
    follows
}

fn walks_off<'a>(
    bounds: &SkinnedMeshBounds,
    joints: &[String],
    bones: &Bones,
    bind_poses: &HashMap<String, Mat4>,
    mut clips: impl Iterator<Item = &'a JMXVBAN>,
) -> bool {
    let boxes = || bounds.iter().map(|(_, &aabb)| Aabb3d::from(aabb));
    let Some(rest) = boxes().reduce(|all, aabb| all.merge(&aabb)) else {
        return false;
    };
    let rest = rest.grow(2.0 * LEEWAY * rest.half_size().max_element() * Vec3::ONE);
    clips.any(|clip| {
        let keys = clip.animated_bones.iter().map(|bone| bone.keyframes.len());
        (0..keys.max().unwrap_or(0)).any(|key| {
            let mut posed: HashMap<&str, Mat4> = HashMap::new();
            for (rest, name, parent) in bones {
                let track = clip.animated_bones.iter().find(|bone| bone.name == *name);
                let pose = track.and_then(|bone| bone.keyframes.get(key).or(bone.keyframes.last()));
                let local = pose.map_or(rest.to_matrix(), |&(translation, rotation)| {
                    Mat4::from_rotation_translation(rotation, translation)
                });
                let parent = posed.get(parent.as_str()).copied().unwrap_or_default();
                posed.insert(name, parent * local);
            }
            bounds.iter().zip(boxes()).any(|((joint, _), aabb)| {
                let name = joints.get(joint.0 as usize).map_or("", String::as_str);
                let (Some(pose), Some(bind)) = (posed.get(name), bind_poses.get(name)) else {
                    return false;
                };
                let moved = *pose * *bind;
                let center = moved.transform_point3a(aabb.center());
                let half = Mat3::from_mat4(moved).abs() * Vec3::from(aabb.half_size());
                !rest.contains(&Aabb3d::new(center, half))
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::ban::{AnimatedBone, AnimationType};
    use bevy::mesh::{PrimitiveTopology, VertexAttributeValues};

    /// One bone at (10, 0, 0) carries a part of the size 2; the clip takes the bone elsewhere.
    fn walks(to: Vec3) -> bool {
        let at = Transform::from_xyz(10.0, 0.0, 0.0);
        let corners = vec![[9.0, -1.0, -1.0], [11.0, 1.0, 1.0]];
        let mesh = Mesh::new(PrimitiveTopology::TriangleList, default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, corners)
            .with_inserted_attribute(
                Mesh::ATTRIBUTE_JOINT_INDEX,
                VertexAttributeValues::Uint16x4(vec![[0; 4]; 2]),
            )
            .with_inserted_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, vec![[1.0, 0.0, 0.0, 0.0]; 2]);
        let clip = JMXVBAN {
            int0: 0,
            int1: 0,
            name: String::new(),
            duration: default(),
            frames_per_second: 30,
            animation_type: AnimationType::Cyclic,
            key_frame_times: vec![0, 1],
            animated_bones: vec![AnimatedBone {
                name: "fish".into(),
                keyframes: vec![(at.translation, Quat::IDENTITY), (to, Quat::IDENTITY)],
            }],
        };
        walks_off(
            &SkinnedMeshBounds::from_mesh(&mesh).unwrap(),
            &["fish".into()],
            &[(at, "fish".into(), String::new())],
            &HashMap::from([("fish".into(), at.to_matrix().inverse())]),
            [&clip].into_iter(),
        )
    }

    #[test]
    fn a_fish_walks_off_and_a_reed_does_not() {
        assert!(walks(Vec3::new(100.0, 0.0, 0.0)));
        assert!(!walks(Vec3::new(10.4, 0.0, 0.0)));
    }
}
