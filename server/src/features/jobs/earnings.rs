//! What a character earns for its job in a week: a trader a tenth of what its goods bring, which
//! it gives to the guild of the hunters, and a thief or a hunter what it learns. The masters
//! list who earned the most in the last week [F OpenVSRO, e404152d5; V PK2,
//! `SRO_GGW_TR2_RANKING`].
//!
//! **Stated deviation:** a week begins on Monday at midnight in UTC. When it does in the
//! original is not known.

use crate::clock::unix_now;

/// More does not count [F OpenVSRO, e404152d5].
const MOST: u32 = 2_000_000_000;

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
        let (this_week, last_week) = match week.saturating_sub(self.week) {
            0 => (self.this_week, self.last_week),
            1 => (0, self.this_week),
            _ => (0, 0),
        };
        Self {
            week,
            this_week,
            last_week,
        }
    }

    pub(super) fn add(&mut self, amount: u32) {
        *self = self.now();
        self.this_week = self.this_week.saturating_add(amount).min(MOST);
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
