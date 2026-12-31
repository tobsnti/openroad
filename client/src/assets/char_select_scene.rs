use std::time::Duration;

use crate::assets::intro_scene::CameraKeyframe;
use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, LoadContext};
use bevy::math::{EulerRot, Quat};
use bevy::prelude::{Asset, Transform, TypePath, Vec3};
use bevy_tweening::Sequence;
use serde_derive::{Deserialize, Serialize};
use thiserror::Error;

use crate::util::mesh::mirrored;
use crate::util::tweening_ext::keyframe_tween;

#[derive(TypePath, Asset, Serialize, Deserialize, Default, Debug, Clone)]
pub struct CharSelectScene {
    name: String,
    cam_base: Vec3,
    cam_offset: Vec3,
    char_start_offset: Vec3,
    char_end_offset: Vec3,
    initial_camera_transforms: Vec<CameraKeyframe>,
    select_camera_transforms: Vec<CameraKeyframe>,
    region_camera_transforms: Vec<CameraKeyframe>,
    create_camera_transforms: Vec<CameraKeyframe>,
    /// The table with its map, and what only lies on it.
    pub region_props: Vec<StageModel>,
    pub region_china: StageIdol,
    pub region_europe: StageIdol,
}

/// A model of the stage: its place in the region of `cam_base`, and its turn
/// around the vertical.
#[derive(Serialize, Deserialize, Default, Debug, Clone)]
pub struct StageModel {
    pub model: String,
    offset: Vec3,
    turn: f32,
}

/// The idol that stands for a race, and where the camera goes when it is chosen.
#[derive(Serialize, Deserialize, Default, Debug, Clone)]
pub struct StageIdol {
    pub idol: StageModel,
    camera: Vec3,
}

/// Where the camera is `secs` into a flight, in render space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlightKey {
    pub secs: f32,
    pub translation: Vec3,
    pub rotation: Quat,
}

/// The same flight from its end to its start.
pub fn backwards(keys: &[FlightKey]) -> Vec<FlightKey> {
    let end = keys.last().map_or(0.0, |key| key.secs);
    (keys.iter().rev())
        .map(|key| FlightKey {
            secs: end - key.secs,
            ..*key
        })
        .collect()
}

pub fn flight_anim(keys: &[FlightKey]) -> Sequence {
    Sequence::new(keys.windows(2).map(|pair| {
        let (start, end) = (pair[0], pair[1]);
        keyframe_tween(
            start.translation,
            end.translation,
            start.rotation,
            end.rotation,
            Duration::from_secs_f32(end.secs - start.secs),
        )
    }))
}

#[derive(Error, Debug)]
pub enum CharSelectSceneLoaderError {
    #[error("failed to parse yaml: {0}")]
    YAML(serde_yaml::Error),
    #[error("IO Error: {0}")]
    IO(std::io::Error),
}

impl AssetLoader for CharSelectScene {
    type Asset = CharSelectScene;
    type Settings = ();
    type Error = CharSelectSceneLoaderError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        _load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut buf = Vec::new();
        let _ = reader
            .read_to_end(&mut buf)
            .await
            .map_err(|e| CharSelectSceneLoaderError::IO(e));
        let scene: Self::Asset =
            serde_yaml::from_slice(&buf).map_err(|e| CharSelectSceneLoaderError::YAML(e))?;
        Ok(scene)
    }

    fn extensions(&self) -> &[&str] {
        &["selection"]
    }
}

impl CharSelectScene {
    #[allow(dead_code)]
    pub fn name(&self) -> &String {
        &self.name
    }

    pub fn cam_base(&self) -> Vec3 {
        self.cam_base * Vec3::new(1920.0, 0.0, 1920.0)
    }
    pub fn cam_offset(&self) -> Vec3 {
        self.cam_offset
    }
    pub fn char_start_offset(&self) -> Vec3 {
        self.char_start_offset
    }
    pub fn char_end_offset(&self) -> Vec3 {
        self.char_end_offset
    }

    /// A place in the region of the stage, in render space.
    fn place(&self, offset: Vec3, origin: Vec3) -> Vec3 {
        (self.cam_base() + offset) * Vec3::new(-1.0, 1.0, 1.0) - origin
    }

    pub fn stage_transform(&self, model: &StageModel, origin: Vec3) -> Transform {
        let place = Transform::from_translation(self.place(model.offset, origin));
        mirrored(place.with_rotation(Quat::from_rotation_y(model.turn)))
    }

    /// Where the camera goes from the table when `idol` is chosen; it keeps its
    /// direction.
    pub fn idol_camera(&self, idol: &StageIdol, origin: Vec3) -> Vec3 {
        self.place(idol.camera, origin)
    }

    pub fn get_init_camera_anim(&self, origin: Vec3) -> Sequence {
        let mut tweens = Vec::with_capacity(self.initial_camera_transforms.len() - 1);

        for i in 0..self.initial_camera_transforms.len() - 1 {
            let start = self.initial_camera_transforms[i];
            let end = self.initial_camera_transforms[i + 1];

            let duration = Duration::from_secs_f32(end.frame - start.frame);

            tweens.push(keyframe_tween(
                start.translation(origin),
                end.translation(origin),
                start.rotation_without_y_offset(),
                end.rotation_without_y_offset(),
                duration,
            ));
        }

        Sequence::new(tweens)
    }

    /// Final pose of the initial camera animation: the canonical zoomed-out
    /// view the camera returns to when a selection is cancelled. Using the
    /// last keyframe (instead of the live camera transform) keeps the zoom-out
    /// target deterministic even when a character is clicked mid-animation.
    pub fn init_camera_end_pose(&self, origin: Vec3) -> Option<(Vec3, Quat)> {
        self.initial_camera_transforms
            .last()
            .map(|kf| (kf.translation(origin), kf.rotation_without_y_offset()))
    }

    /// The flight from the lineup's resting pose to the map table. Its keys
    /// look down and sideways at once, so the yaw turns before the pitch, or
    /// the horizon would tilt.
    pub fn region_flight(&self, origin: Vec3) -> Vec<FlightKey> {
        let rest = self.init_camera_end_pose(origin);
        let rest = rest.map(|(translation, rotation)| FlightKey {
            secs: 0.0,
            translation,
            rotation,
        });
        let keys = self.region_camera_transforms.iter().map(|key| FlightKey {
            secs: key.frame,
            translation: key.translation(origin),
            rotation: Quat::from_euler(EulerRot::YXZ, key.rotation.y, key.rotation.x, 0.0),
        });
        rest.into_iter().chain(keys).collect()
    }

    /// Held camera pose of the character-creation stage: the last (typically
    /// only) keyframe of `create_camera_transforms`. A single keyframe cannot
    /// form a tween, so creation sets this pose directly instead of replaying
    /// the char-select fly-in.
    pub fn create_camera_pose(&self, origin: Vec3) -> Option<(Vec3, Quat)> {
        self.create_camera_transforms
            .last()
            .map(|kf| (kf.translation(origin), kf.rotation_without_y_offset()))
    }

    #[allow(dead_code)]
    pub fn get_select_camera_anim(&self, origin: Vec3) -> Sequence {
        let mut tweens = Vec::with_capacity(self.select_camera_transforms.len() - 1);

        for i in 0..self.select_camera_transforms.len() - 1 {
            let start = self.select_camera_transforms[i];
            let end = self.select_camera_transforms[i + 1];

            let duration = Duration::from_secs_f32(end.frame - start.frame);

            tweens.push(keyframe_tween(
                start.translation(origin),
                end.translation(origin),
                start.rotation_without_y_offset(),
                end.rotation_without_y_offset(),
                duration,
            ));
        }

        Sequence::new(tweens)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shipped() -> CharSelectScene {
        let yaml = include_str!("../../../assets/char_selects/constantinople.selection");
        serde_yaml::from_str(yaml).unwrap()
    }

    /// Five seconds from the resting pose to a level look down on the table.
    #[test]
    fn the_flight_leaves_the_lineup_and_ends_over_the_table() {
        let keys = shipped().region_flight(Vec3::ZERO);
        let rest = shipped().init_camera_end_pose(Vec3::ZERO).unwrap();
        assert_eq!((keys[0].translation, keys[0].rotation), rest);
        let end = keys[3];
        assert_eq!(end.secs, 5.0);
        assert!((end.rotation * Vec3::X).y.abs() < 1e-5, "level horizon");
        assert!((end.rotation * Vec3::NEG_Z).y < -0.5, "looks down");
    }

    /// The way back passes the same poses in turn, in the same time.
    #[test]
    fn the_flight_back_is_the_flight_turned_round() {
        let there = shipped().region_flight(Vec3::ZERO);
        let back = backwards(&there);
        assert_eq!((back[0].secs, back[3].secs), (0.0, 5.0));
        assert_eq!(back[0].translation, there[3].translation);
        assert_eq!(back[3].rotation, there[0].rotation);
        assert_eq!(back[1].secs, 5.0 - there[2].secs);
    }

    /// The idols' models lie beside their own origin, so a wrong sense of turn
    /// throws them off the table. The middles are those of the models' boxes.
    #[test]
    fn the_idols_stand_before_the_camera_that_goes_to_them() {
        let scene = shipped();
        let look = scene.region_flight(Vec3::ZERO)[3].rotation * Vec3::NEG_Z;
        for (idol, middle) in [
            (&scene.region_europe, Vec3::new(1.04, 1.11, -3.38)),
            (&scene.region_china, Vec3::new(4.04, 1.0, -3.16)),
        ] {
            let stands = scene.stage_transform(&idol.idol, Vec3::ZERO) * middle;
            let ahead = stands - scene.idol_camera(idol, Vec3::ZERO);
            assert!(ahead.length() < 3.0, "{ahead}");
            assert!(ahead.normalize().dot(look) > 0.8, "{ahead}");
        }
    }

    #[test]
    fn rejects_empty_scene() {
        let yaml = r#"
        "#;

        let parsed = serde_yaml::from_str::<CharSelectScene>(&yaml);
        assert!(parsed.is_err());
    }
}
