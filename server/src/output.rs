//! What the running server writes to standard error.
//!
//! That can stand still: Ctrl-S stops a terminal, and marking text stops a
//! Windows console. Whoever writes to it then waits until it goes on. The world
//! and the network must not, so their lines go into a queue, and a thread of its
//! own writes them.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::LazyLock;
use std::thread;

/// How many lines wait for an output that stands still [S].
const WAITING: usize = 1024;

static STDERR: LazyLock<Output> = LazyLock::new(|| Output::new(|line| eprintln!("{line}")));

/// Writes `line` to standard error without waiting for it. While too many lines
/// wait already it is lost, and the next one that is not says how many were.
pub fn say(line: String) {
    STDERR.say(line);
}

struct Output {
    /// The lines, each with the number of those lost right before it.
    queue: SyncSender<(u64, String)>,
    lost: AtomicU64,
}

impl Output {
    /// `write` gets one line after the other, on a thread of its own.
    fn new(mut write: impl FnMut(String) + Send + 'static) -> Output {
        let (queue, lines) = sync_channel::<(u64, String)>(WAITING);
        let writing = move || {
            for (lost, line) in lines {
                if lost > 0 {
                    write(format!("lines missing here, nobody took them: {lost}"));
                }
                write(line);
            }
        };
        // Without the thread the lines are lost, and the server goes on.
        let _ = thread::Builder::new()
            .name("output".to_owned())
            .spawn(writing);
        Output {
            queue,
            lost: AtomicU64::new(0),
        }
    }

    fn say(&self, line: String) {
        let lost = self.lost.swap(0, Ordering::Relaxed);
        if self.queue.try_send((lost, line)).is_err() {
            self.lost.fetch_add(lost + 1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    #[test]
    fn nobody_waits_for_an_output_that_stands_still() {
        let (goes_on, stands_still) = channel::<()>();
        let (write, written) = channel();
        let output = Output::new(move |line| {
            write.send(line).unwrap();
            // Until `goes_on` is dropped.
            let _ = stands_still.recv();
        });
        let next = || written.recv().unwrap();

        output.say("first".to_owned());
        assert_eq!(next(), "first");
        for n in 0..WAITING + 3 {
            output.say(n.to_string());
        }
        drop(goes_on);
        for n in 0..WAITING {
            assert_eq!(next(), n.to_string());
        }
        output.say("last".to_owned());
        assert_eq!(next(), "lines missing here, nobody took them: 3");
        assert_eq!(next(), "last");
    }
}
