//! What the other modules may use of this feature (ADR 0016).

pub(crate) use super::copies::{close, open, way_in};
pub(crate) use super::entry::may_enter;
pub(crate) use super::loading::{around, load};
pub(crate) use super::party_worlds::way_into;
pub(crate) use super::recall::{call, may_call};
pub(crate) use super::scroll::{scroll_holds, scroll_works, start as start_scroll, Destination};
pub use super::teleport::start as start_teleport;
pub(crate) use super::teleport::{
    arrival, gate_named, link, return_point, HAS_TRANSPORT, NO_TARGET,
};
