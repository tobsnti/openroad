//! The worlds of which there are copies: dungeons, arenas and the places of quests. Each
//! copy is a [`crate::layer::Layer`] of its own.
//!
//! What a world is like is in tables of a server's shard database, so there are no
//! copies without them (`docs/shard-export.md`). Its settings are in the client's
//! tables too. What each of them says is [F OpenVSRO, e404152d5].

use std::collections::HashMap;
use std::ops::RangeInclusive;

use sro_textdata::gameworld::{
    RefGameWorld, RefStartPos, RefWorldGroup, WorldGroupSetting, WorldSetting,
};
use sro_textdata::{LoadError, Table};

use crate::nest::Nest;
use crate::store::Position;

/// The regions of the shrines of Egypt, which are in copies of worlds, and of the hall in front of
/// them, which is in the world that all share [V PK2, gameworldconfigdata.txt].
pub(crate) const SHRINES: RangeInclusive<u16> = 0x800A..=0x8010;
pub(crate) const HALL: u16 = *SHRINES.end();

/// A shrine of Egypt that opens for a time, or rather two that open together, by the number that
/// a client knows it by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shrine {
    /// Of Anubis and Isis.
    Anubis = 0,
    /// Of Haroeris and Seth.
    Haroeris = 1,
    /// Of Selkis and Neith. Nobody fights for it.
    Selkis = 2,
}

impl Shrine {
    pub(crate) const ALL: [Shrine; 3] = [Shrine::Anubis, Shrine::Haroeris, Shrine::Selkis];
}

/// A world of which there are copies.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct GameWorld {
    /// Its code name: the items that open a copy name the world by it.
    pub(crate) name: String,
    /// The most copies at a time.
    pub(crate) copies: u16,
    /// The most characters in a copy.
    pub(crate) players: u16,
    /// How long a copy is there, and how long one that nobody is in, in milliseconds.
    /// Both are 0 for a world whose copies get it from who opens them.
    pub(crate) lasts: u32,
    pub(crate) lasts_empty: u32,
    /// Where characters come in.
    pub(crate) start: Option<Position>,
    /// How many milliseconds before its end those in a copy are told of it, the most
    /// first.
    pub(crate) warnings: Vec<u32>,
    /// Whether nobody is told of its unique monsters.
    pub(crate) quiet: bool,
    /// Whether no monster comes up there as one for a party.
    pub(crate) no_party_monsters: bool,
    pub(crate) entry: Entry,
    pub(crate) lock: Option<Lock>,
    /// Where the data puts NPCs and monsters in each copy.
    pub(crate) nests: Vec<Nest>,
    /// The gates of a temple of Egypt, which no other world has.
    pub(crate) gates: Option<Gates>,
}

/// Who may come into a world.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Entry {
    /// Only in a party. Who is in none any more goes home.
    pub(crate) in_party: bool,
    pub(crate) least_level: u8,
    pub(crate) most_level: Option<u8>,
    /// Not in the suit of a job, on a mount, with a transport out, or in a cape.
    pub(crate) no_suit: bool,
    pub(crate) no_mount: bool,
    pub(crate) no_transport: bool,
    pub(crate) no_cape: bool,
    /// Not while the copy of another world that it went into is open.
    pub(crate) no_other_copy: bool,
    /// How many times a day.
    pub(crate) most_a_day: Option<u8>,
}

/// The two gates of a temple: one stands in the hall in front of the shrines and leads into it, the
/// other stands in it and leads back to the hall [V PK2, gameworldconfigdata.txt].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Gates {
    pub(crate) enter: GatePlace,
    pub(crate) leave: GatePlace,
}

/// Where a gate stands, and where it leads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GatePlace {
    pub(crate) at: Position,
    pub(crate) to: Position,
}

/// Who came into a copy may come into no other one of the worlds of `group` for so long.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lock {
    pub(crate) group: u16,
    pub(crate) seconds: u64,
}

/// The worlds of `worlds` (`refgame_world.tsv`) of which there are copies, by their ids,
/// with what `starts` (`refinstance_world_start_pos.tsv`), `settings`
/// (`gameworldconfigdata.txt`), `groups` (`refgameworldbindgameworldgroup.tsv`) and
/// `group_settings` (`groupworld_config_forclient.txt`) say of them. Their nests are in
/// other tables ([`crate::nest`]).
pub(crate) fn read(
    [worlds, starts, settings, groups, group_settings]: [&str; 5],
) -> Result<HashMap<u16, GameWorld>, LoadError> {
    let starts = Table::<RefStartPos>::parse(starts)?;
    let settings = Table::<WorldSetting>::parse(settings)?;
    let groups = Table::<RefWorldGroup>::parse(groups)?;
    let group_settings = Table::<WorldGroupSetting>::parse(group_settings)?;
    let lock = |world: u16| {
        let group = groups.rows().iter().find(|bound| bound.world == world)?;
        let group = group.group;
        let mut its = group_settings
            .rows()
            .iter()
            .filter(|set| set.group == group);
        let minutes = its.find(|set| set.key == "TIMEDJOB_COOL_TIME_FORCLIENT")?;
        let seconds = 60 * minutes.value.parse::<u64>().ok()?;
        Some(Lock { group, seconds })
    };
    let read = |row: RefGameWorld| {
        let set = |key: &'static str| {
            let its = settings.rows().iter().filter(|set| set.group == row.group);
            its.filter(move |set| set.key == key).map(|set| &set.value)
        };
        let number = |key| set(key).next().and_then(|number| number.parse().ok());
        let on = |key| set(key).any(|value| value == "ON");
        let warnings = set("GAMEWORLD_DISAPPEARANCE_TIME");
        let mut warnings: Vec<u32> = warnings.filter_map(|ms| ms.parse().ok()).collect();
        warnings.sort_unstable();
        warnings.reverse();
        let start = starts.rows().iter().find(|start| start.world == row.id);
        let entry = Entry {
            in_party: on("ENTER_LIMIT_CONDITION_PARTY"),
            least_level: number("ENTER_LIMIT_CONDITION_LEVEL_MINIMUM_NUM").unwrap_or(0),
            most_level: number("ENTER_LIMIT_CONDITION_LEVEL_MAXIMUM_NUM"),
            no_suit: on("ENTER_LIMIT_CONDITION_JOB_CLOTHES_TAKE_OFF"),
            no_mount: on("ENTER_LIMIT_CONDITION_RIDE_COS_NOT_RIDING"),
            no_transport: on("ENTER_LIMIT_CONDITION_TRADE_COS_NOT_RIDING"),
            no_cape: on("ENTER_LIMIT_CONDITION_FRPVP_VOUCHER_TAKE_OFF"),
            no_other_copy: on("ENTER_LIMIT_CONDITION_GAME_WORLD_ASSIGNED"),
            most_a_day: number("ENTER_LIMIT_CONDITION_ENTRY_MAXIMUM_NUM"),
        };
        let world = GameWorld {
            copies: row.copies,
            players: row.players,
            lasts: row.lasts,
            lasts_empty: row.lasts_empty,
            start: start.map(|at| Position::at(at.region, at.x, at.y, at.z)),
            warnings,
            quiet: on("CONTROL_NOTIFY_SPAWN_UNIQUE_MONSTER_MSG"),
            no_party_monsters: set("PARTYMONSTER_SPAWN").any(|value| value == "OFF"),
            entry,
            lock: lock(row.id),
            nests: Vec::new(),
            gates: gates_of(settings.rows(), &row.group),
            name: row.codename,
        };
        (row.id, world)
    };
    let rows = Table::<RefGameWorld>::parse(worlds)?.into_rows();
    let copied = rows.into_iter().filter(|row| row.kind == 1);
    Ok(copied.map(read).collect())
}

/// The gates of the temple whose settings are those of `group`: the places of `ENTER_GATE` and
/// `LEAVE_GATE` and of what they lead to, each by `_REGION` and `_X`, `_Y` and `_Z`. The
/// original's keys write the target `TARGAET`.
fn gates_of(settings: &[WorldSetting], group: &str) -> Option<Gates> {
    let value = |key: &str| {
        let found = settings
            .iter()
            .find(|set| set.group == group && set.key == key);
        found.map(|set| set.value.trim())
    };
    let place = |name: &str| {
        let key = |axis: &str| format!("{name}_{axis}");
        let along = |axis: &str| value(&key(axis))?.parse::<f32>().ok();
        let region = value(&key("REGION"))?.parse::<i16>().ok()?.cast_unsigned();
        Some(Position::at(region, along("X")?, along("Y")?, along("Z")?))
    };
    let gate = |name: &str| {
        let (at, to) = (place(name)?, place(&format!("{name}_TARGAET"))?);
        Some(GatePlace { at, to })
    };
    Some(Gates {
        enter: gate("ENTER_GATE")?,
        leave: gate("LEAVE_GATE")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Transcribed from the user's tables: the first world of the Forgotten World, and the
    /// open world, which has no copies. The settings are not in their order there.
    #[test]
    fn a_world_has_what_its_tables_say() {
        let worlds = "1\tINS_DEFAULT\t0\t1\t0\t0\t0\t0\t0\t0\txxx\n\
                      63\tINS_GOD_TOGUI_35_50_LEVEL_1\t1\t50\t4\t0\t0\t0\t7200000\t600000\t\
                      GROUP_GOD_TOGUI_35_50_LEVEL_1\n";
        let starts = "63\t32484\t1063\t693\t1125\t0\n";
        let set =
            |key: &str, value| format!("GROUP_GOD_TOGUI_35_50_LEVEL_1\t{key}\tX\t{value}\t\n");
        let warning = |ms| set("GAMEWORLD_DISAPPEARANCE_TIME", ms);
        let on = |key| set(key, "ON");
        let settings = [
            ["300000", "3600000", "600000"].map(warning).concat(),
            on("CONTROL_NOTIFY_SPAWN_UNIQUE_MONSTER_MSG"),
            set("PARTYMONSTER_SPAWN", "OFF"),
            set("ENTER_LIMIT_CONDITION_LEVEL_MINIMUM_NUM", "35"),
            set("ENTER_LIMIT_CONDITION_LEVEL_MAXIMUM_NUM", "50"),
            on("ENTER_LIMIT_CONDITION_JOB_CLOTHES_TAKE_OFF"),
            on("ENTER_LIMIT_CONDITION_RIDE_COS_NOT_RIDING"),
            on("ENTER_LIMIT_CONDITION_TRADE_COS_NOT_RIDING"),
            on("ENTER_LIMIT_CONDITION_FRPVP_VOUCHER_TAKE_OFF"),
        ];
        let groups = "1\t1\t63\t1\n";
        let group_settings = "1\tTIMEDJOB_COOL_TIME_FORCLIENT\t300\n\
                              1\tTIMEDJOB_SUBJECT_FORCLIENT\tUIIT_STT_PARTY_LOST_WOLRD_SUBJECT\n";
        let world = GameWorld {
            name: "INS_GOD_TOGUI_35_50_LEVEL_1".into(),
            copies: 50,
            players: 4,
            lasts: 7_200_000,
            lasts_empty: 600_000,
            start: Some(Position::at(32_484, 1063.0, 693.0, 1125.0)),
            warnings: vec![3_600_000, 600_000, 300_000],
            quiet: true,
            no_party_monsters: true,
            entry: Entry {
                least_level: 35,
                most_level: Some(50),
                no_suit: true,
                no_mount: true,
                no_transport: true,
                no_cape: true,
                ..Entry::default()
            },
            lock: Some(Lock {
                group: 1,
                seconds: 18_000,
            }),
            nests: vec![],
            gates: None,
        };
        let settings = settings.concat();
        let read = read([worlds, starts, &settings, groups, group_settings]).unwrap();
        assert_eq!(read, HashMap::from([(63, world)]));
    }

    /// Transcribed from the user's tables: the temple of Anubis. Its region is written signed.
    #[test]
    fn a_temple_has_the_gates_that_its_settings_give() {
        let worlds =
            "53\tINS_TEMPLE_ANUB\t1\t5\t500\t0\t0\t0\t5400000\t5400000\tGROUP_TEMPLE_ANUB\n";
        let set = |key: &str, value: &str| format!("GROUP_TEMPLE_ANUB\t{key}\tX\t{value}\t\n");
        let settings = [
            ("ENTER_GATE_REGION", "-32752"),
            ("ENTER_GATE_X", "292"),
            ("ENTER_GATE_Y", "41"),
            ("ENTER_GATE_Z", "-2018"),
            ("ENTER_GATE_TARGAET_REGION", "-32756"),
            ("ENTER_GATE_TARGAET_X", "292"),
            ("ENTER_GATE_TARGAET_Y", "31"),
            ("ENTER_GATE_TARGAET_Z", "-2438"),
            ("LEAVE_GATE_REGION", "-32756"),
            ("LEAVE_GATE_X", "292"),
            ("LEAVE_GATE_Y", "58"),
            ("LEAVE_GATE_Z", "-2249"),
            ("LEAVE_GATE_TARGAET_REGION", "-32752"),
            ("LEAVE_GATE_TARGAET_X", "289"),
            ("LEAVE_GATE_TARGAET_Y", "41"),
            ("LEAVE_GATE_TARGAET_Z", "-1949"),
        ];
        let settings = settings.map(|(key, value)| set(key, value)).concat();
        let read = read([worlds, "", &settings, "", ""]).unwrap();
        let (hall, anubis) = (0x8010, 0x800C);
        let gates = read[&53].gates.expect("the temple has gates");
        assert_eq!(gates.enter.at, Position::at(hall, 292.0, 41.0, -2018.0));
        assert_eq!(gates.enter.to, Position::at(anubis, 292.0, 31.0, -2438.0));
        assert_eq!(gates.leave.at, Position::at(anubis, 292.0, 58.0, -2249.0));
        assert_eq!(gates.leave.to, Position::at(hall, 289.0, 41.0, -1949.0));
        let without = settings.replace("LEAVE_GATE_Z", "LEAVE_GATE_W");
        assert_eq!(read_gates(worlds, &without), None);
    }

    fn read_gates(worlds: &str, settings: &str) -> Option<Gates> {
        read([worlds, "", settings, "", ""]).unwrap()[&53].gates
    }
}
