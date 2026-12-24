//! `.mfo` region maps. The parser lives in `sro_formats::mfo`; this module adds
//! the Bevy asset and loader.

mod loader;

pub use loader::{MFOLoader, MfoAsset};
pub use sro_formats::mfo::*;
