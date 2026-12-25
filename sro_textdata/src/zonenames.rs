//! Area names from `textzonename.txt`: maps a region id (the decimal `u16`
//! whose high byte is the region z and low byte the region x, e.g. 25000 =
//! 0x61A8 = region 168x97 "Jangan") to its localized display name. Read as
//! [`TextRow`]s.

use std::collections::HashMap;

use crate::text::TextRow;
use crate::{LoadError, Table};

#[derive(Debug, Clone, Default)]
pub struct ZoneNames(pub HashMap<u16, String>);

impl ZoneNames {
    /// The live rows keyed by a region id. Dungeon ids are negative (the
    /// high bit set), hence the wrapping `i32` -> `u16` cast. Rows keyed by
    /// an area name (`DH_A01_F01_ENTROOM`, 616 in the v1.188 data) name no
    /// region.
    pub fn parse(content: &str) -> Result<Self, LoadError> {
        let rows = Table::<TextRow>::parse(content)?;
        let map = rows
            .rows()
            .iter()
            .filter_map(TextRow::entry)
            .filter_map(|(key, name)| Some((key.parse::<i32>().ok()? as u16, name.to_owned())))
            .collect();
        Ok(ZoneNames(map))
    }

    /// Display name for a region id, if the data names it.
    pub fn name(&self, region: u16) -> Option<&str> {
        self.0.get(&region).map(String::as_str)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn parses_region_rows() {
        let content = "1\t25000\t\t\t\t\t\t\t\tJangan\r\n0\t25001\t\t\t\t\t\t\t\tDisabled\r\n1\t-32767\t\t\t\t\t\t\t\tDungeon\r\n1\tDH_A01_F01_ENTROOM\t\t\t\t\t\t\t\tEntrance\r\n";
        let names = ZoneNames::parse(content).unwrap();
        assert_eq!(names.name(25000), Some("Jangan"));
        // service 0 rows are skipped
        assert_eq!(names.name(25001), None);
        // negative (dungeon) ids wrap into the u16 region id space
        assert_eq!(names.name((-32767i32) as u16), Some("Dungeon"));
        assert_eq!(names.0.len(), 2);
    }
}
