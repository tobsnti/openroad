//! The client's side of walking: the rules live in `sro_nav`, this module
//! answers them from the loaded assets ([`NavMeshRaycast`]).

pub mod decal;
pub mod dungeon;
pub mod index;
pub mod location;
mod raycast;

pub use index::NavObjectGrid;
pub use location::{NavLocation, NavStep};
pub use raycast::{NavMeshRaycast, ObjectNavMesh};
pub(crate) use sro_nav::OBJECT_BLOCK_Y_BAND;
