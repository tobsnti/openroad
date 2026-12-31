//! The sound while the window is in the background (`audio.in_background`).
//!
//! Idea: Bevy's [`GlobalVolume`] is a share of the level of every sound that
//! starts, so it holds the share that the focus leaves, and nobody who starts a
//! sound has to know of it. Bevy does not carry it to a sound that already
//! plays; that is done here for the one-shots. Who moves the level of a playing
//! sound himself multiplies with it: the loops
//! (`audio_events::follow_sound_pane`), the sounds of the world
//! (`animation_sounds`), the fade of the music (`music_fade`).

use bevy::audio::{GlobalVolume, Volume};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::plugins::audio_events::{follow_sound_pane, Looping};
use crate::plugins::config::ClientConfig;

pub struct BackgroundSoundPlugin;

impl Plugin for BackgroundSoundPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            (
                follow_focus,
                level_one_shots.run_if(resource_changed::<GlobalVolume>),
            )
                .chain()
                .before(follow_sound_pane),
        );
    }
}

/// Compares first: a change of the volume sets the level of all that plays.
fn follow_focus(
    config: Res<ClientConfig>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut volume: ResMut<GlobalVolume>,
) {
    let focused = window.single().is_ok_and(|window| window.focused);
    let share = Volume::Linear(if focused {
        1.0
    } else {
        config.audio.in_background.share()
    });
    if volume.volume != share {
        volume.volume = share;
    }
}

/// A one-shot keeps the level it started with, which is in its settings.
fn level_one_shots(
    volume: Res<GlobalVolume>,
    mut flat: Query<(&PlaybackSettings, &mut AudioSink), Without<Looping>>,
    mut placed: Query<(&PlaybackSettings, &mut SpatialAudioSink), Without<Looping>>,
) {
    for (settings, mut sink) in &mut flat {
        sink.set_volume(settings.volume * volume.volume);
    }
    for (settings, mut sink) in &mut placed {
        sink.set_volume(settings.volume * volume.volume);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::audio_events::Channel;
    use crate::plugins::config::audio::InBackground;
    use crate::plugins::config::tests::example_config;
    use crate::plugins::settings::options::GameOptions;

    /// A click that is still heard and the music, both already playing: they go
    /// down with the focus, and come back to where they were.
    #[test]
    fn what_plays_follows_the_focus_and_comes_back() {
        let mut config = example_config();
        config.audio.in_background = InBackground::Quiet;
        let mut app = App::new();
        app.insert_resource(config)
            .init_resource::<GlobalVolume>()
            .init_resource::<GameOptions>()
            .add_plugins(BackgroundSoundPlugin)
            .add_systems(PreUpdate, follow_sound_pane);
        let music = app.world().resource::<GameOptions>().audio.bgm_gain();
        let world = app.world_mut();
        let window = world.spawn((Window::default(), PrimaryWindow)).id();
        let sink = || AudioSink::new(rodio::Player::new().0);
        let click = PlaybackSettings::DESPAWN.with_volume(Volume::Linear(0.8));
        let click = world.spawn((click, sink())).id();
        let looping = Looping {
            channel: Channel::Music,
            gain: 1.0,
        };
        let track = world.spawn((PlaybackSettings::LOOP, looping, sink())).id();

        let mut heard = |focused: bool, in_background: InBackground| {
            let world = app.world_mut();
            world.get_mut::<Window>(window).unwrap().focused = focused;
            world.resource_mut::<ClientConfig>().audio.in_background = in_background;
            app.update();
            [click, track].map(|sound| {
                let sink = app.world().get::<AudioSink>(sound).unwrap();
                sink.volume().to_linear()
            })
        };
        let full = [0.8, music.to_linear()];
        assert_eq!(heard(true, InBackground::Mute), full);
        assert_eq!(heard(false, InBackground::Mute), [0.0, 0.0]);
        assert_eq!(
            heard(false, InBackground::Quiet),
            full.map(|level| level * 0.25)
        );
        assert_eq!(heard(false, InBackground::Full), full);
        assert_eq!(heard(true, InBackground::Quiet), full);
    }
}
