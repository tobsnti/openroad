//! `.nvm` terrain nav meshes. The parser lives in `sro_formats::nvm`; this
//! module adds the Bevy asset and loader and keeps the old paths
//! (`assets::nvm::JMXVNVM`, `assets::nvm::nav_cell_quad::...`) working.

pub mod loader;

pub use loader::{NvmAsset, NvmLoader};
pub use sro_formats::nvm::*;
