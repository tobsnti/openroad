use std::f32::consts::PI;

use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, LoadContext};
use bevy::math::{EulerRot, Quat};
use bevy::prelude::{Asset, Component, FloatExt, Transform, TypePath, Vec3};
use serde_derive::{Deserialize, Serialize};
use thiserror::Error;

use crate::util::mesh::mirrored;
use crate::util::region::{region_id, REGION_SIZE};

#[derive(TypePath, Asset, Serialize, Deserialize, Default, Debug, Clone)]
pub struct CharSelectScene {
    name: String,
    cam_base: Vec3,
    char_start_offset: Vec3,
    char_end_offset: Vec3,
    char_start_turn: f32,
    char_end_turn: f32,
    row_camera: Vec<FlightKey>,
    region_camera: Vec<FlightKey>,
    /// The table with its map, and what only lies on it.
    pub region_props: Vec<StageModel>,
    pub region_lizard: StageModel,
    pub region_china: StageIdol,
    pub region_europe: StageIdol,
    pub creation_china: CreationPlace,
    pub creation_europe: CreationPlace,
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
    look_at: Vec3,
}

/// Where the world is seen from while a character is made.
#[derive(Serialize, Deserialize, Default, Debug, Clone)]
pub struct CreationPlace {
    region: (u8, u8),
    point: Vec3,
}

impl CreationPlace {
    pub fn region(&self) -> u16 {
        region_id(self.region.0, self.region.1)
    }

    /// The place in SRO space, which mirrors X.
    pub fn sro(&self) -> Vec3 {
        let corner = Vec3::new(self.region.0.into(), 0.0, self.region.1.into()) * REGION_SIZE;
        (corner + self.point) * Vec3::new(-1.0, 1.0, 1.0)
    }
}

/// Where the camera looks, from what side, and how far it stands off. The angles
/// are those of the original: `pitch` is positive looking down from above, and
/// `yaw` turns the other way round than ours.
#[derive(Component, Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct CameraShot {
    pub point: Vec3,
    pub pitch: f32,
    pub yaw: f32,
    pub distance: f32,
}

impl CameraShot {
    /// The yaw turns before the pitch, or the horizon would tilt.
    pub fn pose(&self) -> Transform {
        let rotation = Quat::from_euler(EulerRot::YXZ, PI - self.yaw, -self.pitch, 0.0);
        let place = self.point + rotation * Vec3::Z * self.distance;
        Transform::from_translation(place).with_rotation(rotation)
    }
}

/// Where the camera is `secs` into a flight.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct FlightKey {
    pub secs: f32,
    pub shot: CameraShot,
}

/// The same flight from its end to its start.
pub fn backwards(keys: &[FlightKey]) -> Vec<FlightKey> {
    let end = keys.last().map_or(0.0, |key| key.secs);
    (keys.iter().rev())
        .map(|key| FlightKey {
            secs: end - key.secs,
            shot: key.shot,
        })
        .collect()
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
    /// The region the lineup stands in.
    pub fn stage_region(&self) -> u16 {
        region_id(self.cam_base.x as u8, self.cam_base.z as u8)
    }

    pub fn char_start_offset(&self) -> Vec3 {
        self.char_start_offset
    }
    pub fn char_end_offset(&self) -> Vec3 {
        self.char_end_offset
    }

    /// How far a character is turned that stands at `share` of the way along the
    /// lineup.
    pub fn char_turn(&self, share: f32) -> f32 {
        self.char_start_turn.lerp(self.char_end_turn, share)
    }

    /// A place in the region of the stage, in render space.
    fn place(&self, offset: Vec3, origin: Vec3) -> Vec3 {
        (self.cam_base() + offset) * Vec3::new(-1.0, 1.0, 1.0) - origin
    }

    pub fn stage_transform(&self, model: &StageModel, origin: Vec3) -> Transform {
        let place = Transform::from_translation(self.place(model.offset, origin));
        mirrored(place.with_rotation(Quat::from_rotation_y(model.turn)))
    }

    /// The shot of the table, but of `idol`: there the camera goes when it is
    /// chosen.
    pub fn idol_shot(&self, idol: &StageIdol, table: CameraShot, origin: Vec3) -> CameraShot {
        CameraShot {
            point: self.place(idol.look_at, origin),
            ..table
        }
    }

    /// `keys` of the scene file in render space.
    fn flight(&self, keys: &[FlightKey], origin: Vec3) -> Vec<FlightKey> {
        let mut keys = keys.to_vec();
        for key in &mut keys {
            key.shot.point = self.place(key.shot.point, origin);
        }
        keys
    }

    /// The way in to the lineup.
    pub fn row_flight(&self, origin: Vec3) -> Vec<FlightKey> {
        self.flight(&self.row_camera, origin)
    }

    /// Where the camera rests before the lineup.
    pub fn row_shot(&self, origin: Vec3) -> Option<CameraShot> {
        self.row_flight(origin).last().map(|key| key.shot)
    }

    /// The flight from the lineup to the map table.
    pub fn region_flight(&self, origin: Vec3) -> Vec<FlightKey> {
        self.flight(&self.region_camera, origin)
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
        assert_eq!(Some(keys[0].shot), shipped().row_shot(Vec3::ZERO));
        assert_eq!(keys[3].secs, 5.0);
        let end = keys[3].shot.pose();
        assert!(end.right().y.abs() < 1e-5, "level horizon");
        assert!(end.forward().y < -0.5, "looks down");
    }

    /// The way back passes the same poses in turn, in the same time.
    #[test]
    fn the_flight_back_is_the_flight_turned_round() {
        let there = shipped().region_flight(Vec3::ZERO);
        let back = backwards(&there);
        assert_eq!((back[0].secs, back[3].secs), (0.0, 5.0));
        assert_eq!(back[0].shot, there[3].shot);
        assert_eq!(back[3].shot, there[0].shot);
        assert_eq!(back[1].secs, 5.0 - there[2].secs);
    }

    /// The idols' models lie beside their own origin, so a wrong sense of turn
    /// throws them off the table. The middles are those of the models' boxes.
    #[test]
    fn the_idols_stand_before_the_camera_that_goes_to_them() {
        let scene = shipped();
        let table = scene.region_flight(Vec3::ZERO)[3].shot;
        for (idol, middle) in [
            (&scene.region_europe, Vec3::new(1.04, 1.11, -3.38)),
            (&scene.region_china, Vec3::new(4.04, 1.0, -3.16)),
        ] {
            let stands = scene.stage_transform(&idol.idol, Vec3::ZERO) * middle;
            let camera = scene.idol_shot(idol, table, Vec3::ZERO).pose();
            let ahead = stands - camera.translation;
            assert!(ahead.length() < 3.0, "{ahead}");
            assert!(ahead.normalize().dot(*camera.forward()) > 0.8, "{ahead}");
        }
    }

    #[test]
    fn each_people_has_its_own_place_for_the_creation() {
        let scene = shipped();
        assert_eq!(scene.stage_region(), 0x6951);
        assert_eq!(scene.creation_china.region(), 0x62A8);
        assert_eq!(scene.creation_europe.region(), 0x694F);
        let place = scene.creation_europe.sro();
        assert_eq!(place, Vec3::new(-152_015.0, 140.0, 203_060.0));
    }

    #[test]
    fn rejects_empty_scene() {
        let yaml = r#"
        "#;

        let parsed = serde_yaml::from_str::<CharSelectScene>(&yaml);
        assert!(parsed.is_err());
    }
}
