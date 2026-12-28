mod gate;
mod repair;
mod selling;
mod shop;
mod storage;
mod talk;
mod teleporter;
mod trade;

use crate::features::testing::{self, npc};
use crate::refdata::RefData;

/// Fortress Jangan (`siegefortress.txt:1`).
const FORTRESS: &str = "1\t1\tFORTRESS_JANGAN\t?\tSN_FORTRESS_JANGAN\tGATE_CH\t0\t300\t30\t25\t63\t1000000\tetc\\fort_jangan.ddj\tNPC_CH_FORTRESS_OFFICIAL";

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
