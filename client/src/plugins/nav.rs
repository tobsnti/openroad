//! The client's side of walking: the rules live in `sro_nav`, this module
//! answers them from the loaded assets ([`NavMeshRaycast`]).

pub mod decal;
pub mod dungeon;
pub mod ground;
pub mod index;
pub mod location;
mod raycast;
pub mod ring;
pub mod way;

pub use index::NavObjectGrid;
pub use location::{NavLocation, NavStep};
#[cfg(test)]
pub(crate) use raycast::tests::{add_deck, spawn_flat_terrain};
pub use raycast::{NavMeshRaycast, ObjectNavMesh, ShutPlace};
pub(crate) use sro_nav::OBJECT_BLOCK_Y_BAND;
