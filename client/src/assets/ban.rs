//! `.ban` animations. The parser lives in `sro_formats::ban`; this module adds
//! the Bevy asset, its loader and the step to Bevy's `AnimationClip`.

mod loader;

pub use loader::{bone_target_id, BanAsset, BanLoader};
pub use sro_formats::ban::*;
