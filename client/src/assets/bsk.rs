//! `.bsk` skeletons. The parser lives in `sro_formats::bsk`; this module adds
//! the Bevy asset and loader.

mod loader;

pub use loader::{BskAsset, BskLoader};
pub use sro_formats::bsk::*;
