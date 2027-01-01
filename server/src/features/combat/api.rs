//! What the other modules may use of this feature (ADR 0016).

pub(crate) use super::ailment::{confused, hold, pace};
pub(crate) use super::attack::{
    actions, break_off, casts, held, hurl, picked, pickers, sees, slay,
};
pub(crate) use super::blow::{cast, choose, draw, forget, help, pause, radius, strike};
pub(crate) use super::credit::groups;
pub use super::death::kill;
pub(crate) use super::death::rise_at;
#[cfg(test)]
pub(crate) use super::death::unspare;
pub(crate) use super::penalty::SPARED_LEVEL;
pub(crate) use super::recovery::{cure, mend, potion_hp, SOURCE_POTION};
pub use super::scene::play as play_scene;
pub(crate) use super::stance::{engage, fights};
pub(crate) use super::target::{barred, exposed, stands};
