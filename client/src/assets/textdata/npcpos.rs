//! Where the data puts the NPCs and the monsters (`npcpos.txt`, rows read by
//! `sro_textdata::npcpos`), for one that is too far away to be in view.

use std::collections::HashMap;

use bevy::math::Vec3;
use sro_textdata::npcpos::NpcPos;
use sro_textdata::{LoadError, Table};

/// The region and the place in it, by ref id. Who has several rows is where the
/// first one says [F OpenVSRO, e404152d5].
#[derive(Debug, Clone, Default)]
pub struct NpcPositions(HashMap<i32, (u16, Vec3)>);

impl NpcPositions {
    /// Index the file content (already decoded from UTF-16) by ref id.
    pub fn parse(content: &str) -> Result<Self, LoadError> {
        let mut places = HashMap::new();
        for row in Table::<NpcPos>::parse(content)?.into_rows() {
            let place = (row.region, Vec3::new(row.x, row.y, row.z));
            places.entry(row.ref_id).or_insert(place);
        }
        Ok(Self(places))
    }

    pub fn get(&self, ref_id: i32) -> Option<(u16, Vec3)> {
        self.0.get(&ref_id).copied()
    }

    /// How many NPCs and monsters have a place, for the load log.
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn an_npc_is_where_its_first_row_says() {
        let rows = "2003\t25000\t332.5\t0.0\t1406.5\r\n\
                    15004\t-32764\t100.0\t4.0\t200.0\r\n\
                    2003\t25001\t1.0\t0.0\t2.0\r\n";
        let positions = NpcPositions::parse(rows).unwrap();
        assert_eq!(positions.len(), 2);
        let smith = (25000, Vec3::new(332.5, 0.0, 1406.5));
        assert_eq!(positions.get(2003), Some(smith));
        let in_a_dungeon = (0x8004, Vec3::new(100.0, 4.0, 200.0));
        assert_eq!(positions.get(15004), Some(in_a_dungeon));
        assert_eq!(positions.get(1), None);
    }
}
