use std::collections::HashMap;

use bytes::Buf;
use glam::{Mat4, Quat, Vec3};

use crate::bsk::BoneType::{PrimBone, PrimDummy};
use crate::buf_ext::BufExt;

#[derive(Debug, Clone)]
pub struct JMXVBSK {
    pub int0: u32,
    pub int1: u32,
    pub bones: Vec<SkeletonBone>,
}

#[derive(Debug, Clone)]
pub struct SkeletonBone {
    pub bone_type: BoneType,
    pub name: String,
    pub parent_bone_name: String,

    pub local_rotation: Quat,
    pub local_translation: Vec3,

    pub origin_rotation: Quat,
    pub origin_translation: Vec3,

    pub parent_rotation: Quat,
    pub parent_translation: Vec3,

    pub child_bones: Vec<String>,
}

#[derive(Debug, PartialEq, Copy, Clone)]
pub enum BoneType {
    PrimBone,
    PrimDummy,
}

impl<T: Buf> From<&mut T> for JMXVBSK {
    fn from(buf: &mut T) -> Self {
        let count = buf.get_u32_le();
        let bones: Vec<SkeletonBone> = (0..count)
            .map(|_| {
                let bone_type = match buf.get_u8() {
                    1 => PrimDummy,
                    0 | _ => PrimBone,
                };

                let name = buf.get_double_len_string();
                let parent_bone_name = buf.get_double_len_string();

                let parent_rotation = Quat::from_vec4(buf.get_vec4());
                let parent_translation = buf.get_vec3();

                let origin_rotation = Quat::from_vec4(buf.get_vec4());
                let origin_translation = buf.get_vec3();

                let local_rotation = Quat::from_vec4(buf.get_vec4());
                let local_translation = buf.get_vec3();

                let child_count = buf.get_u32_le();
                let child_bones: Vec<String> = (0..child_count)
                    .map(|_| buf.get_double_len_string())
                    .collect();
                SkeletonBone {
                    bone_type,
                    name,
                    parent_bone_name,
                    local_rotation,
                    local_translation,
                    origin_rotation,
                    origin_translation,
                    parent_rotation,
                    parent_translation,
                    child_bones,
                }
            })
            .collect();

        // The trailing pair is 0/0 on every corpus file, but a malformed one
        // must not abort the process - the values are kept for inspection.
        let int0 = if buf.remaining() >= 4 {
            buf.get_u32_le()
        } else {
            0
        };
        let int1 = if buf.remaining() >= 4 {
            buf.get_u32_le()
        } else {
            0
        };
        debug_assert_eq!(int0, 0);
        debug_assert_eq!(int1, 0);
        Self { bones, int0, int1 }
    }
}

impl SkeletonBone {
    pub fn get_parent_matrix(&self) -> Mat4 {
        Mat4::from_rotation_translation(self.parent_rotation, self.parent_translation)
    }
    pub fn get_origin_matrix(&self) -> Mat4 {
        Mat4::from_rotation_translation(self.origin_rotation, self.origin_translation)
    }
}

impl JMXVBSK {
    /// The parent of every bone that names one.
    ///
    /// The `[root]` of 84 skeletons lists bones as its children that name no parent. They stand
    /// on their own, as in vanilla [F OpenVSRO, e404152d5: `CPrimBranch::LinkHierarchy`]. What
    /// `[root]` has for a transform is what lay in memory, up to 8e31 or NaN, and the
    /// `origin` of its children is free of it in all 84.
    pub fn parent_map(&self) -> HashMap<&str, &str> {
        let bones = self.bones.iter();
        let bones = bones.filter(|bone| !bone.parent_bone_name.is_empty());
        let parents = bones.map(|bone| (bone.name.as_str(), bone.parent_bone_name.as_str()));
        parents.collect()
    }

    /// The bone that all others hang on, which a skeleton with a `[root]` does not have.
    pub fn root_bone(&self) -> Option<&SkeletonBone> {
        let bones = self.bones.iter();
        let mut roots = bones.filter(|bone| bone.parent_bone_name.is_empty());
        let root = roots.next()?;
        roots.next().is_none().then_some(root)
    }

    pub fn calculate_bind_pose_for_bone(&self, bone: &SkeletonBone) -> Mat4 {
        let map = self
            .bones
            .iter()
            .map(|b| (b.name.as_str(), b))
            .collect::<HashMap<_, _>>();
        let parents = self.parent_map();

        let mut b = bone;
        let mut matrices = vec![b.get_parent_matrix()];
        // Bounded by the bone count: a corrupt file can name a cycle, which
        // used to be an infinite loop (and `.unwrap()` on a missing parent).
        for _ in 0..self.bones.len() {
            let Some(parent_name) = parents.get(b.name.as_str()) else {
                break;
            };
            let Some(parent) = map.get(parent_name) else {
                break;
            };
            matrices.push(parent.get_parent_matrix());
            b = parent;
        }

        matrices
            .iter()
            .rev()
            .fold(Mat4::IDENTITY, |acc, m| acc * *m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bone(name: &str, parent: &str, children: &[&str], ty: f32) -> SkeletonBone {
        SkeletonBone {
            bone_type: PrimBone,
            name: name.to_string(),
            parent_bone_name: parent.to_string(),
            local_rotation: Quat::IDENTITY,
            local_translation: Vec3::ZERO,
            origin_rotation: Quat::IDENTITY,
            origin_translation: Vec3::ZERO,
            parent_rotation: Quat::IDENTITY,
            parent_translation: Vec3::new(0.0, ty, 0.0),
            child_bones: children.iter().map(|c| c.to_string()).collect(),
        }
    }

    fn with_a_super_root() -> JMXVBSK {
        JMXVBSK {
            int0: 0,
            int1: 0,
            bones: vec![
                bone("[root]", "", &["subA", "subB"], f32::NAN),
                bone("subA", "", &["leafA"], 1.0),
                bone("leafA", "subA", &[], 0.5),
                bone("subB", "", &[], 2.0),
            ],
        }
    }

    #[test]
    fn a_bone_hangs_on_the_parent_that_it_names() {
        let skeleton = with_a_super_root();
        let parents = skeleton.parent_map();
        assert_eq!(parents, HashMap::from([("leafA", "subA")]));
    }

    #[test]
    fn only_a_bone_that_all_others_hang_on_is_the_root() {
        assert!(with_a_super_root().root_bone().is_none());
        let single = JMXVBSK {
            int0: 0,
            int1: 0,
            bones: vec![bone("a", "", &["b"], 1.0), bone("b", "a", &[], 1.0)],
        };
        assert_eq!(single.root_bone().map(|b| b.name.as_str()), Some("a"));
    }

    /// The field of reeds `w_cd_reeds_l.bsk` has 3.7e24 there. It threw the tips of the reeds
    /// so far that they stood across the whole view as a wall.
    #[test]
    fn the_transform_of_a_super_root_moves_no_bone() {
        let skeleton = with_a_super_root();
        let bind = skeleton.calculate_bind_pose_for_bone(&skeleton.bones[2]);
        assert_eq!(bind.w_axis.y, 1.5);
    }

    /// A cycle in a corrupt file must terminate, not spin forever.
    #[test]
    fn a_parent_cycle_terminates() {
        let skeleton = JMXVBSK {
            int0: 0,
            int1: 0,
            bones: vec![bone("a", "b", &[], 1.0), bone("b", "a", &[], 1.0)],
        };
        let a = &skeleton.bones[0];
        let _ = skeleton.calculate_bind_pose_for_bone(a);
    }
}
