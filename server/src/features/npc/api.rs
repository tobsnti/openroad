//! What the other modules may use of this feature (ADR 0016).

pub(crate) use super::scroll::start as start_scroll;
pub(crate) use super::talk::{near, talks_to};
pub(crate) use super::teleport::return_point;
pub use super::teleport::start as start_teleport;
