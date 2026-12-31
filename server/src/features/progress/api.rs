//! What the other modules may use of this feature (ADR 0016).

pub(crate) use super::kill::{exp_of_pet, level_rate, shares};
pub(crate) use super::level::{gain, gain_skill_points};
pub use super::level::{grant as grant_exp, raise as raise_level};
pub(crate) use super::withdraw::offer as offer_withdrawal;
