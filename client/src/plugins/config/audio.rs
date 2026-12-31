//! How the client sounds, beside the levels of the options window
//! (`settings::options::AudioOptions`).

use serde::Deserialize;

#[derive(Deserialize, Debug, Clone)]
#[serde(default)]
pub struct AudioSettings {
    /// What is heard while the window does not have the focus.
    pub in_background: InBackground,
    /// A whisper has a sound, and that sound and the one of a question from
    /// another player (a party, a guild, a trade, a friend) are heard at full
    /// level in the background too. In the original a whisper is silent, the
    /// question's box sounds as every box does [F OpenVSRO, e404152d5], and
    /// neither is heard without the focus. Who looks elsewhere misses both.
    pub call_sounds: bool,
    /// How far the pitch of a step or a hit strays from its file's, as a share:
    /// 0.04 is up to 4% up or down, 0.0 always the file's. The original strays
    /// with none: it sets only level and pan of a buffer [F OpenVSRO,
    /// e404152d5]. 4% is our choice, under a semitone (6%): the same file many
    /// times in a row no longer sounds like a machine, and still like itself.
    pub pitch_spread: f32,
    /// The ambience of one zone, or of day and night, goes over into the next.
    /// The original stops the one and starts the other [F OpenVSRO, e404152d5].
    pub ambience_fades: bool,
    /// Our own short sounds where the original is silent [F OpenVSRO,
    /// e404152d5]: a click on ground nobody can stand on, a picture taken, and
    /// a whisper, which without them has a sound of the original's
    /// (`plugins::cues`).
    pub own_cues: bool,
}

impl AudioSettings {
    /// The speed of a step or a hit for a `draw` in 0..1. Speed is pitch here.
    /// At most half off, so that no value in the file stops a sound.
    pub fn stray_speed(&self, draw: f32) -> f32 {
        1.0 + self.pitch_spread.clamp(0.0, 0.5) * (2.0 * draw - 1.0)
    }
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            in_background: InBackground::default(),
            call_sounds: true,
            pitch_spread: 0.04,
            ambience_fades: true,
            own_cues: true,
        }
    }
}

/// The original is silent then: it asks DirectSound for none of its buffers to
/// play on without the focus [F OpenVSRO, e404152d5]. Ours plays on, which is
/// what it has always done; with two clients open, the other two steps keep
/// them apart.
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum InBackground {
    #[default]
    Full,
    Quiet,
    Mute,
}

impl InBackground {
    /// The share of every level that is left. A quarter (-12 dB) is our choice:
    /// clearly behind a client at full level, and still heard alone.
    pub fn share(self) -> f32 {
        match self {
            Self::Full => 1.0,
            Self::Quiet => 0.25,
            Self::Mute => 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_strays_by_the_spread_at_most_and_without_one_not_at_all() {
        let mut audio = AudioSettings::default();
        for (draw, speed) in [(0.0, 0.96), (0.5, 1.0), (1.0, 1.04)] {
            assert!((audio.stray_speed(draw) - speed).abs() < 1e-6, "{draw}");
        }
        audio.pitch_spread = 0.0;
        assert_eq!(audio.stray_speed(0.0), 1.0);
        audio.pitch_spread = 7.0;
        assert_eq!(audio.stray_speed(0.0), 0.5);
    }
}
