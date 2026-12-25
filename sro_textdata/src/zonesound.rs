//! The cells of `regioninfo.txt` and `effectenvsnd.txt`. Both are block
//! files, not tables: a header line (`#TOWN <name>`, `<1> <name>`) opens a
//! block and the lines after it belong to it, so what a line means depends on
//! its first cells. The rows carry the trimmed cells, a missing one empty;
//! the client's `zonesound` module reads the blocks.

use crate::Row;

#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["regioninfo.txt"], columns = 7)]
pub struct RegionInfoRow {
    pub cells: [Option<String>; 7],
}

#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["effectenvsnd.txt"], columns = 6)]
pub struct EnvSoundRow {
    pub cells: [Option<String>; 6],
}

impl RegionInfoRow {
    pub fn cells(&self) -> [&str; 7] {
        self.cells.each_ref().map(trimmed)
    }
}

impl EnvSoundRow {
    pub fn cells(&self) -> [&str; 6] {
        self.cells.each_ref().map(trimmed)
    }
}

fn trimmed(cell: &Option<String>) -> &str {
    cell.as_deref().map_or("", str::trim)
}
