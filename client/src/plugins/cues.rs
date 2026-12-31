//! The client's own cues: short sounds for what the original leaves silent, where
//! the eye may be elsewhere (`audio.own_cues`).
//!
//! `scripts/make_cues.py` computes the files, so they are ours and come with the
//! client; they are all of one scale, and soft. There are three on purpose. A
//! cue is worth it where nothing else tells the player: a target has its ring
//! and its window, and a window that snaps is seen to jump.

use bevy::prelude::*;

use crate::plugins::audio_events::{spawn_sound, Channel, Sound};
use crate::plugins::config::ClientConfig;
use crate::plugins::settings::options::GameOptions;

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    /// Played by `audio_events`, which knows who is heard and when.
    Whisper,
    /// A click on ground where nobody can stand.
    NoWay,
    /// Print Screen has the picture.
    Picture,
}

impl Cue {
    /// Inside `assets/`.
    fn path(self) -> &'static str {
        match self {
            Cue::Whisper => "sounds/whisper.wav",
            Cue::NoWay => "sounds/no_way.wav",
            Cue::Picture => "sounds/picture.wav",
        }
    }

    pub fn sound(self, asset_server: &AssetServer) -> Sound {
        Sound::new(asset_server.load(self.path()), Channel::Effect)
    }
}

/// Several of a kind at once are one sound.
pub fn play_cues(
    mut cues: MessageReader<Cue>,
    config: Res<ClientConfig>,
    options: Res<GameOptions>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let mut heard = Vec::new();
    for cue in cues.read() {
        if config.audio.own_cues && !heard.contains(cue) {
            spawn_sound(&mut commands, &options.audio, cue.sound(&asset_server));
            heard.push(*cue);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::plugins::config::tests::example_config;

    #[test]
    fn every_cue_comes_with_the_client() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets");
        for cue in [Cue::Whisper, Cue::NoWay, Cue::Picture] {
            assert!(assets.join(cue.path()).is_file(), "{cue:?}");
        }
    }

    #[test]
    fn cues_at_once_are_one_sound_and_the_key_silences_them() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<AudioSource>()
            .init_resource::<GameOptions>()
            .insert_resource(example_config())
            .add_message::<Cue>()
            .add_systems(Update, play_cues);
        let mut started = |cues: &[Cue]| {
            let world = app.world_mut();
            world.write_message_batch(cues.iter().copied());
            app.update();
            let world = app.world_mut();
            world.query::<&AudioPlayer>().iter(world).count()
        };
        assert_eq!(started(&[Cue::NoWay, Cue::NoWay, Cue::Picture]), 2);

        let mut config = app.world_mut().resource_mut::<ClientConfig>();
        config.audio.own_cues = false;
        app.world_mut().write_message(Cue::NoWay);
        app.update();
        let world = app.world_mut();
        assert_eq!(world.query::<&AudioPlayer>().iter(world).count(), 2);
    }
}
