use std::time::Duration;

use bevy::math::{Quat, Vec3};
use bytes::Buf;

use crate::util::buf_ext::BufExt;

mod loader;
pub use loader::{bone_target_id, BanAsset, BanLoader};

#[derive(Debug)]
pub struct JMXVBAN {
    pub int0: i32,
    pub int1: i32,
    pub name: String,
    pub duration: Duration,
    pub frames_per_second: i32,
    pub animation_type: AnimationType,
    pub key_frame_times: Vec<u32>,
    pub animated_bones: Vec<AnimatedBone>,
}

#[derive(Debug)]
pub struct AnimatedBone {
    pub name: String,
    pub keyframes: Vec<(Vec3, Quat)>,
}

#[derive(Debug)]
pub enum AnimationType {
    OneShot,
    Cyclic,
}

impl<T: Buf> From<&mut T> for JMXVBAN {
    fn from(buf: &mut T) -> Self {
        let int0 = buf.get_i32_le();
        let int1 = buf.get_i32_le();
        let name = buf.get_double_len_string();
        let duration = Duration::from_millis(buf.get_i32_le() as u64);
        let frames_per_second = buf.get_i32_le();
        let animation_type = match buf.get_i32_le() {
            1 => AnimationType::Cyclic,
            0 | _ => AnimationType::OneShot,
        };

        let num_keyframe_times = buf.get_u32_le();
        let key_frame_times: Vec<u32> = (0..num_keyframe_times).map(|_| buf.get_u32_le()).collect();

        let num_animated_bones = buf.get_u32_le();
        let animated_bones: Vec<AnimatedBone> = (0..num_animated_bones)
            .map(|_| {
                let name = buf.get_double_len_string();
                let count = buf.get_u32_le();
                let keyframes: Vec<(Vec3, Quat)> = (0..count)
                    .map(|_| {
                        let quat = buf.get_vec4();
                        let quat = Quat::from_vec4(quat);
                        let trans = buf.get_vec3();
                        (trans, quat)
                    })
                    .collect();
                AnimatedBone { name, keyframes }
            })
            .collect();

        Self {
            int0,
            int1,
            name,
            duration,
            frames_per_second,
            animation_type,
            key_frame_times,
            animated_bones,
        }
    }
}
