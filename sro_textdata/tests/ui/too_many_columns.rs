use sro_textdata::Row;

#[derive(Row)]
#[row(files = ["npcpos.txt"], columns = 5, service)]
struct NpcPos {
    ref_id: i32,
    #[row(skip = 1)]
    xyz: [f32; 3],
}

fn main() {}
