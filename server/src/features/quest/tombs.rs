//! Which of the Pharaoh's tombs a character may go into.
//!
//! Idea: the tombs stand in a row, each harder than the one before, so one number says it all:
//! how many of them are open to the character. The gate tells it to the client, which greys the
//! other lines out [F OpenVSRO, e404152d5]. The original leaves it at that and takes whoever asks
//! into any tomb. **Ours**: the same number turns down the way into a tomb that is not open.

use sro_textdata::teleport::TeleportInfo;

use super::journal;
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.greeting(greeting);
    r.bars_gate(barred);
}

/// The gate to the tombs, and the points that it leads to, in the order of its lines.
const GATE: &str = "STORE_TOMB_GATE_IN";
const TOMBS: [&str; 3] = [
    "GATE_TOMB_GATE_OUT_1",
    "GATE_TOMB_GATE_OUT_2",
    "GATE_TOMB_GATE_OUT_3",
];

/// From which level on the first tomb is open, and who finished which quest has the first two or
/// all three open, whatever its level [F OpenVSRO, e404152d5].
const FIRST_LEVEL: u8 = 100;
const FOR_TWO: &str = "QNO_SD_MA_021";
const FOR_ALL: &str = "QNO_SD_HW_008";

/// The refusal of a way that a teleporter does not have.
const NO_WAY: u16 = 2;

/// How many of the tombs are open to the character `uid`.
fn open(world: &World, uid: u32) -> u8 {
    let did = |quest| journal::times(world, uid, quest).is_some_and(|times| times > 0);
    if did(FOR_ALL) {
        3
    } else if did(FOR_TWO) {
        2
    } else {
        let player = world.player(uid);
        u8::from(player.is_some_and(|player| player.character.level >= FIRST_LEVEL))
    }
}

/// What the gate tells the character `uid` that selects it.
fn greeting(world: &World, uid: u32, gate: u32) -> Vec<u8> {
    let table = world.refdata().teleports();
    match world.gate(gate).and_then(|gate| gate.code_name(table)) {
        Some(GATE) => vec![open(world, uid)],
        _ => Vec::new(),
    }
}

/// Why the character `uid` may not go to the point `to`, if that is in a tomb.
fn barred(world: &World, uid: u32, to: &TeleportInfo) -> Option<u16> {
    let tomb = TOMBS.iter().position(|tomb| *tomb == to.codename)?;
    (tomb >= usize::from(open(world, uid))).then_some(NO_WAY)
}
