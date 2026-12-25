//! `npcpos.txt`: where the data puts its NPCs, one row each — `ref_obj_id`,
//! region, x, y, z — with no header and no service column.
//!
//! Dungeon ids are stored signed: bit 15 is the dungeon flag, so `0x8004`
//! appears as `-32764`. A row reads the region as `i16` and keeps the `u16`
//! id, the convention of `packets::region`.

use crate::Row;

/// One authored NPC spawn point.
#[derive(Debug, Clone, Copy, PartialEq, Row)]
#[row(files = ["npcpos.txt"], columns = 5)]
pub struct NpcPos {
    pub ref_id: i32,
    #[row(with = region)]
    pub region: u16,
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// A region id the file writes signed (bit 15 is the dungeon flag), as the
/// unsigned id.
pub(crate) fn region(raw: &str) -> Option<u16> {
    raw.trim().parse::<i16>().ok().map(i16::cast_unsigned)
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::Table;

    /// Literal rows from the player's `npcpos.txt` and one dungeon row with
    /// its negative region.
    #[test]
    fn reads_each_row_with_its_dungeon_region_as_the_unsigned_id() {
        let rows = "2003\t25000\t332.73001\t0.0\t1406.7\r\n\
                    2010\t25000\t1760.3199\t11.0\t480.22\r\n\
                    15004\t-32764\t100.0\t0.0\t200.0\r\n";
        let at = |ref_id, region, x, y, z| NpcPos {
            ref_id,
            region,
            x,
            y,
            z,
        };
        assert_eq!(
            Table::<NpcPos>::parse(rows).unwrap().rows(),
            [
                at(2003, 25000, 332.73001, 0.0, 1406.7),
                at(2010, 25000, 1760.3199, 11.0, 480.22),
                at(15004, 0x8004, 100.0, 0.0, 200.0),
            ]
        );
    }

    /// A short row is an error, not a row less: the file and line say where.
    #[test]
    fn a_line_that_is_not_a_row_is_an_error() {
        let error = Table::<NpcPos>::parse("\r\n2003\t25000\t332.7\t0.0\r\n").unwrap_err();
        assert_eq!(error.to_string(), "npcpos.txt:2: column 4 is missing");
        let error = Table::<NpcPos>::parse("x\t25000\t1\t2\t3").unwrap_err();
        assert_eq!(error.to_string(), "npcpos.txt:1: column 0 \"x\" is no i32");
    }
}
