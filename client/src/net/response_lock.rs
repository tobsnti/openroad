//! The original's answer lock for its two request/answer pairs.
//!
//! The original holds a request from the moment it is sent until its answer
//! arrives, and its send path drops the same request in between without a
//! word `[V original handler]`. Exactly two pairs are held, each request its
//! own group; every other opcode goes out as asked. The lock is a field of the
//! connection, so a new connection starts free.
//!
//! Deliberate deviation: the original waits for the answer forever, so a server
//! that never answers would lock NPC talk for good. We give the request back
//! after [`ANSWER_WAIT`], far above the measured 0x7046 -> 0xB046 answer time
//! (n=37: median 135 ms, p90 182 ms, max 390 ms `[V capture, peer vSRO]`).

use std::time::Duration;

/// (request, answer): talk `0x7046`/`0xB046`, stall leave `0x70B5`/`0xB0B5`.
const PAIRS: [(u16, u16); 2] = [(0x7046, 0xB046), (0x70B5, 0xB0B5)];

/// How long a request waits for its answer before it is given back.
pub const ANSWER_WAIT: Duration = Duration::from_secs(2);

/// When each pair's request went out, while it waits for its answer.
#[derive(Default)]
pub struct ResponseLock {
    sent: [Option<Duration>; PAIRS.len()],
}

impl ResponseLock {
    /// Whether `opcode` may be sent at `now`. A request that may is held from
    /// here on; one that is held already may not.
    pub fn admit(&mut self, opcode: u16, now: Duration) -> bool {
        let Some(pair) = PAIRS.iter().position(|&(request, _)| request == opcode) else {
            return true;
        };
        if self.sent[pair].is_some() {
            return false;
        }
        self.sent[pair] = Some(now);
        true
    }

    /// Whether `opcode` is the request of one of the pairs.
    pub fn is_request(opcode: u16) -> bool {
        PAIRS.iter().any(|&(request, _)| request == opcode)
    }

    /// Whether `opcode` is a request that went out and still waits for its
    /// answer, so the send path would hold it back now.
    pub fn held(&self, opcode: u16) -> bool {
        PAIRS
            .iter()
            .position(|&(request, _)| request == opcode)
            .is_some_and(|pair| self.sent[pair].is_some())
    }

    /// A received answer frees its request, whatever its result.
    pub fn release(&mut self, opcode: u16) {
        if let Some(pair) = PAIRS.iter().position(|&(_, answer)| answer == opcode) {
            self.sent[pair] = None;
        }
    }

    /// Gives back one request that has waited [`ANSWER_WAIT`] at `now` and
    /// returns its opcode; `None` when no request has.
    pub fn expire(&mut self, now: Duration) -> Option<u16> {
        let pair = self
            .sent
            .iter()
            .position(|sent| sent.is_some_and(|at| now.saturating_sub(at) >= ANSWER_WAIT))?;
        self.sent[pair] = None;
        Some(PAIRS[pair].0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: Duration = Duration::from_secs(1);

    /// Both pairs by name rather than through `PAIRS`, so a pair missing from
    /// the table fails here.
    const NAMED: [(u16, u16); 2] = [(0x7046, 0xB046), (0x70B5, 0xB0B5)];

    #[test]
    fn a_request_is_held_until_its_own_answer() {
        for (request, answer) in NAMED {
            let (other_request, other_answer) = NAMED
                .into_iter()
                .find(|&(other, _)| other != request)
                .expect("two pairs");
            let mut lock = ResponseLock::default();
            assert!(lock.admit(request, T0));
            assert!(!lock.admit(request, T0), "{request:#06X} went out twice");
            assert!(
                lock.admit(other_request, T0),
                "{request:#06X} held {other_request:#06X} too"
            );
            lock.release(other_answer);
            assert!(
                !lock.admit(request, T0),
                "{other_answer:#06X} freed {request:#06X}"
            );
            lock.release(answer);
            assert!(
                lock.admit(request, T0),
                "{answer:#06X} did not free {request:#06X}"
            );
        }
    }

    #[test]
    fn an_unanswered_request_is_given_back_after_two_seconds() {
        for (request, _) in NAMED {
            let mut lock = ResponseLock::default();
            assert!(lock.admit(request, T0));
            let almost = T0 + Duration::from_millis(1900);
            assert_eq!(lock.expire(almost), None);
            assert!(!lock.admit(request, almost));
            let later = T0 + Duration::from_millis(2100);
            assert_eq!(lock.expire(later), Some(request));
            assert_eq!(lock.expire(later), None, "{request:#06X} given back twice");
            assert!(lock.admit(request, later));
        }
    }

    /// The original's table holds none of these `[V original handler]`.
    #[test]
    fn unpaired_opcodes_are_never_held() {
        let mut lock = ResponseLock::default();
        for opcode in [0x7034, 0x7050, 0x7051, 0x704B, 0x705A, 0x704C] {
            assert!(lock.admit(opcode, T0), "{opcode:#06X}");
            assert!(lock.admit(opcode, T0), "{opcode:#06X} held");
        }
        assert_eq!(lock.expire(T0 * 10), None);
    }
}
