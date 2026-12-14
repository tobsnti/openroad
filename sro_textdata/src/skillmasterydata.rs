//! `skillmasterydata.txt`: one row per mastery, its id first. Columns 8 to 10
//! are the weapon types (TypeID4) the mastery is for, 0 for none. In the
//! user's file 257 is for 2 and 3 (sword, blade), 258 for 4 and 5 (spear,
//! glaive) and 259 for 6 (bow); the force masteries are for none
//! (`skillmasterydata.txt:10-16`). The caller hands over the file already
//! decoded from UTF-16.

use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct MasteryData {
    /// mastery id → the weapon types it is for.
    pub weapon_types: HashMap<u32, Vec<u32>>,
}

impl MasteryData {
    /// The rows of the file; a line that does not read as one, such as the
    /// header, is skipped.
    pub fn parse(content: &str) -> Self {
        let mut data = MasteryData::default();
        for line in content.lines() {
            let fields: Vec<&str> = line.split('\t').collect();
            let Some(types) = fields.get(8..11) else {
                continue;
            };
            let Ok(id) = fields[0].trim_start_matches('\u{feff}').parse::<u32>() else {
                continue;
            };
            let types = types.iter().filter_map(|t| t.parse::<u32>().ok());
            data.weapon_types
                .insert(id, types.filter(|&t| t != 0).collect());
        }
        data
    }

    /// The masteries for weapons of `weapon_type` (TypeID4).
    pub fn masteries_for(&self, weapon_type: u32) -> impl Iterator<Item = u32> + '_ {
        self.weapon_types
            .iter()
            .filter(move |(_, types)| types.contains(&weapon_type))
            .map(|(&id, _)| id)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// The ids and weapon types of the user's rows for 257, 259, 275 and 513,
    /// the other columns left out, behind the first line of the header.
    #[test]
    fn reads_the_weapon_types_of_each_mastery() {
        let rows = "//Mastery ID\tMastery Name\r\n\
                    257\tx\tx\t9\tx\tx\t0\t0\t2\t3\t0\tx\tx\r\n\
                    259\tx\tx\t9\tx\tx\t0\t0\t6\t0\t0\tx\tx\r\n\
                    275\tx\tx\t8\tx\tx\t1\t1\t0\t0\t0\tx\tx\r\n\
                    513\tx\tx\t8\tx\tx\t0\t0\t7\t8\t9\tx\tx\r\n";
        let data = MasteryData::parse(rows);
        let of = |t| data.masteries_for(t).collect::<Vec<_>>();
        assert_eq!(
            (of(2), of(3), of(6), of(9), of(5)),
            (vec![257], vec![257], vec![259], vec![513], vec![])
        );
        assert_eq!(data.weapon_types.get(&275), Some(&vec![]));
        assert_eq!(data.weapon_types.len(), 4);
    }
}
