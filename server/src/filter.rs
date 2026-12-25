//! What the state of a character forbids its client to ask for.
//!
//! Idea: the original server looks a request up in a table before it handles
//! it [F OpenVSRO, e404152d5]. That table is data here,
//! `server/data/msgfilter.tsv`: a dead character's client, for one, may ask
//! for 17 things only. The dimensions of the state are no fields. Each is a
//! function of the module that knows it ([`Registrar::dimension`]), so
//! nothing has to be kept in step.
//!
//! What the client is told depends on the opcode alone
//! (`server/data/msgfilter_antwort.tsv`).
//!
//! [`Registrar::dimension`]: crate::registrar::Registrar::dimension

use std::collections::HashMap;

use bytes::Bytes;
use packets::Packet;

const RULES: &str = include_str!("../data/msgfilter.tsv");
const ANSWERS: &str = include_str!("../data/msgfilter_antwort.tsv");

pub(crate) struct Filter {
    rules: HashMap<(&'static str, u8), Rule>,
    answers: HashMap<u16, Answer>,
}

struct Rule {
    /// Whether the opcodes are all that is allowed, or all that is refused.
    allow: bool,
    opcodes: Vec<u16>,
}

/// What the client is told about a refused request.
pub(crate) enum Answer {
    Packet(Box<Packet>),
    /// The module that handles the request builds it.
    Module,
    /// Nothing refuses this request.
    Pass,
}

impl Default for Filter {
    /// The rules of the original server. A mistake in the files panics here, so
    /// the first test that builds a world finds it.
    fn default() -> Filter {
        let mut rules = HashMap::new();
        for line in lines(RULES) {
            let [dimension, value, _name, mode, opcodes, _source] = columns(line);
            let rule = Rule {
                allow: match mode {
                    "allow" => true,
                    "block" => false,
                    _ => panic!("mode in `{line}`"),
                },
                opcodes: match opcodes {
                    "-" => Vec::new(),
                    list => list.split(',').map(hex).collect(),
                },
            };
            let value = value.parse().expect(line);
            let earlier = rules.insert((dimension, value), rule);
            assert!(earlier.is_none(), "a second rule: `{line}`");
        }
        let mut answers = HashMap::new();
        for line in lines(ANSWERS) {
            let [opcode, answer, _source] = columns(line);
            let answer = match answer.split(' ').collect::<Vec<_>>()[..] {
                ["code", opcode, code] => Answer::Packet(Box::new(failure(hex(opcode), hex(code)))),
                ["module"] => Answer::Module,
                ["pass"] => Answer::Pass,
                _ => panic!("answer in `{line}`"),
            };
            let earlier = answers.insert(hex(opcode), answer);
            assert!(earlier.is_none(), "a second answer: `{line}`");
        }
        Filter { rules, answers }
    }
}

impl Filter {
    /// Whether a rule names this dimension.
    pub fn knows(&self, dimension: &str) -> bool {
        self.rules.keys().any(|(known, _)| *known == dimension)
    }

    /// Whether the request `opcode` is refused while `dimension` has `value`.
    pub fn refuses(&self, dimension: &'static str, value: u8, opcode: u16) -> bool {
        let rule = self.rules.get(&(dimension, value));
        rule.is_some_and(|rule| rule.opcodes.contains(&opcode) != rule.allow)
            && !matches!(self.answer(opcode), Some(Answer::Pass))
    }

    /// `None` for a request that is refused in silence.
    pub fn answer(&self, opcode: u16) -> Option<&Answer> {
        self.answers.get(&opcode)
    }
}

/// `02 <code>` as the packet of the answer opcode.
fn failure(opcode: u16, code: u16) -> Packet {
    let [low, high] = code.to_le_bytes();
    let body = Bytes::copy_from_slice(&[2, low, high]);
    Packet::deserialize(opcode, body).expect("an answer that can carry a code")
}

fn lines(file: &'static str) -> impl Iterator<Item = &'static str> {
    file.lines().filter(|line| !line.starts_with('#'))
}

fn columns<const N: usize>(line: &'static str) -> [&'static str; N] {
    let columns: Vec<&str> = line.split('\t').collect();
    columns
        .try_into()
        .unwrap_or_else(|_| panic!("columns of `{line}`"))
}

fn hex(opcode: &str) -> u16 {
    let digits = opcode.strip_prefix("0x").expect(opcode);
    u16::from_str_radix(digits, 16).expect(opcode)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three requests counted out over the original's lists: alchemy and asking
    /// to trade by occupation, talking to an NPC by every dimension.
    #[test]
    fn a_state_refuses_what_the_original_refuses() {
        let filter = Filter::default();
        let refused_at = |opcode, dimension| -> Vec<u8> {
            let refuses = |value: &u8| filter.refuses(dimension, *value, opcode);
            (0..=u8::MAX).filter(refuses).collect()
        };
        assert_eq!(refused_at(0x7150, "occupation"), [1, 2, 4, 5, 7, 9]);
        assert_eq!(refused_at(0x7081, "occupation"), [2, 4, 5, 6, 7, 9]);
        let talk = |dimension| refused_at(0x7046, dimension);
        assert_eq!(talk("life"), [0, 2, 3]);
        assert_eq!(talk("movement"), [4, 9, 10, 13, 18, 19]);
        assert_eq!(talk("restraint"), [9, 10, 19]);
        assert_eq!(talk("body"), [0u8; 0]);
        assert_eq!(talk("teleport"), [1]);
        assert_eq!(talk("logout"), [2, 3, 4, 5]);
        assert_eq!(talk("occupation"), [1, 2, 4, 5, 6, 7, 9]);
        assert_eq!(talk("party"), [0u8; 0]);
        assert_eq!(talk("quest"), [1]);
        assert_eq!(talk("alchemy"), [1, 2]);
    }

    #[test]
    fn an_answer_is_the_failure_the_original_sends() {
        let filter = Filter::default();
        let wire = |opcode| match filter.answer(opcode) {
            Some(Answer::Packet(packet)) => {
                let (opcode, body) = packet.clone().into_serialize();
                Some((opcode, body.to_vec()))
            }
            _ => None,
        };
        assert_eq!(wire(0x7034), Some((0xB034, vec![2, 0x1D, 0x18])));
        assert_eq!(wire(0x7045), Some((0xB045, vec![2, 0x06, 0x60])));
        assert_eq!(wire(0x7046), Some((0xB046, vec![2, 0x0B, 0x1C])));
        assert!(
            filter.answer(0x7021).is_none(),
            "a walk is refused in silence"
        );
    }

    /// 0x7158 is refused by no state, not even while the character leaves.
    #[test]
    fn a_request_that_passes_is_never_refused() {
        let filter = Filter::default();
        assert!(filter.refuses("logout", 5, 0x7025));
        assert!(!filter.refuses("logout", 5, 0x7158));
    }
}
