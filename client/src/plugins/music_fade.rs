//! A music track that is replaced fades out first, then stops.
//!
//! Idea: the original never cuts one track into the next. A track asked for
//! while another plays sends the old one down in ten steps of a tenth, one per
//! quarter of its one-second stream buffer, each step linear in millibels from
//! the music volume to -30 dB, the bottom of its volume range. Then the old
//! track stops and the new one starts at full level, so two tracks never
//! overlap [F OpenVSRO, e404152d5: CStreamingMusicPlayer FadeVolumeStep,
//! PlayStreamingMusic].
//!
//! [`MusicFadeOut`] is that curve on a Bevy sink. The owner of a track takes its
//! own marker off and inserts the component; whoever starts the next track
//! waits while a fade runs (`zone_bgm`). The level is read from the sound pane
//! on every frame, as the original reads its volume on every step: a slider
//! moved during the fade is followed, and `audio_events`' `follow_sound_pane`,
//! which still sees the track's loop, is overruled in the same frame.
//!
//! Deliberate deviation: the ramp is smooth instead of ten steps; at full
//! volume one step is 30 dB / 10 = 3 dB, which is heard as a stair.

use bevy::audio::{GlobalVolume, Volume};
use bevy::prelude::*;

use crate::plugins::audio_events::{playback, Channel};
use crate::plugins::settings::options::GameOptions;

/// Ten steps of a quarter second.
pub const FADE_SECS: f32 = 2.5;
/// Where the fade ends and the track stops.
const FLOOR_DB: f32 = -30.0;

/// A music track on its way out; despawned when its fade is over.
#[derive(Component, Default)]
pub struct MusicFadeOut {
    elapsed: f32,
}

/// The level `elapsed` seconds into a fade from the music level `from`, or
/// `None` once the fade is over. A level at or below the floor has nothing
/// left to fade.
fn faded(from: Volume, elapsed: f32) -> Option<Volume> {
    let from = from.to_decibels();
    let left = 1.0 - elapsed / FADE_SECS;
    (left > 0.0 && from > FLOOR_DB).then(|| Volume::Decibels(FLOOR_DB + left * (from - FLOOR_DB)))
}

fn fade_out_music(
    time: Res<Time>,
    options: Res<GameOptions>,
    volume: Res<GlobalVolume>,
    mut fading: Query<(Entity, &mut MusicFadeOut, Option<&mut AudioSink>)>,
    mut commands: Commands,
) {
    let Some(music) = playback(&options.audio, Channel::Music, 1.0) else {
        return;
    };
    for (entity, mut fade, sink) in &mut fading {
        fade.elapsed += time.delta_secs();
        // muted, or not loaded yet: nothing is heard, so it simply stops
        let heard = sink.filter(|_| !music.paused);
        match heard.zip(faded(music.volume, fade.elapsed)) {
            Some((mut sink, level)) => sink.set_volume(level * volume.volume),
            None => commands.entity(entity).despawn(),
        }
    }
}

/// The fades run in every scene: a track may be replaced or left in any.
pub struct MusicFadePlugin;

impl Plugin for MusicFadePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, fade_out_music);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The original's curve: halfway through, the level is halfway between the
    /// music level and -30 dB in decibels, and after 2.5 s the track stops.
    #[test]
    fn a_fade_is_linear_in_decibels_down_to_minus_30_and_ends_after_two_and_a_half_seconds() {
        let decibels = |from: f32, elapsed: f32| {
            faded(Volume::Decibels(from), elapsed).map(|level| level.to_decibels())
        };
        assert_eq!(decibels(0.0, 0.0), Some(0.0));
        assert_eq!(decibels(0.0, 1.25), Some(-15.0));
        assert_eq!(decibels(-10.0, 1.25), Some(-20.0));
        assert_eq!(decibels(0.0, FADE_SECS), None);
        // a level already at the floor has nothing left to fade
        assert_eq!(decibels(-40.0, 0.0), None);
    }
}
