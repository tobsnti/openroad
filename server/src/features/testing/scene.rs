//! What two or more clients send and are sent, as a script of frames.

use std::ops::Range;

use bytes::Bytes;

use super::{character, frames, row};
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

/// A stack of one potion, a blade, a rarer blade and a stack of 19 bolts, as
/// the two traders held them, and a trade good, which cannot be traded: their
/// refs, type ids, CanTrade and durability in the user's itemdata.
pub(crate) const POTION: u32 = 4;
pub(crate) const BLADE: u32 = 0x6B;
pub(crate) const RARE_BLADE: u32 = 0xFD4;
pub(crate) const BOLTS: u32 = 0x288F;
pub(crate) const TRADE_GOOD: u32 = 2147;
const ITEMS: [(u32, [&str; 4], &str, &str); 5] = [
    (POTION, ["3", "3", "1", "1"], "1", "0"),
    (BLADE, ["3", "1", "6", "3"], "1", "65"),
    (RARE_BLADE, ["3", "1", "6", "3"], "1", "79"),
    (BOLTS, ["3", "3", "4", "2"], "1", "0"),
    (TRADE_GOOD, ["3", "3", "8", "1"], "0", "0"),
];

pub(crate) fn itemdata() -> RefData {
    let rows = ITEMS.map(|(ref_id, [a, b, c, d], can_trade, durability)| {
        let id = ref_id.to_string();
        let type_ids = [(9, a), (10, b), (11, c), (12, d)];
        let rest = [
            (1, &*id),
            (13, "60000"),
            (16, can_trade),
            (63, durability),
            (64, durability),
        ];
        row(161, &[&type_ids[..], &rest[..]].concat())
    });
    let mut refdata = RefData::default();
    refdata.add_items(&rows.join("\n")).unwrap();
    refdata
}

pub(crate) fn item(slot: u8, ref_id: u32, count: u16) -> Item {
    Item::new(slot, ref_id, count)
}

/// A character with `gold` and what it `held`, and potions in the rest of the
/// slots `filled`.
pub(crate) fn with_bag(name: &str, gold: u64, filled: Range<u8>, held: &[Item]) -> Character {
    let own = |slot: &u8| held.iter().all(|item| item.slot != *slot);
    let filler = filled.filter(own).map(|slot| item(slot, POTION, 9));
    Character {
        gold,
        bag: filler.chain(held.iter().copied()).collect(),
        ..character(name, 969.0, 1419.0)
    }
}

/// A world and the characters in it. A script names them A, B, C and D.
pub(crate) struct Scene {
    pub world: World,
    pub who: Vec<(SessionId, u32)>,
}

impl Scene {
    /// Plays `script`: `A> 7082` is a frame from the client of A, and the `<`
    /// lines behind it are all that it makes the server send, for each client
    /// in this order. `{B}` stands for the unique id of B, and a line with
    /// neither mark goes on with the frame before it.
    pub fn play(&mut self, script: &str) {
        let script = script.trim().lines().map(str::trim);
        let mut lines: Vec<String> = Vec::new();
        for line in script.filter(|l| !l.is_empty()) {
            match lines.last_mut() {
                Some(frame) if !line.contains("> ") && !line.contains("< ") => frame.push_str(line),
                _ => lines.push(line.to_owned()),
            }
        }
        let mut lines = lines.iter().map(String::as_str);
        let mut line = lines.next();
        while let Some(request) = line {
            let (name, frame) = request.split_once("> ").expect("a request");
            let frame = self.bytes(frame);
            let (opcode, body) = frame.split_at(2);
            let opcode = u16::from_be_bytes([opcode[0], opcode[1]]);
            let session = self.who["ABCD".find(name).expect("a name")].0;
            self.world
                .receive(session, opcode, Bytes::copy_from_slice(body));
            let mut told = Vec::new();
            line = lines.next();
            while let Some(answer) = line.filter(|line| line.contains("< ")) {
                told.push(answer);
                line = lines.next();
            }
            self.told(&told.join("\n"), request);
        }
    }

    /// Checks that `told`, the `<` lines of a script, is all that the clients
    /// were sent since the last check.
    pub fn told(&mut self, told: &str, after: &str) {
        for (name, (session, _)) in "ABCD".chars().zip(self.who.clone()) {
            let own = format!("{name}< ");
            let own = told
                .lines()
                .filter_map(|line| line.trim().strip_prefix(&own));
            let expected: Vec<Vec<u8>> = own.map(|frame| self.bytes(frame)).collect();
            let sent = frames(&mut self.world, session).into_iter();
            let sent: Vec<Vec<u8>> = sent
                .map(|(opcode, body)| [&opcode.to_be_bytes()[..], &body].concat())
                .collect();
            assert_eq!(hex(&sent), hex(&expected), "{name} after `{after}`");
        }
    }

    /// The opcode, high byte first, and the body of a frame in a script.
    pub fn bytes(&self, frame: &str) -> Vec<u8> {
        let mut frame = frame.to_owned();
        for (name, (_, uid)) in "ABCD".chars().zip(&self.who) {
            let uid = hex(&[uid.to_le_bytes().to_vec()]).remove(0);
            frame = frame.replace(&format!("{{{name}}}"), &uid);
        }
        frame.retain(|c| !c.is_whitespace());
        let digits = (0..frame.len()).step_by(2);
        digits
            .map(|at| u8::from_str_radix(&frame[at..at + 2], 16).expect("hex"))
            .collect()
    }

    pub fn character(&self, at: usize) -> &Character {
        &self.world.player(self.who[at].1).unwrap().character
    }

    pub fn character_mut(&mut self, at: usize) -> &mut Character {
        let uid = self.who[at].1;
        &mut self.world.player_mut(uid).unwrap().character
    }

    /// Bag, by slot, and gold of everybody.
    pub fn held(&self) -> Vec<(Vec<Item>, u64)> {
        let held = |at| {
            let mut bag = self.character(at).bag.clone();
            bag.sort_by_key(|item| item.slot);
            (bag, self.character(at).gold)
        };
        (0..self.who.len()).map(held).collect()
    }
}

fn hex(frames: &[Vec<u8>]) -> Vec<String> {
    let hex = |frame: &Vec<u8>| frame.iter().map(|b| format!("{b:02x}")).collect();
    frames.iter().map(hex).collect()
}
