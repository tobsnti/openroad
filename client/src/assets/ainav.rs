//! AINavData dungeon routing tables. The parser lives in `sro_formats::ainav`;
//! this module adds the Bevy asset and loader.

mod loader;

pub use loader::{AinavAsset, AinavLoader};
pub use sro_formats::ainav::*;
