//! The probe of an account: frames the bot sends once after `GameReady`.
//!
//! Idea: the notation of `NETCHECK_PROBE` (`client/src/netcheck.rs`), so a probe
//! written for the netcheck client runs here: `<opcode-hex>:<body-hex>` sends a
//! frame, `wait:<opcode-hex>:<seconds>` holds the frames behind it until that
//! opcode arrives or the seconds are up, and then goes on either way. A wait
//! after a frame begins when that frame goes out; a wait before any frame
//! counts an opcode that arrived since the log-in. The netcheck client's `drop`
//! (the uid of the item that fell last) is not known here and is refused.

use std::time::{Duration, Instant};

use bytes::Bytes;

#[derive(Debug, PartialEq)]
pub enum Step {
    Send(u16, Bytes),
    Wait(u16, Duration),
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
        let bytes = (0..body.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&body[i..(i + 2).min(body.len())], 16))
            .collect::<Result<Vec<u8>, _>>()
            .map_err(|e| format!("probe: bad body {body:?}: {e}"))?;
        steps.push(Step::Send(opcode(op)?, Bytes::from(bytes)));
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
    pub fn ready(&mut self, now: Instant, seen: impl Fn(u16) -> bool) -> Vec<(u16, Bytes)> {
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
                Some(Step::Send(op, body)) => {
                    out.push((op, body));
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
                Step::Send(0x7021, Bytes::from_static(&[1, 2])),
                Step::Wait(0xB021, Duration::from_secs(2)),
                Step::Send(0x70B1, Bytes::new()),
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
        assert_eq!(probe.ready(start, |_| false).len(), 1);
        assert!(probe.ready(start, |_| false).is_empty());
        assert!(probe
            .ready(start + Duration::from_secs(1), |_| false)
            .is_empty());
        let late = probe.ready(start + Duration::from_secs(3), |_| false);
        assert_eq!(late.len(), 1);
        assert!(probe.done());
    }

    #[test]
    fn an_answer_ends_the_wait_early() {
        let mut probe = Probe::new(parse("7021:01,wait:b021:30,70b1:02").unwrap());
        let now = Instant::now();
        assert_eq!(probe.ready(now, |_| false).len(), 1);
        assert_eq!(probe.ready(now, |op| op == 0xB021).len(), 1);
    }
}
