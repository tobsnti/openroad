//! What a character earns for its job in a week: a trader a tenth of what its goods bring, which
//! it gives to the guild of the hunters, and a thief or a hunter what it learns. The masters
//! list who earned the most in the last week [F OpenVSRO, e404152d5; V PK2,
//! `SRO_GGW_TR2_RANKING`].
//!
//! **Stated deviation:** a week begins on Monday at midnight in UTC. When it does in the
//! original is not known.

use crate::clock::unix_now;

/// More does not count [F OpenVSRO, e404152d5].
pub(super) const MOST: u32 = 2_000_000_000;

#[derive(Clone, Copy, Default)]
pub(super) struct Earnings {
    /// The week in which they were counted last, since 1970.
    pub(super) week: u32,
    /// In [`Self::week`] and in the one before.
    pub(super) this_week: u32,
    pub(super) last_week: u32,
}

impl Earnings {
    /// What they are by now, however long ago they were counted.
    pub(super) fn now(self) -> Self {
        let week = this_week();
        Self {
            week,
            this_week: self.in_week(week),
            last_week: self.in_week(week - 1),
        }
    }

    /// What was earned in `week`, if that is not too long ago.
    pub(super) fn in_week(self, week: u32) -> u32 {
        match self.week.checked_sub(week) {
            Some(0) => self.this_week,
            Some(1) => self.last_week,
            _ => 0,
        }
    }

    /// `amount` more is earned, or as much less below 0.
    pub(super) fn add(&mut self, amount: i32) {
        *self = self.now();
        self.this_week = self.this_week.saturating_add_signed(amount).min(MOST);
    }
}

pub(super) fn this_week() -> u32 {
    let days = unix_now() / 86_400;
    // The first day of 1970 was a Thursday.
    ((days + 3) / 7) as u32
}

#[cfg(test)]
pub(crate) mod testing {
    use super::super::{career, character};
    use crate::world::World;

    /// What the character `uid` earned this week.
    pub(crate) fn earned(world: &World, uid: u32) -> u32 {
        let career = career(world, character(world, uid).id);
        career.earnings.now().this_week
    }
}
