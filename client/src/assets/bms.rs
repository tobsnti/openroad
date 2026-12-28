//! `.bms` meshes. The parser lives in `sro_formats::bms`; this module adds the
//! Bevy asset and loader and keeps the old paths (`assets::bms::mesh::JMXVBMS`,
//! `assets::bms::parse_bms`, ...) working.

mod loader;

pub use loader::{BmsAsset, BmsLoader, LightPicture, MODEL_JOINT};
pub use sro_formats::bms::*;
