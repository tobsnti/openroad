use sro_textdata::Row;

#[derive(Row)]
#[row(files = ["npcpos.txt"], columns = 5)]
struct NpcPos {
    ref_id: i32,
    region: Vec<u8>,
}

fn main() {}
