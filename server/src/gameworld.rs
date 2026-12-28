//! The worlds of which there are copies: dungeons, arenas and the places of quests. Each
//! copy is a [`crate::layer::Layer`] of its own.
//!
//! What a world is like is in two tables of a server's shard database, so there are no
//! copies without them (`docs/shard-export.md`). Its settings are in the client's
//! `gameworldconfigdata.txt` too. What each of them says is [F OpenVSRO, e404152d5].

use std::collections::HashMap;

use sro_textdata::gameworld::{RefGameWorld, RefStartPos, WorldSetting};
use sro_textdata::{LoadError, Table};

use crate::nest::Nest;
use crate::store::Position;

/// A world of which there are copies.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct GameWorld {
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
    /// Where the data puts NPCs and monsters in each copy.
    pub(crate) nests: Vec<Nest>,
}

/// The worlds of `worlds` (`refgame_world.tsv`) of which there are copies, by their ids,
/// with what `starts` (`refinstance_world_start_pos.tsv`) and `settings`
/// (`gameworldconfigdata.txt`) say of them. Their nests are in other tables
/// ([`crate::nest`]).
pub(crate) fn read(
    [worlds, starts, settings]: [&str; 3],
) -> Result<HashMap<u16, GameWorld>, LoadError> {
    let starts = Table::<RefStartPos>::parse(starts)?;
    let settings = Table::<WorldSetting>::parse(settings)?;
    let read = |row: RefGameWorld| {
        let set = |key: &'static str| {
            let its = settings.rows().iter().filter(|set| set.group == row.group);
            its.filter(move |set| set.key == key).map(|set| &set.value)
        };
        let warnings = set("GAMEWORLD_DISAPPEARANCE_TIME");
        let mut warnings: Vec<u32> = warnings.filter_map(|ms| ms.parse().ok()).collect();
        warnings.sort_unstable();
        warnings.reverse();
        let start = starts.rows().iter().find(|start| start.world == row.id);
        let world = GameWorld {
            copies: row.copies,
            players: row.players,
            lasts: row.lasts,
            lasts_empty: row.lasts_empty,
            start: start.map(|at| Position::at(at.region, at.x, at.y, at.z)),
            warnings,
            quiet: set("CONTROL_NOTIFY_SPAWN_UNIQUE_MONSTER_MSG").any(|value| value == "ON"),
            nests: Vec::new(),
        };
        (row.id, world)
    };
    let rows = Table::<RefGameWorld>::parse(worlds)?.into_rows();
    let copied = rows.into_iter().filter(|row| row.kind == 1);
    Ok(copied.map(read).collect())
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
        let settings = ["300000", "3600000", "600000"].map(warning).concat()
            + &set("CONTROL_NOTIFY_SPAWN_UNIQUE_MONSTER_MSG", "ON");
        let world = GameWorld {
            copies: 50,
            players: 4,
            lasts: 7_200_000,
            lasts_empty: 600_000,
            start: Some(Position::at(32_484, 1063.0, 693.0, 1125.0)),
            warnings: vec![3_600_000, 600_000, 300_000],
            quiet: true,
            nests: vec![],
        };
        let read = read([worlds, starts, &settings]).unwrap();
        assert_eq!(read, HashMap::from([(63, world)]));
    }
}
