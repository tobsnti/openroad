//! What the other modules may use of this feature (ADR 0016).

pub(crate) use super::ailment::{hold, pace};
pub(crate) use super::attack::{actions, break_off, casts, held, picked, pickers, slay, tell_hp};
pub(crate) use super::blow::{cast, choose, draw, forget, help, pause, radius, strike};
pub(crate) use super::credit::groups;
pub use super::death::kill;
#[cfg(test)]
pub(crate) use super::death::unspare;
pub(crate) use super::death::{rise_at, spare};
pub(crate) use super::penalty::SPARED_LEVEL;
pub(crate) use super::recovery::{cure, potion_hp, SOURCE_POTION};
pub use super::scene::play as play_scene;
pub(crate) use super::stance::{engage, fights};
pub(crate) use super::target::{barred, exposed, stands};
