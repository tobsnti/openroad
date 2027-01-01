//! `teleportbuilding.txt`: the gate buildings, keyed by their ref id. These
//! refs have no characterdata row, so a spawn record of one is told apart by
//! this table alone (the Jangan dimensional gate, ref 2094). Its rows have the
//! common columns of characterdata's (type ids 4/1/1 in cols 9-11), and they
//! place the buildings.

use std::collections::HashMap;

use crate::teleport::Point;
use crate::{LoadError, Row, Table};

#[derive(Debug, Clone, PartialEq)]
pub struct GateBuilding {
    /// `STORE_CH_GATE`-style codename — the npcchat/speech lookup key.
    pub codename: String,
    /// `SN_NPC_*_GATE` display key.
    pub name_key: String,
    /// The fourth type id (col 12): 2 for the one gate in a fortress by which its holder comes
    /// back into it in the war [F OpenVSRO, e404152d5].
    pub kind: u8,
    /// Where the building stands (cols 41 and 43-45): the region as the
    /// client's u16 id, which the file writes signed (a dungeon's has bit 15
    /// set), and the point in it. `None` on a row without a region (0, as
    /// `INS_QUEST_TELEPORT`). The vSRO server put the Jangan gate exactly
    /// there (`packet_dump/0x3019.log`) [V capture, peer vSRO].
    pub place: Option<(u16, Point)>,
    /// How high it is above its place and how far it reaches to each side (cols 49 and 50).
    pub height: f32,
    pub radius: f32,
    /// The asset it is drawn with (col 52), of the few that do not stand on the map
    /// [F OpenVSRO, e404152d5].
    pub model: Option<String>,
    /// The fortress the building belongs to (col 55, `AssocFile1_128`, as on
    /// a characterdata row): `FORTRESS_JANGAN` on the Jangan gate, `None` for
    /// `xxx`. The original client reads two bytes more when a building of a
    /// fortress listed in `siegefortress.txt` is selected [V original handler],
    /// and the vSRO server sent them for the Jangan gate [V capture, peer vSRO].
    pub fortress: Option<String>,
}

impl GateBuilding {
    /// Whether it is no gate, but what every door in a world is sent as. It is the one row of
    /// TypeID 4/2.
    pub fn is_door(&self) -> bool {
        self.codename == "STORE_EVENTZONE_DEFAULT"
    }
}

/// One row of `teleportbuilding.txt` as the file has it; the table hands
/// out [`GateBuilding`]s, which put the place columns together.
#[derive(Debug, Clone, Row)]
#[row(files = ["teleportbuilding.txt"], columns = 58, service)]
pub struct GateBuildingRow {
    #[row(key)]
    owner: u32,
    codename: String,
    #[row(skip = 2)]
    name_key: String,
    #[row(skip = 6)]
    kind: u8,
    /// Signed in the file: a dungeon region has bit 15 set.
    #[row(skip = 28)]
    region: Option<i16>,
    #[row(skip = 1)]
    x: Option<f32>,
    y: Option<f32>,
    z: Option<f32>,
    #[row(skip = 3)]
    height: Option<f32>,
    radius: Option<f32>,
    #[row(skip = 1)]
    model: Option<String>,
    #[row(skip = 2)]
    fortress: Option<String>,
}

/// The buildings by their ref id.
pub fn buildings(table: Table<GateBuildingRow>) -> HashMap<i32, GateBuilding> {
    table
        .into_rows()
        .into_iter()
        .map(|row| {
            let place = match (row.region, row.x, row.y, row.z) {
                (Some(region), Some(x), Some(y), Some(z)) if region != 0 => {
                    Some((region.cast_unsigned(), Point::new(x, y, z)))
                }
                _ => None,
            };
            let named = |text: Option<String>| {
                let text = text.map(|text| text.trim().to_owned());
                text.filter(|text| text != "xxx")
            };
            let building = GateBuilding {
                codename: row.codename,
                name_key: row.name_key,
                kind: row.kind,
                place,
                height: row.height.unwrap_or_default(),
                radius: row.radius.unwrap_or_default(),
                model: named(row.model)
                    .map(|path| format!("data://res/{}", path.replace('\\', "/"))),
                fortress: named(row.fortress),
            };
            (row.owner as i32, building)
        })
        .collect()
}

/// `service|ref id|codename|kr|xxx|name_strid|…`; rows of a disabled
/// service are no rows.
pub fn parse(content: &str) -> Result<HashMap<i32, GateBuilding>, LoadError> {
    Table::parse(content).map(buildings)
}

#[cfg(test)]
mod test {
    use super::*;

    /// A row with its place in cols 41 and 43-45, the size of Jangan's gate in cols 49 and 50, its
    /// model in col 52 and its fortress in col 55, as the user's data has them.
    fn placed(
        owner: &str,
        codename: &str,
        place: [&str; 4],
        [model, fortress]: [&str; 2],
    ) -> String {
        let mut row = vec!["0"; 56];
        (row[0], row[1], row[2], row[5]) = ("1", owner, codename, "SN_GATE");
        (row[41], row[43], row[44], row[45]) = (place[0], place[1], place[2], place[3]);
        (row[49], row[50]) = ("25", "10");
        (row[52], row[55]) = (model, fortress);
        row.join("\t")
    }

    #[test]
    fn reads_a_gate_building_and_skips_a_disabled_row() {
        let rows = "1\t2094\tSTORE_CH_GATE\t????\txxx\tSN_NPC_CH_GATE\txxx\t0\t4\t1\t0\t0\t0\n\
             0\t2095\tSTORE_OFF\t????\txxx\tSN_OFF\txxx\t0\t4\t1\t0\t0\t0\n";
        let gate = GateBuilding {
            codename: "STORE_CH_GATE".to_owned(),
            name_key: "SN_NPC_CH_GATE".to_owned(),
            kind: 0,
            place: None,
            height: 0.0,
            radius: 0.0,
            model: None,
            fortress: None,
        };
        assert_eq!(parse(rows).unwrap(), HashMap::from([(2094, gate)]));
    }

    /// Jangan's gate (`teleportbuilding.txt:1`), of fortress Jangan; a gate in
    /// a dungeon region written signed (`STORE_TQ_SNAKEGATE`); and one without
    /// a region.
    #[test]
    fn a_gate_building_stands_in_its_region() {
        let rows = [
            placed(
                "2094",
                "STORE_CH_GATE",
                ["25000", "1254", "-6", "1374"],
                ["xxx", "FORTRESS_JANGAN"],
            ),
            placed(
                "22896",
                "STORE_TQ_SNAKEGATE",
                ["-32764", "-655", "7", "-172"],
                ["xxx", "xxx"],
            ),
            placed(
                "19556",
                "INS_QUEST_TELEPORT",
                ["0", "0", "0", "0"],
                ["quest\\ins_quest_teleport.bsr", "xxx"],
            ),
        ];
        let buildings = parse(&rows.join("\n")).unwrap();
        let place = |owner| buildings[&owner].place;
        assert_eq!(place(2094), Some((25000, Point::new(1254.0, -6.0, 1374.0))));
        assert_eq!(
            place(22896),
            Some((0x8004, Point::new(-655.0, 7.0, -172.0)))
        );
        assert_eq!(place(19556), None);
        assert_eq!(
            (buildings[&2094].height, buildings[&2094].radius),
            (25.0, 10.0)
        );
        let fortress = |owner| buildings[&owner].fortress.clone();
        assert_eq!(fortress(2094).as_deref(), Some("FORTRESS_JANGAN"));
        assert_eq!(fortress(22896), None);
        let model = |owner| buildings[&owner].model.clone();
        assert_eq!(model(2094), None);
        let hole = "data://res/quest/ins_quest_teleport.bsr";
        assert_eq!(model(19556).as_deref(), Some(hole));
    }
}
