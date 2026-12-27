//! The intro cutscene as a Bevy asset. The camera path, its reader and the
//! cutscene choice live in `sro_formats::intro_scene`; this module adds the
//! `.intro` loader and the camera tween.

use std::time::Duration;

use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, LoadContext};
use bevy::prelude::{Asset, TypePath, Vec3};
use bevy_tweening::Sequence;
use thiserror::Error;

use crate::util::tweening_ext::keyframe_tween;

pub use sro_formats::intro_scene::*;

/// An [`IntroScene`] as an asset: read from an `.intro` file, or converted
/// from the player's own camera script and added by the intro scene.
#[derive(TypePath, Asset, Debug, Clone)]
pub struct IntroSceneAsset(pub IntroScene);

#[derive(Error, Debug)]
pub enum IntroSceneLoaderError {
    #[error("failed to parse yaml: {0}")]
    YAML(serde_yaml::Error),
    #[error("IO Error: {0}")]
    IO(std::io::Error),
}

#[derive(TypePath, Default)]
pub struct IntroSceneLoader;

impl AssetLoader for IntroSceneLoader {
    type Asset = IntroSceneAsset;
    type Settings = ();
    type Error = IntroSceneLoaderError;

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
            .map_err(|e| IntroSceneLoaderError::IO(e));
        let scene = serde_yaml::from_slice(&buf).map_err(|e| IntroSceneLoaderError::YAML(e))?;
        Ok(IntroSceneAsset(scene))
    }

    fn extensions(&self) -> &[&str] {
        &["intro"]
    }
}

/// The cinematic camera's tween along the scene's keys, in render space
/// around `origin`.
pub fn camera_anim(scene: &IntroScene, origin: Vec3) -> Sequence {
    let keys = scene.keyframes();
    let mut tweens = Vec::with_capacity(keys.len() - 1);

    for i in 0..keys.len() - 1 {
        let start = keys[i];
        let end = keys[i + 1];

        let duration = Duration::from_secs_f32(end.frame - start.frame);

        tweens.push(keyframe_tween(
            start.translation(origin),
            end.translation(origin),
            start.rotation(),
            end.rotation(),
            duration,
        ));
    }

    Sequence::new(tweens)
}
