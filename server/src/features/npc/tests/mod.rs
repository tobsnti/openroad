mod gate;
mod repair;
mod selling;
mod shop;
mod storage;
mod talk;
mod teleporter;
mod trade;

use crate::features::testing::{self, npc};
use crate::placed::{Gate, Opened};
use crate::refdata::RefData;
use crate::registrar::Passage;
use crate::store::Position;
use crate::world::World;

/// Fortress Jangan (`siegefortress.txt:1`).
const FORTRESS: &str = "1\t1\tFORTRESS_JANGAN\t?\tSN_FORTRESS_JANGAN\tGATE_CH\t0\t300\t30\t25\t63\t1000000\tetc\\fort_jangan.ddj\tNPC_CH_FORTRESS_OFFICIAL";

/// `INS_QUEST_TELEPORT`, which stands nowhere until a character opens one.
const OPENED_GATE: u32 = 19556;

/// The characterdata row of an NPC model with its code name and its fortress
/// (column 55).
fn npc_row(id: u32, name: &str, fortress: &str) -> String {
    let row = testing::npc_row(id, name);
    let mut row: Vec<&str> = row.split('\t').collect();
    row[55] = fortress;
    row.join("\t")
}

/// Gives the NPC of this code name a store without goods.
fn open_store(refdata: &mut RefData, npc: &str) {
    let group = format!("1\t15\t1\tGROUP\t{npc}");
    let stores = "1\t15\tGROUP\tSTORE";
    let (pages, tabs) = ("1\t15\tSTORE\tPAGE", "1\t15\t1\tTAB\tPAGE\tSN_TAB");
    let tables = [&group, stores, pages, tabs, "", "", ""];
    refdata.add_shops(tables).unwrap();
}

/// A `teleportbuilding.txt` row with its place (cols 41, 43-45) and fortress
/// (col 55), as the user's data has them for 2094 and 2095.
fn building(owner: u32, codename: &str, place: [&str; 4], fortress: &str) -> String {
    let owner = owner.to_string();
    let mut row = vec!["0"; 58];
    (row[0], row[1], row[2], row[5]) = ("1", &owner, codename, "SN_GATE");
    (row[41], row[43], row[44], row[45]) = (place[0], place[1], place[2], place[3]);
    row[55] = fortress;
    row.join("\t")
}

/// A gate at `at` that the character `by` opened with a Dimension Hole; it leads to `to`.
fn opened_gate(world: &mut World, by: &str, at: Position, to: Position) -> u32 {
    world.add_gate(Gate {
        ref_id: OPENED_GATE,
        position: at,
        opened: Some(Opened {
            by: by.into(),
            item: 35883,
            unknown: 1,
            to,
        }),
    })
}

/// Where the gate that a module put up leads, in these tests: the Chinese ferry's place, and
/// a place in the Forgotten World.
const WAYS: [Position; 2] = [
    Position::at(24993, 400.0, 72.0, 1700.0),
    Position::at(32484, 1063.5, -693.9, 1125.0),
];

/// The module of these tests: it puts up the gate that has the model of [`OPENED_GATE`] and no
/// opener, and a character below level 30 may not go through it.
fn made(world: &World, uid: u32, gate: u32) -> Option<Passage> {
    let ours = world.gate(gate)?;
    let ours = ours.ref_id == OPENED_GATE && ours.opened.is_none();
    let level = world.player(uid)?.character.level;
    ours.then(|| Passage {
        ways: WAYS.to_vec(),
        barred: (level < 30).then_some(0x1C2F),
    })
}

/// Such a gate at `at`.
fn made_gate(world: &mut World, at: Position) -> u32 {
    let (ref_id, opened) = (OPENED_GATE, None);
    world.add_gate(Gate {
        ref_id,
        position: at,
        opened,
    })
}
