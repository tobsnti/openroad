//! The regions of the map (`refregion.txt`), the places of it that the server puts something at
//! (`eventzonedata.txt`), and which world they are in (`gameworlddata.txt`,
//! `gameworldconfigdata.txt`). A fortress is such a world: its gates, towers and heart stand at
//! such places. So is each arena of the Battle Arena.
//!
//! Idea: no row names the fortress of a place. A place names its world, the world its group, and
//! a setting of the group the fortress, all by code names.

use crate::npcpos::region as unsigned;
use crate::{Row, Table};

/// One row of `refregion.txt`: a region of the map, with what the server knows of it
/// [F OpenVSRO, e404152d5].
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["refregion.txt"], columns = 21)]
pub struct Region {
    /// Signed in the file, as in `npcpos.txt`.
    #[row(with = unsigned)]
    pub id: u16,
    /// The land that it is of, `CHINA`, or in a fortress its area, `FORT_JA_AREA`.
    #[row(skip = 2)]
    pub land: String,
    /// Whether characters may fight each other there. In a town they may not.
    #[row(skip = 1)]
    pub battlefield: bool,
    /// Its climate, by the id of a [`crate::climate::RefClimate`].
    pub climate: u32,
}

/// One row of `eventzonedata.txt`.
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["eventzonedata.txt"], columns = 14, service)]
pub struct EventZone {
    /// The number by which the clients are told of the place.
    #[row(key)]
    pub id: u32,
    /// `STRUCTURE_POS_JA_GATE_01`. The object of the map with this name is where it is.
    pub name: String,
    /// What it is for: `GATE`, `GUARD_TOWER`, `BARRICADE` and so on.
    pub kind: String,
    /// What stands there at first, by its code name.
    #[row(skip = 5)]
    pub object: String,
    /// The world, `INS_FORT_JA`.
    pub world: String,
}

/// One row of `siegestructupgradedata.txt`.
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["siegestructupgradedata.txt"], columns = 7, service)]
pub struct StructureUpgrade {
    /// The structure, by its code name.
    pub object: String,
    /// What it is at first, and again when another guild has taken the fortress.
    pub first: String,
    /// What it can become when a player builds it up, `xxx` for nothing. Only the towers of the
    /// first step have more than one to choose from.
    pub next: [String; 4],
}

/// One row of `gameworlddata.txt`.
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["gameworlddata.txt"], columns = 7)]
pub struct GameWorld {
    /// `INS_FORT_JA`.
    #[row(skip = 1)]
    pub codename: String,
    /// `GROUP_FORTRESS_JANGAN`: the settings that it has.
    #[row(skip = 3)]
    pub group: String,
}

/// One row of `gameworldconfigdata.txt`: a setting of a group of worlds.
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["gameworldconfigdata.txt"], columns = 5)]
pub struct WorldSetting {
    pub group: String,
    /// `REF_SIEGE_FORTRESS`, `BATTLE_ARENA_REWARD_WIN` and others.
    pub key: String,
    #[row(skip = 1)]
    pub value: String,
}

/// `_RefGame_World`, a table of the vSRO server's shard database: `gameworlddata.txt` with how
/// many copies there are of a world, and how long. What the server does with a column is
/// [F OpenVSRO, e404152d5].
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["refgame_world.tsv"], columns = 11)]
pub struct RefGameWorld {
    #[row(key)]
    pub id: u16,
    pub codename: String,
    /// 0: it has one copy, which is always there. 1: copies come and go.
    pub kind: u8,
    /// The most copies at a time.
    pub copies: u16,
    /// The most characters in a copy; 0 for a world that all share.
    pub players: u16,
    /// How long a copy is there, and how long one that nobody is in, in milliseconds. Both
    /// are 0 for 41 of the 81 worlds of kind 1: who opens a copy of them says it.
    #[row(skip = 3)]
    pub lasts: u32,
    pub lasts_empty: u32,
    /// `GROUP_GOD_TOGUI_35_50_LEVEL_1`: the settings that it has.
    pub group: String,
}

/// `_RefInstance_World_Start_Pos`, from there too: where characters come into a world.
#[derive(Debug, Clone, Copy, PartialEq, Row)]
#[row(files = ["refinstance_world_start_pos.tsv"], columns = 6)]
pub struct RefStartPos {
    pub world: u16,
    /// Signed in the file, as in `npcpos.txt`.
    #[row(with = unsigned)]
    pub region: u16,
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// `_RefGameWorldNPC`, from there too: where something comes up in a world. In the group
/// `INS_DEFAULT` it is a place for the helpers of Haroeris or Seth, as seen from who calls them;
/// in the world of an arena it is a monster or a flagpole there [F OpenVSRO, e404152d5].
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["refgameworldnpc.tsv"], columns = 17)]
pub struct RefGameWorldNpc {
    /// `INS_ARENA_SCORE_8`: the world, or the group.
    #[row(skip = 1)]
    pub group: String,
    /// `MOB_WC_DEVILBUG`.
    pub name: String,
    #[row(with = unsigned)]
    pub region: u16,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// Those of its ten columns without a name in which anything stands. Of helpers the first
    /// is how far around the place they come up. Of the monsters of an arena they are the
    /// levels it has them for, 1 the lowest and 6 the highest, what a team gets for killing
    /// one, how many there are, how many seconds after its death the next one comes, the rarity
    /// and how far around the place they come up.
    pub params: [u32; 6],
}

/// `_RefGameWorldBindGameWorldGroup`, from there too: which worlds belong together. Who was in
/// a copy of one is kept out of all their other copies for a while.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Row)]
#[row(files = ["refgameworldbindgameworldgroup.tsv"], columns = 4, service)]
pub struct RefWorldGroup {
    #[row(skip = 1)]
    pub world: u16,
    pub group: u16,
}

/// One row of `groupworld_config_forclient.txt`: a setting of such worlds.
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["groupworld_config_forclient.txt"], columns = 3)]
pub struct WorldGroupSetting {
    pub group: u16,
    /// `TIMEDJOB_COOL_TIME_FORCLIENT`, for how many minutes, and others.
    pub key: String,
    pub value: String,
}

/// The fortress that the world `world` is, by the code name of `siegefortress.txt`.
pub fn fortress_of_world<'a>(
    worlds: &'a Table<GameWorld>,
    settings: &'a Table<WorldSetting>,
    world: &str,
) -> Option<&'a str> {
    let world = worlds.rows().iter().find(|row| row.codename == world)?;
    fortress_of_group(settings, &world.group)
}

/// The areas in which the fortresses lie, by the [`Region::land`] of their regions, each with the
/// code name of its fortress.
pub fn fortress_areas(settings: &Table<WorldSetting>) -> impl Iterator<Item = (&str, &str)> {
    let areas = settings.rows().iter();
    let areas = areas.filter(|row| row.key == "REF_REGION_BIND_ASSOC_SERVER");
    areas.filter_map(|area| {
        let fortress = fortress_of_group(settings, &area.group)?;
        Some((area.value.as_str(), fortress))
    })
}

fn fortress_of_group<'a>(settings: &'a Table<WorldSetting>, group: &str) -> Option<&'a str> {
    setting(settings, group, "REF_SIEGE_FORTRESS")
}

/// What the setting `key` of the group `group` of worlds is.
pub fn setting<'a>(settings: &'a Table<WorldSetting>, group: &str, key: &str) -> Option<&'a str> {
    let mut settings = settings.rows().iter();
    let setting = settings.find(|row| row.group == group && row.key == key)?;
    Some(&setting.value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nest::test::numbered;

    #[test]
    fn a_place_for_helpers_reads_its_own_columns() {
        let place = RefGameWorldNpc {
            group: "1".to_owned(),
            name: "2".to_owned(),
            region: 3,
            x: 4.0,
            y: 5.0,
            z: 6.0,
            params: [7, 8, 9, 10, 11, 12],
        };
        assert_eq!(numbered::<RefGameWorldNpc>(None).rows(), [place]);
    }

    /// The first columns of two rows of the user's table: a dungeon, and Jangan.
    #[test]
    fn a_region_knows_its_land() {
        let rows = "-32767\t0\t0\tWest_China\t?\t1\t1005\t-1\r\n\
                    25000\t168\t97\tCHINA\tTown_Jangan\t0\t1001\t-1\r\n";
        let region = |id, land: &str, battlefield, climate| Region {
            id,
            land: land.to_owned(),
            battlefield,
            climate,
        };
        assert_eq!(
            Table::<Region>::parse(rows).unwrap().rows(),
            [
                region(0x8001, "West_China", true, 1005),
                region(25000, "CHINA", false, 1001)
            ]
        );
    }

    /// Transcribed from the user's tables: a gate of the fortress Jangan and what leads to it.
    #[test]
    fn a_place_leads_to_its_fortress() {
        let zones = "1\t88\tSTRUCTURE_POS_JA_GATE_01\tGATE\t3\t0\t0\t0\t0\t\
                     STRUCTURE_BIG_GATE_JA_01\tINS_FORT_JA\txxx\txxx\txxx\n";
        let worlds = "1\tINS_DEFAULT\t0\t1\t0\txxx\t\n\
                      2\tINS_FORT_JA\t0\t1\t300\tGROUP_FORTRESS_JANGAN\t\n";
        let settings =
            "GROUP_FORTRESS_JANGAN\tREF_REGION_BIND_ASSOC_SERVER\tSTRING\tFORT_JA_AREA\t\n\
                        GROUP_FORTRESS_JANGAN\tREF_SIEGE_FORTRESS\tSTRING\tFORTRESS_JANGAN\t\n";
        let zones = Table::<EventZone>::parse(zones).unwrap();
        let worlds = Table::parse(worlds).unwrap();
        let settings = Table::parse(settings).unwrap();
        let gate = zones.get(88).expect("the place 88");
        assert_eq!(gate.kind, "GATE");
        assert_eq!(gate.object, "STRUCTURE_BIG_GATE_JA_01");
        let fortress = |world| fortress_of_world(&worlds, &settings, world);
        assert_eq!(fortress(&gate.world), Some("FORTRESS_JANGAN"));
        assert_eq!(fortress("INS_DEFAULT"), None);
        let areas: Vec<_> = fortress_areas(&settings).collect();
        assert_eq!(areas, [("FORT_JA_AREA", "FORTRESS_JANGAN")]);
    }
}
