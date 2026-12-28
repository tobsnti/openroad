//! The probe of an account: frames the bot sends once after `GameReady`.
//!
//! Idea: the notation of `NETCHECK_PROBE` (`client/src/netcheck.rs`), so a probe
//! written for the netcheck client runs here: `<opcode-hex>:<body-hex>` sends a
//! frame, `wait:<opcode-hex>:<seconds>` holds the frames behind it until that
//! opcode arrives or the seconds are up, and then goes on either way. A wait
//! after a frame begins when that frame goes out; a wait before any frame
//! counts an opcode that arrived since the log-in. The netcheck client's `drop`
//! (the uid of the item that fell last) is not known here and is refused. A body
//! may hold `{mount}`: the number of the bot's own animal, the first four bytes of
//! the last `0x30C8` it received; the frame waits until one has come.

use std::time::{Duration, Instant};

use bytes::Bytes;

/// A piece of a body: bytes as written, or the bot's mount number.
#[derive(Debug, PartialEq, Clone)]
pub enum Part {
    Bytes(Vec<u8>),
    Mount,
}

#[derive(Debug, PartialEq)]
pub enum Step {
    Send(u16, Vec<Part>),
    Wait(u16, Duration),
}

fn hex(text: &str) -> Result<Vec<u8>, String> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..(i + 2).min(text.len())], 16))
        .collect::<Result<Vec<u8>, _>>()
        .map_err(|e| format!("probe: bad body {text:?}: {e}"))
}

fn opcode(text: &str) -> Result<u16, String> {
    u16::from_str_radix(text.trim_start_matches("0x"), 16)
        .map_err(|e| format!("probe: bad opcode {text:?}: {e}"))
}

/// The steps `spec` describes.
pub fn parse(spec: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for entry in spec.split(',').filter(|s| !s.is_empty()) {
        if let Some(wait) = entry.strip_prefix("wait:") {
            let (op, secs) = wait
                .split_once(':')
                .ok_or(format!("probe: {entry:?} needs <opcode>:<seconds>"))?;
            let secs = secs
                .parse()
                .map_err(|e| format!("probe: bad seconds in {entry:?}: {e}"))?;
            steps.push(Step::Wait(opcode(op)?, Duration::from_secs(secs)));
            continue;
        }
        let (op, body) = entry.split_once(':').unwrap_or((entry, ""));
        let body = body.trim();
        if body.ends_with("drop") {
            return Err(format!(
                "probe: {entry:?} uses `drop`, which a bot cannot know"
            ));
        }
        let mut parts = Vec::new();
        for (i, piece) in body.split("{mount}").enumerate() {
            if i > 0 {
                parts.push(Part::Mount);
            }
            parts.push(Part::Bytes(hex(piece)?));
        }
        steps.push(Step::Send(opcode(op)?, parts));
    }
    Ok(steps)
}

/// A probe being played: the steps left and the wait in progress.
pub struct Probe {
    steps: std::collections::VecDeque<Step>,
    waiting: Option<(u16, Instant)>,
}

impl Probe {
    pub fn new(steps: Vec<Step>) -> Probe {
        Probe {
            steps: steps.into(),
            waiting: None,
        }
    }

    pub fn done(&self) -> bool {
        self.steps.is_empty() && self.waiting.is_none()
    }

    /// The frames to send now. `seen` is a function: has this opcode arrived since
    /// the frame before the wait went out.
    pub fn ready(
        &mut self,
        now: Instant,
        seen: impl Fn(u16) -> bool,
        mount: Option<[u8; 4]>,
    ) -> Vec<(u16, Bytes)> {
        let mut out = Vec::new();
        loop {
            if let Some((op, until)) = self.waiting {
                if !(seen(op) || now >= until) {
                    return out;
                }
                self.waiting = None;
            }
            match self.steps.pop_front() {
                None => return out,
                Some(Step::Send(op, parts)) => {
                    let mut body = Vec::new();
                    for part in &parts {
                        match (part, mount) {
                            (Part::Bytes(bytes), _) => body.extend_from_slice(bytes),
                            (Part::Mount, Some(number)) => body.extend_from_slice(&number),
                            (Part::Mount, None) => {
                                // no animal yet: the frame waits for its number
                                self.steps.push_front(Step::Send(op, parts));
                                return out;
                            }
                        }
                    }
                    out.push((op, Bytes::from(body)));
                    // what a wait behind it listens for must arrive after this frame
                    return out;
                }
                Some(Step::Wait(op, secs)) => self.waiting = Some((op, now + secs)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_netcheck_notation_reads_frames_and_waits() {
        let steps = parse("7021:0102,wait:b021:2,70b1:").unwrap();
        assert_eq!(
            steps,
            [
                Step::Send(0x7021, vec![Part::Bytes(vec![1, 2])]),
                Step::Wait(0xB021, Duration::from_secs(2)),
                Step::Send(0x70B1, vec![Part::Bytes(vec![])]),
            ]
        );
    }

    #[test]
    fn a_probe_that_cannot_be_read_is_an_error() {
        assert!(parse("zz:00").is_err());
        assert!(parse("7021:0g").is_err());
        assert!(parse("7074:010201drop").is_err());
        assert!(parse("wait:b021").is_err());
    }

    #[test]
    fn a_frame_waits_for_the_answer_of_the_one_before_or_for_the_seconds() {
        let mut probe = Probe::new(parse("7021:01,wait:b021:2,70b1:02").unwrap());
        let start = Instant::now();
        assert_eq!(probe.ready(start, |_| false, None).len(), 1);
        assert!(probe.ready(start, |_| false, None).is_empty());
        assert!(probe
            .ready(start + Duration::from_secs(1), |_| false, None)
            .is_empty());
        let late = probe.ready(start + Duration::from_secs(3), |_| false, None);
        assert_eq!(late.len(), 1);
        assert!(probe.done());
    }

    #[test]
    fn an_answer_ends_the_wait_early() {
        let mut probe = Probe::new(parse("7021:01,wait:b021:30,70b1:02").unwrap());
        let now = Instant::now();
        assert_eq!(probe.ready(now, |_| false, None).len(), 1);
        assert_eq!(probe.ready(now, |op| op == 0xB021, None).len(), 1);
    }

    #[test]
    fn a_frame_with_the_mount_number_waits_for_it() {
        let mut probe = Probe::new(parse("70b2:01{mount}02").unwrap());
        let now = Instant::now();
        assert!(probe.ready(now, |_| false, None).is_empty());
        assert!(!probe.done());
        let sent = probe.ready(now, |_| false, Some([0x0A, 0x0B, 0x0C, 0x0D]));
        assert_eq!(
            sent,
            [(0x70B2, Bytes::from_static(&[1, 0x0A, 0x0B, 0x0C, 0x0D, 2]))]
        );
        assert!(probe.done());
    }
}
