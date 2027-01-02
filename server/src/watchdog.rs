//! The watchdog reports a world that hangs. If it does not go on, it ends the
//! process, whose clients would wait for nothing.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Weak};
use std::thread;
use std::time::Duration;

use crate::output::say;
use crate::tick::Part;
use crate::world::SessionId;

/// The time between two looks at the world.
pub(crate) const LOOK: Duration = Duration::from_secs(1);

/// The looks without a step after which a world is reported, and those after
/// which the process ends [S]. It is reported late enough for a store that
/// hangs to be named first ([`crate::persist::PATIENCE`]). The original's game
/// server reports after 30 s and ends after 70 s [F OpenVSRO, e404152d5].
const REPORTED: u32 = 10;
const ENDED: u32 = 60;

/// What the watchdog sees of the simulation thread.
#[derive(Default)]
pub(crate) struct Pulse {
    steps: AtomicU64,
    at: Mutex<At>,
}

impl Pulse {
    /// The world has taken so many `steps`.
    pub fn stepped(&self, steps: u64) {
        self.steps.store(steps, Ordering::Relaxed);
    }

    pub fn is_at(&self, at: At) {
        *self.at.lock().unwrap() = at;
    }
}

/// What the simulation thread is doing.
#[derive(Clone, Copy, Default)]
pub(crate) enum At {
    /// It gives the connections and the store what they get, and reports.
    #[default]
    Turn,
    Frame(SessionId, u16),
    /// The end of a session.
    HangUp(SessionId),
    /// What the admin, a login or the store wants of the world.
    Query,
    /// A step, and the last part of it that is done.
    Step(Option<Part>),
}

impl fmt::Display for At {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            At::Turn => f.write_str("it was handing over frames and orders"),
            At::Frame(SessionId(id), opcode) => {
                write!(f, "it was at 0x{opcode:04X} of session {id}")
            }
            At::HangUp(SessionId(id)) => write!(f, "it was ending session {id}"),
            At::Query => f.write_str("it was at a command"),
            At::Step(None) => f.write_str("it had just begun a step"),
            At::Step(Some(part)) => write!(f, "it was in a step, {part:?} was done"),
        }
    }
}

/// Looks at the world every `look`, until the world ends.
///
/// It goes by its looks and not by a clock, because a clock can run on while
/// nobody does anything: on Windows while the machine sleeps, everywhere while
/// the process is stopped. By a clock every world would hang that wakes up.
///
/// It ends the process with an abort, so that the system can keep the stacks of
/// all threads: macOS writes a crash report, Linux a core dump if it is set up
/// to.
pub(crate) fn watch(world: &Weak<Pulse>, look: Duration) {
    let (mut seen, mut looks) = (0, 0);
    loop {
        thread::sleep(look);
        let Some(pulse) = world.upgrade() else { return };
        let steps = pulse.steps.load(Ordering::Relaxed);
        looks = if steps == seen { looks + 1 } else { 0 };
        seen = steps;
        let at = *pulse.at.lock().unwrap();
        if looks == REPORTED {
            say(format!(
                "world: no step for {REPORTED} s, {at}; the server ends after {ENDED} s"
            ));
        }
        if looks == ENDED {
            say(format!(
                "world: no step for {ENDED} s, {at}; the server ends"
            ));
            // The line has to be written first.
            thread::sleep(Duration::from_secs(1));
            std::process::abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};
    use std::sync::Arc;

    use super::*;

    /// Set for the child process.
    const CHILD: &str = "OPENROAD_TEST_CHILD";

    /// The world of the child takes its steps for a second and hangs then. Before that the process
    /// is stopped for longer than a world may hang, and the clock runs on.
    #[test]
    fn a_world_that_hangs_ends_and_one_that_slept_does_not() {
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "watchdog::tests::the_world_that_hangs"])
            .args(["--ignored", "--nocapture"])
            .env(CHILD, "1")
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        #[cfg(unix)]
        {
            let signal = |signal: &str| {
                let process = child.id().to_string();
                let kill = Command::new("kill").args([signal, &process]).status();
                assert!(kill.unwrap().success());
            };
            thread::sleep(Duration::from_millis(300));
            signal("-STOP");
            thread::sleep(Duration::from_secs(2));
            signal("-CONT");
        }
        let ended = child.wait_with_output().unwrap();
        assert!(!ended.status.success());
        let said = String::from_utf8(ended.stderr).unwrap();
        let (_, last) = said.split_once("now it hangs\n").expect("it lived to hang");
        let last: Vec<&str> = last.lines().collect();
        let reported = "world: no step for 10 s, it was at 0x7074 of session 7; \
                        the server ends after 60 s";
        let ends = "world: no step for 60 s, it was at 0x7074 of session 7; the server ends";
        assert_eq!(last, [reported, ends]);
    }

    #[test]
    #[ignore = "a child process of a_world_that_hangs_ends_and_one_that_slept_does_not"]
    fn the_world_that_hangs() {
        if std::env::var_os(CHILD).is_some() {
            let pulse = Arc::new(Pulse::default());
            let watched = Arc::downgrade(&pulse);
            thread::spawn(move || watch(&watched, Duration::from_millis(20)));
            for steps in 1..=200 {
                pulse.stepped(steps);
                thread::sleep(Duration::from_millis(5));
            }
            pulse.is_at(At::Frame(SessionId(7), 0x7074));
            say("now it hangs".to_owned());
            thread::sleep(Duration::from_secs(20));
        }
    }
}
