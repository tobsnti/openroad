//! How much a client may send: a budget for each class of packets ([`Rate`]).
//!
//! Idea: every frame costs its class a share of a second. A client may owe its
//! server that time, but only so much of it ([`AT_ONCE`]). So what a line that
//! stood still delivers at once goes through, and who sends without end is cut
//! off before its frames are decoded. The numbers are to stop a program, and no
//! player: in 10,178 recordings of the original client, our own client and our
//! bots, none owes more than 36 frames of the 512 it may.
//!
//! The original server counts all packets alike, and only if its operator wants
//! it to: who sends the hundredth within a minute is cut off
//! [F OpenVSRO, e404152d5]. A player that turns for four seconds would be.

use std::time::{Duration, Instant};

use packets::identity::Rate;

use crate::runtime::INBOUND;

/// Frames of one class that may come at once [S]: twice what may wait for the
/// world, so that a client that fills that queue is not cut off here. After 3
/// minutes without a word, a line delivered 36 requests of the original client
/// within 5 ms [V capture, original client].
const AT_ONCE: u32 = 2 * INBOUND as u32;

/// When the frames of one connection are paid for, by their class.
pub struct Budget {
    movement: Instant,
    action: Instant,
    chat: Instant,
    rare: Instant,
}

impl Budget {
    pub fn new(now: Instant) -> Budget {
        Budget {
            movement: now,
            action: now,
            chat: now,
            rare: now,
        }
    }

    /// Counts a frame that comes at `now`. It is one too many if this is false.
    pub fn allows(&mut self, opcode: u16, now: Instant) -> bool {
        // How many a second it may go on sending [S]. Recorded were in any ten
        // seconds 305, 42, 4 and 38 at most.
        let (paid, a_second) = match packets::rate(opcode).unwrap_or(Rate::Action) {
            // The original client tells where it looks up to twice for each
            // picture it draws [F OpenVSRO, e404152d5], of which a fast screen
            // shows 240.
            Rate::Movement => (&mut self.movement, 512),
            Rate::Action => (&mut self.action, 32),
            Rate::Chat => (&mut self.chat, 2),
            Rate::Rare => (&mut self.rare, 4),
        };
        let price = Duration::from_secs(1) / a_second;
        *paid = (*paid).max(now) + price;
        *paid - now <= price * AT_ONCE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TURN: u16 = 0x7024;
    const CAST: u16 = 0x7074;
    const CHAT: u16 = 0x7025;
    const KEEP_ALIVE: u16 = 0x2002;
    /// No row of the table has it.
    const UNKNOWN: u16 = 0x7FFF;

    /// How many frames `opcode` go through at once.
    fn at_once(budget: &mut Budget, opcode: u16, now: Instant) -> u32 {
        (0..).take_while(|_| budget.allows(opcode, now)).count() as u32
    }

    /// Who used up one class has the others still.
    #[test]
    fn each_class_has_a_budget_of_its_own() {
        let now = Instant::now();
        let mut budget = Budget::new(now);
        for opcode in [TURN, CAST, CHAT, KEEP_ALIVE] {
            assert_eq!(at_once(&mut budget, opcode, now), AT_ONCE, "{opcode:#06X}");
        }
        assert!(!budget.allows(UNKNOWN, now), "it counts as an action");
    }

    /// As often as its class may, a client sends for an hour; twice as often is
    /// too often.
    #[test]
    fn a_class_is_paid_for_by_time() {
        for (opcode, a_second) in [(TURN, 512), (CAST, 32), (CHAT, 2), (KEEP_ALIVE, 4)] {
            let start = Instant::now();
            let goes_through = |a_second: u32| {
                let mut budget = Budget::new(start);
                let apart = Duration::from_secs(1) / a_second;
                (0..3600 * a_second).all(|n| budget.allows(opcode, start + apart * n))
            };
            assert!(goes_through(a_second), "{opcode:#06X}");
            assert!(!goes_through(2 * a_second), "{opcode:#06X}");
        }
    }
}
