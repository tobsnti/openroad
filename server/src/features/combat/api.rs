//! What the other modules may use of this feature (ADR 0016).

pub(crate) use super::attack::{actions, break_off, casts, picked, pickers, slay, tell_hp};
pub(crate) use super::blow::{choose, forget, pause, radius, strike};
pub(crate) use super::credit::groups;
pub use super::death::kill;
pub(crate) use super::death::{rise_at, spared};
pub(crate) use super::penalty::SPARED_LEVEL;
pub(crate) use super::recovery::{potion_hp, SOURCE_POTION};
pub(crate) use super::stance::{engage, fights};
pub(crate) use super::target::{barred, stands};
