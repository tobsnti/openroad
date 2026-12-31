//! The game's file formats, parsed without Bevy (layer 1, `xtask/layers.toml`).
//! The client wraps a parsed type in its own Bevy asset type where it needs
//! one, e.g. `BmsAsset` in `client/src/assets/bms/loader.rs`.

pub mod ainav;
pub mod ban;
pub mod binread;
pub mod bms;
pub mod bmt;
pub mod bsk;
pub mod bsr;
pub mod buf_ext;
pub mod cpd;
pub mod ddj;
pub mod dof;
pub mod intro_scene;
pub mod mfo;
pub mod nav_mesh_edge_flag;
pub mod nvm;
pub mod object_ifo;
pub mod pk2;
pub mod scene_script;
pub mod strings;
#[cfg(test)]
mod unpacked;
pub mod xz_buckets;
