//! Simulation time in whole steps of 1/30 s.
//!
//! The original server advances its world on a 1/30 s grid and runs AI and
//! movement on a 300 ms timer [V original server]. Its timers add milliseconds
//! truncated per step, which stretches 300 ms to about 307. Ours count steps
//! instead — 300 ms is exactly 9 — so a mob covers exactly its nominal speed;
//! a deliberate deviation (ADR 0013 §6).

use std::panic::Location;
use std::time::Duration;

/// Simulation steps per second.
pub const STEPS_PER_SECOND: u64 = 30;

/// The length of one step.
pub const STEP: Duration = Duration::from_nanos(1_000_000_000 / STEPS_PER_SECOND);

/// The AI and movement timer, in steps: 300 ms.
pub const AI_STEPS: u64 = 9;

/// The stages of a step, in the order they run. The order is a contract: what
/// one stage changes, the later ones of the same step see (ADR 0015).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Characters and monsters walk on.
    Movement,
    /// Swings and casts land, buffs run out.
    Combat,
    /// What a fight leads to and time brings: items fall, are picked up and
    /// go, bodies go, monsters come back.
    World,
    /// What a character waits for: its scroll, its recovery, its logout, the
    /// answer to its question, news of its party.
    Timers,
    /// Monsters decide, every [`AI_STEPS`].
    Ai,
    /// Sessions that took too long, as for their login, are closed.
    Deadlines,
}

/// A part of a step, for whoever measures them ([`crate::world::World::step_in_parts`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// What the step does itself.
    Own(&'static str),
    /// A module's timer, by where it is registered.
    Timer(Stage, &'static Location<'static>),
}

/// How many steps `ms` lasts, rounded up.
pub(crate) fn steps(ms: u32) -> u64 {
    (u64::from(ms) * STEPS_PER_SECOND).div_ceil(1000)
}

/// True on the steps a timer of `period` steps fires (step 0 included).
pub fn fires(step: u64, period: u64) -> bool {
    step.is_multiple_of(period)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ai_timer_is_three_hundred_milliseconds() {
        // Exact in whole milliseconds; `STEP` itself is rounded to nanoseconds.
        assert_eq!(AI_STEPS * 1000 % STEPS_PER_SECOND, 0);
        assert_eq!(AI_STEPS * 1000 / STEPS_PER_SECOND, 300);
        let fired = (0..90).filter(|&s| fires(s, AI_STEPS)).count();
        assert_eq!(fired, 10, "ten times in three seconds");
    }
}
