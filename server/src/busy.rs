//! What the simulation thread is busy with, for whoever measures a running server
//! (`BENCH_STEP_TIMES`): one line every so many seconds.

use std::time::{Duration, Instant};

use crate::tick::{STEP, STEPS_PER_SECOND};
use crate::world::World;

/// What the thread did since the last line.
pub(crate) struct Busy {
    /// Every how many seconds of steps there is a line.
    seconds: u32,
    since: Instant,
    steps: Vec<Duration>,
    /// How long it waited for the next step or frame.
    pub waited: Duration,
    /// How many frames it gave to the connections.
    pub frames: usize,
}

impl Busy {
    pub fn new(seconds: u32, now: Instant) -> Busy {
        Busy {
            seconds,
            since: now,
            steps: Vec::new(),
            waited: Duration::ZERO,
            frames: 0,
        }
    }

    /// `world` took a step from `started` until `now`: the line, if it is time for one.
    pub fn stepped(&mut self, started: Instant, now: Instant, world: &World) -> Option<String> {
        self.steps.push(now - started);
        if (self.steps.len() as u64) < u64::from(self.seconds) * STEPS_PER_SECOND {
            return None;
        }
        self.steps.sort_unstable();
        let ms = |time: Duration| time.as_secs_f64() * 1000.0;
        let at = |percent: usize| ms(self.steps[(self.steps.len() - 1) * percent / 100]);
        let mean = ms(self.steps.iter().sum::<Duration>()) / self.steps.len() as f64;
        let passed = (now - self.since).as_secs_f64();
        let line = format!(
            "steps: mean {:.2} p50 {:.2} p99 {:.2} max {:.2} ms of {:.1}, thread busy {:.0} %, \
             {} characters, {} monsters, {:.0} frames/s out",
            mean,
            at(50),
            at(99),
            at(100),
            ms(STEP),
            100.0 * (1.0 - self.waited.as_secs_f64() / passed),
            world.online(),
            world.monsters().count(),
            self.frames as f64 / passed,
        );
        *self = Busy::new(self.seconds, now);
        Some(line)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::refdata::RefData;
    use crate::store::MemoryStore;

    #[test]
    fn a_line_says_what_was_done_since_the_last_one() {
        let world = World::new(Arc::new(MemoryStore::default()), RefData::default());
        let start = Instant::now();
        let late = start + Duration::from_secs(2);
        let mut busy = Busy::new(1, start);
        (busy.waited, busy.frames) = (Duration::from_millis(1500), 600);
        let step =
            |busy: &mut Busy, ms| busy.stepped(late - Duration::from_millis(ms), late, &world);
        assert!((1..30).all(|ms| step(&mut busy, ms).is_none()));
        let line = "steps: mean 15.50 p50 15.00 p99 29.00 max 30.00 ms of 33.3, thread busy 25 %, \
                    0 characters, 0 monsters, 300 frames/s out";
        assert_eq!(step(&mut busy, 30).as_deref(), Some(line));
        assert!(step(&mut busy, 1).is_none() && busy.frames == 0);
    }
}
