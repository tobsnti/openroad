//! The places of the map that the server puts something at (`eventzonedata.txt`), and which world
//! they are in (`gameworlddata.txt`, `gameworldconfigdata.txt`). A fortress is such a world: its
//! gates, towers and heart stand at such places. So is each arena of the Battle Arena.
//!
//! Idea: no row names the fortress of a place. A place names its world, the world its group, and
//! a setting of the group the fortress, all by code names.

use crate::npcpos::region as unsigned;
use crate::{Row, Table};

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

/// `_RefGameWorldNPC`, from there too: the monsters and the flagpoles of the Battle Arena,
/// and where the unique monsters of two tombs call theirs. Its last ten columns have no names;
/// what the arena reads in them is [F OpenVSRO, e404152d5].
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["refgameworldnpc.tsv"], columns = 17)]
pub struct RefWorldNpc {
    /// `INS_ARENA_SCORE_8`.
    #[row(skip = 1)]
    pub world: String,
    /// `MOB_WC_DEVILBUG`.
    pub codename: String,
    #[row(with = unsigned)]
    pub region: u16,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// The levels it is there for, 1 the lowest and 6 the highest.
    pub levels: u8,
    /// What a team gets for killing one.
    pub points: u32,
    pub count: u32,
    /// How many seconds after its death the next one comes.
    pub delay: u32,
    /// 0 an ordinary one, 1 a champion, 4 a giant, 7 an elite one.
    pub rarity: u8,
    pub radius: f32,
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

/// The areas of `refregion.txt` in which the fortresses lie, each with the code name of its
/// fortress.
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
