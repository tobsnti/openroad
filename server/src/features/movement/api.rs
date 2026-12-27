//! What the other modules may use of this feature (ADR 0016).

pub(crate) use super::motion::{change_gait, gait, motion, rise, sit, Motion};
pub(crate) use super::riding::{dismount, mount, tell_mount_hp};
pub(crate) use super::walking::{approach, face, go, halt, in_reach, update_speeds};
