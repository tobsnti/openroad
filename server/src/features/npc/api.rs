//! What the other modules may use of this feature (ADR 0016).

pub(crate) use super::scroll::start as start_scroll;
pub(crate) use super::talk::{end_talk, shown, talks_about};
pub(crate) use super::teleport::return_point;
pub use super::teleport::{start as start_teleport, FIRST_RETURN_POINT};
