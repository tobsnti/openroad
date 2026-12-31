//! How the client sounds, beside the levels of the options window
//! (`settings::options::AudioOptions`).

use serde::Deserialize;

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct AudioSettings {
    /// What is heard while the window does not have the focus.
    pub in_background: InBackground,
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
