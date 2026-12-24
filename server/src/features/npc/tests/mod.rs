mod gate;
mod repair;
mod scroll;
mod selling;
mod shop;
mod storage;
mod talk;
mod teleport;
mod teleporter;

use crate::features::testing::model_row;
use crate::world::World;

/// Fortress Jangan (`siegefortress.txt:1`).
const FORTRESS: &str = "1\t1\tFORTRESS_JANGAN\t?\tSN_FORTRESS_JANGAN\tGATE_CH\t0\t300\t30\t25\t63\t1000000\tetc\\fort_jangan.ddj\tNPC_CH_FORTRESS_OFFICIAL";

/// The characterdata row of an NPC model with its code name and its fortress
/// (column 55).
fn npc_row(id: u32, name: &str, fortress: &str) -> String {
    let row = model_row(id, [1, 2, 2], [0, 0]);
    let mut row: Vec<&str> = row.split('\t').collect();
    (row[2], row[55]) = (name, fortress);
    row.join("\t")
}

/// The unique id of the NPC of model `ref_id`.
fn npc(world: &World, ref_id: u32) -> u32 {
    world.npcs().find(|(_, n)| n.ref_id == ref_id).unwrap().0
}
