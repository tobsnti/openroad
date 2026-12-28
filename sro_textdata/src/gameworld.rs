//! The places of the map that the server puts something at (`eventzonedata.txt`), and which world
//! they are in (`gameworlddata.txt`, `gameworldconfigdata.txt`). A fortress is such a world: its
//! gates, towers and heart stand at such places. So is each arena of the Battle Arena.
//!
//! Idea: no row names the fortress of a place. A place names its world, the world its group, and
//! a setting of the group the fortress, all by code names.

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
    /// The number by which the clients are told of it.
    #[row(key)]
    pub id: u32,
    /// `INS_FORT_JA`.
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
        assert_eq!(
            worlds.get(2).map(|row| row.codename.as_str()),
            Some("INS_FORT_JA")
        );
        let areas: Vec<_> = fortress_areas(&settings).collect();
        assert_eq!(areas, [("FORT_JA_AREA", "FORTRESS_JANGAN")]);
    }
}
