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
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            in_background: InBackground::default(),
            call_sounds: true,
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
