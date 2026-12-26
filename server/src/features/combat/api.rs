//! What the other modules may use of this feature (ADR 0016).

pub(crate) use super::attack::{
    actions, break_off, casts, picked, pickers, slay, tell_hp, CHARACTER_RADIUS,
};
pub(crate) use super::blow::strike;
pub(crate) use super::credit::groups;
pub(crate) use super::death::attackable;
pub use super::death::kill;
pub(crate) use super::penalty::SPARED_LEVEL;
pub(crate) use super::stance::{engage, fights};
