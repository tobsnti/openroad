//! `teleportbuilding.txt`: the gate buildings, keyed by their ref id. These
//! refs have no characterdata row, so a spawn record of one is told apart by
//! this table alone (the Jangan dimensional gate, ref 2094). The table also
//! places them.

use std::collections::HashMap;

use crate::teleport::Point;

#[derive(Debug, Clone, PartialEq)]
pub struct GateBuilding {
    /// `STORE_CH_GATE`-style codename — the npcchat/speech lookup key.
    pub codename: String,
    /// `SN_NPC_*_GATE` display key.
    pub name_key: String,
    /// Where the building stands (cols 41 and 43-45): the region as the
    /// client's u16 id, which the file writes signed (a dungeon's has bit 15
    /// set), and the point in it. `None` on a row without a region (0, as
    /// `INS_QUEST_TELEPORT`). The vSRO server put the Jangan gate exactly
    /// there (`packet_dump/0x3019.log`) [V capture, peer vSRO].
    pub place: Option<(u16, Point)>,
}

/// `service|ref id|codename|kr|xxx|name_strid|…`; rows of a disabled service
/// and rows too short to hold a name are skipped.
pub fn parse(content: &str) -> HashMap<i32, GateBuilding> {
    let mut buildings = HashMap::new();
    for line in content.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 6 || fields[0].trim_start_matches('\u{feff}') != "1" {
            continue;
        }
        if let Ok(owner) = fields[1].parse::<i32>() {
            let building = GateBuilding {
                codename: fields[2].to_string(),
                name_key: fields[5].to_string(),
                place: place(&fields),
            };
            buildings.insert(owner, building);
        }
    }
    buildings
}

fn place(fields: &[&str]) -> Option<(u16, Point)> {
    let number = |at: usize| fields.get(at)?.trim().parse::<f32>().ok();
    let region = fields
        .get(41)?
        .trim()
        .parse::<i16>()
        .ok()
        .filter(|r| *r != 0)?;
    let point = Point::new(number(43)?, number(44)?, number(45)?);
    Some((region.cast_unsigned(), point))
}

#[cfg(test)]
mod test {
    use super::*;

    /// A row with its place in cols 41 and 43-45, as the user's data has them.
    fn placed(owner: &str, codename: &str, place: [&str; 4]) -> String {
        let mut row = vec!["0"; 46];
        (row[0], row[1], row[2], row[5]) = ("1", owner, codename, "SN_GATE");
        (row[41], row[43], row[44], row[45]) = (place[0], place[1], place[2], place[3]);
        row.join("\t")
    }

    #[test]
    fn reads_a_gate_building_and_skips_a_disabled_row() {
        let rows = "1\t2094\tSTORE_CH_GATE\t????\txxx\tSN_NPC_CH_GATE\txxx\t0\n\
                    0\t2095\tSTORE_OFF\t????\txxx\tSN_OFF\txxx\t0\n";
        let gate = GateBuilding {
            codename: "STORE_CH_GATE".to_owned(),
            name_key: "SN_NPC_CH_GATE".to_owned(),
            place: None,
        };
        assert_eq!(parse(rows), HashMap::from([(2094, gate)]));
    }

    /// Jangan's gate (`teleportbuilding.txt:1`), a gate in a dungeon region
    /// written signed (`STORE_TQ_SNAKEGATE`) and one without a region.
    #[test]
    fn a_gate_building_stands_in_its_region() {
        let rows = [
            placed("2094", "STORE_CH_GATE", ["25000", "1254", "-6", "1374"]),
            placed(
                "22896",
                "STORE_TQ_SNAKEGATE",
                ["-32764", "-655", "7", "-172"],
            ),
            placed("19556", "INS_QUEST_TELEPORT", ["0", "0", "0", "0"]),
        ];
        let buildings = parse(&rows.join("\n"));
        let place = |owner| buildings[&owner].place;
        assert_eq!(place(2094), Some((25000, Point::new(1254.0, -6.0, 1374.0))));
        assert_eq!(
            place(22896),
            Some((0x8004, Point::new(-655.0, 7.0, -172.0)))
        );
        assert_eq!(place(19556), None);
    }
}
