//! Where the time of the steps goes.

use std::collections::BTreeMap;
use std::time::Duration;

use server::outbox::Frame;
use server::tick::{Part, STEP};
use server::world::Event;

/// How many of the dearest single things are printed.
const DEAREST: usize = 25;
/// How many opcodes are printed of those that go out.
const LOUDEST: usize = 8;

/// What the measured steps took together.
#[derive(Default)]
pub struct Times {
    /// The clock when the step began and when the last part of it ended.
    began: Duration,
    last: Duration,
    steps: Vec<Duration>,
    /// The packets that came in, by opcode: how many, and what the world did with them.
    received: BTreeMap<u16, (usize, Duration)>,
    /// The parts in the order in which every step runs them.
    parts: Vec<(Part, Duration)>,
    /// Which of them comes next.
    place: usize,
    frames: Duration,
    rest: Duration,
    /// The frames that went out, by opcode: how many, and their bytes.
    sent: BTreeMap<u16, (usize, usize)>,
    /// What should not happen: packets the world refused, clients that fell behind.
    amiss: BTreeMap<String, usize>,
}

impl Times {
    pub fn begin(&mut self) {
        self.began = worked();
        self.last = self.began;
        self.place = 0;
    }

    /// The time since the last part ended.
    fn lap(&mut self) -> Duration {
        let now = worked();
        now - std::mem::replace(&mut self.last, now)
    }

    pub fn received(&mut self, opcode: u16) {
        let lap = self.lap();
        let (n, time) = self.received.entry(opcode).or_default();
        *n += 1;
        *time += lap;
    }

    pub fn part(&mut self, part: Part) {
        let lap = self.lap();
        match self.parts.get_mut(self.place) {
            Some((same, time)) => {
                assert_eq!(*same, part, "every step has the same parts");
                *time += lap;
            }
            None => self.parts.push((part, lap)),
        }
        self.place += 1;
    }

    pub fn frames(&mut self) {
        let lap = self.lap();
        self.frames += lap;
    }

    pub fn end(&mut self) {
        let lap = self.lap();
        self.rest += lap;
        self.steps.push(self.last - self.began);
    }

    /// What went out and what went wrong in the step that has ended.
    pub fn count(&mut self, frames: impl Iterator<Item = Frame>, events: Vec<Event>) {
        for frame in frames {
            let (n, bytes) = self.sent.entry(frame.opcode).or_default();
            *n += 1;
            *bytes += frame.body.len();
        }
        for event in events {
            let what = match event {
                Event::Rejected { opcode, reason, .. } => format!("{opcode:#06X} {reason:?}"),
                event => {
                    let whole = format!("{event:?}");
                    let name = whole.split(|c: char| !c.is_alphanumeric()).next();
                    name.unwrap_or_default().to_owned()
                }
            };
            *self.amiss.entry(what).or_default() += 1;
        }
    }

    pub fn print(mut self) {
        self.steps.sort();
        let n = self.steps.len();
        let whole: Duration = self.steps.iter().sum();
        let at = |percent: usize| self.steps[(n - 1) * percent / 100].as_micros();
        println!(
            "a step takes {:.0} us of its {} on average ({:.1} %): half of the steps up to {}, \
             99 of 100 up to {}, the longest {}",
            whole.as_secs_f64() * 1e6 / n as f64,
            STEP.as_micros(),
            100.0 * whole.as_secs_f64() / n as f64 / STEP.as_secs_f64(),
            at(50),
            at(99),
            at(100),
        );
        let row = |name: &str, time: Duration| {
            let mean = time.as_secs_f64() * 1e6 / n as f64;
            let share = 100.0 * time.as_secs_f64() / whole.as_secs_f64();
            println!("{mean:10.1} us {share:5.1} %  {name}");
        };

        let packets: usize = self.received.values().map(|(n, _)| n).sum();
        let packets = format!("{:.1} packets come in", packets as f64 / n as f64);
        let time = self.received.values().map(|(_, time)| *time).sum();
        let mut parts = vec![(packets, time)];
        for (part, time) in &self.parts {
            let name = match part {
                Part::Own(name) => (*name).to_owned(),
                Part::Timer(stage, _) => format!("timers: {stage:?}"),
            };
            match parts.last_mut() {
                Some((last, sum)) if *last == name => *sum += *time,
                _ => parts.push((name, *time)),
            }
        }
        parts.push(("frames are taken".to_owned(), self.frames));
        parts.push(("orders and events are taken".to_owned(), self.rest));
        for (name, time) in &parts {
            row(name, *time);
        }

        println!("the dearest of them:");
        let timers = self.parts.iter().filter_map(|(part, time)| match part {
            Part::Own(_) => None,
            Part::Timer(stage, place) => Some((
                format!("{stage:?} {}:{}", place.file(), place.line()),
                *time,
            )),
        });
        let packets = self.received.iter().map(|(opcode, (of, time))| {
            let each = of.to_owned() as f64 / n as f64;
            (format!("{opcode:#06X} comes in {each:.1} times"), *time)
        });
        let mut single: Vec<(String, Duration)> = timers.chain(packets).collect();
        single.sort_by_key(|(_, time)| std::cmp::Reverse(*time));
        for (name, time) in single.iter().take(DEAREST) {
            row(name, *time);
        }

        let frames: usize = self.sent.values().map(|(n, _)| n).sum();
        let bytes: usize = self.sent.values().map(|(_, bytes)| bytes).sum();
        println!(
            "{} frames and {} bytes go out a step, most of them:",
            frames / n,
            bytes / n
        );
        let mut sent: Vec<_> = self.sent.iter().collect();
        sent.sort_by_key(|(_, (_, bytes))| std::cmp::Reverse(*bytes));
        for (opcode, (of, bytes)) in sent.into_iter().take(LOUDEST) {
            println!("{:10} {:10}  {opcode:#06X}", of / n, bytes / n);
        }
        if !self.amiss.is_empty() {
            println!("amiss: {:?}", self.amiss);
        }
    }
}

/// The time this thread has worked: what else the machine does is not in it.
#[cfg(unix)]
fn worked() -> Duration {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is there for the clock to write to.
    let failed = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) };
    assert_eq!(failed, 0, "the thread has no clock");
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

#[cfg(not(unix))]
fn worked() -> Duration {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed()
}
