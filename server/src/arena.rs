//! The arenas of the Battle Arena, each a world of its own ([`crate::gameworld`]): where the
//! teams come in, which monsters are there, and what the end of a match brings.
//!
//! The worlds and the monsters are only in tables of a server's shard database, so there are
//! no matches without them (`docs/shard-export.md`). What each column says is [F OpenVSRO,
//! e404152d5].

use std::collections::HashMap;

use packets::agent::barena::ArenaGame;
use sro_textdata::gameworld::{setting, RefGameWorld, RefGameWorldNpc, WorldSetting};
use sro_textdata::nest::RefTactics;
use sro_textdata::{LoadError, Table};

use crate::nest::Tactics;
use crate::store::Position;

/// An arena. Each match has a copy of it for itself.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Arena {
    pub(crate) world: u16,
    /// The teleporters at which the teams come in, that of `ArenaSide::A` first.
    pub(crate) gates: [u32; 2],
    /// How many times the EXP of a monster of its level who won, lost or drew there gets as
    /// SP-EXP.
    pub(crate) rewards: [f32; 3],
    pub(crate) monsters: Vec<ArenaMonsters>,
}

/// Monsters of one kind around one place of an arena.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ArenaMonsters {
    pub(crate) ref_id: u32,
    /// 0 ordinary ones, 1 champions, 4 giants, 7 elite ones.
    pub(crate) rarity: u8,
    pub(crate) tactics: Tactics,
    pub(crate) around: Position,
    /// How far from there they come up at most.
    pub(crate) radius: f32,
    /// The levels of a match that they are there for, 1 the lowest and 6 the highest.
    pub(crate) levels: u8,
    pub(crate) count: u32,
    /// How many seconds after a character killed one the next comes.
    pub(crate) delay: u32,
    /// What its team gets for it.
    pub(crate) points: u32,
}

/// The arenas by the game and by how many characters a team may have in them, from
/// `refgame_world.tsv`, `gameworldconfigdata.txt`, `refgameworldnpc.tsv` and
/// `reftactics.tsv`. `gate` and `monster` find a teleporter and a monster by its code name.
pub(crate) fn read(
    [worlds, settings, npcs, tactics]: [&str; 4],
    gate: impl Fn(&str) -> Option<u32>,
    monster: impl Fn(&str) -> Option<u32>,
) -> Result<HashMap<(ArenaGame, u8), Arena>, LoadError> {
    let worlds = Table::<RefGameWorld>::parse(worlds)?;
    let settings = Table::<WorldSetting>::parse(settings)?;
    let npcs = Table::<RefGameWorldNpc>::parse(npcs)?;
    let tactics = Table::<RefTactics>::parse(tactics)?;
    let monsters = |row: &RefGameWorldNpc| {
        let ref_id = monster(&row.name)?;
        let [levels, points, count, delay, rarity, radius] = row.params;
        let [levels, rarity] = [levels, rarity].map(|n| n as u8);
        Some(ArenaMonsters {
            ref_id,
            rarity,
            tactics: Tactics::alone(&tactics, ref_id, rarity),
            around: Position::at(row.region, row.x, row.y, row.z),
            radius: radius as f32,
            levels,
            count,
            delay,
            points,
        })
    };
    let arena = |name: String| {
        let world = worlds.rows().iter().find(|row| row.codename == name)?;
        let set = |key: &str| setting(&settings, &world.group, key);
        let gate = |side| gate(set(&format!("REF_TELEPORT_BATTLE_ARENA_{side}_GATE"))?);
        let reward = |end| set(&format!("BATTLE_ARENA_REWARD_{end}"))?.parse().ok();
        let its = npcs.rows().iter().filter(|row| row.group == name);
        Some(Arena {
            world: world.id,
            gates: [gate("A")?, gate("B")?],
            rewards: [reward("WIN")?, reward("LOSE")?, reward("DRAW")?],
            monsters: its.filter_map(monsters).collect(),
        })
    };
    let games = [(ArenaGame::Score, "SCORE"), (ArenaGame::Flag, "FLAG")];
    let all = games
        .iter()
        .flat_map(|game| [8, 16, 32].map(|size| (game, size)));
    let all = all.filter_map(|((game, name), size)| {
        Some(((*game, size), arena(format!("INS_ARENA_{name}_{size}"))?))
    });
    Ok(all.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Transcribed from the user's tables: the smallest arena, with the first of its 60 rows of
    /// monsters. What is no monster is left out, and so is what another arena has.
    #[test]
    fn an_arena_has_what_its_tables_say() {
        let worlds = "48\tINS_ARENA_SCORE_8\t1\t200\t30\t0\t0\t0\t0\t0\t\
                      GROUP_ARENA_SCORE_8_GATE\n";
        let set = |(key, value)| format!("GROUP_ARENA_SCORE_8_GATE\t{key}\tX\t{value}\t\n");
        let settings = [
            (
                "REF_TELEPORT_BATTLE_ARENA_A_GATE",
                "GATE_ARENA_SCORE_8_A_GATE",
            ),
            (
                "REF_TELEPORT_BATTLE_ARENA_B_GATE",
                "GATE_ARENA_SCORE_8_B_GATE",
            ),
            ("BATTLE_ARENA_REWARD_WIN", "15"),
            ("BATTLE_ARENA_REWARD_LOSE", "3"),
            ("BATTLE_ARENA_REWARD_DRAW", "5"),
        ];
        let npc = |world, name| {
            let rest = "29910\t754\t157\t339\t1\t1\t4\t8\t0\t130\t0\t0\t0\t0";
            format!("40\t{world}\t{name}\t{rest}\n")
        };
        let npcs = [
            npc("INS_ARENA_SCORE_8", "MOB_WC_DEVILBUG"),
            npc("INS_ARENA_SCORE_8", "NPC_BATTLE_ARENA_FLAGWAR_FLAGPOLE_RED"),
            npc("INS_ARENA_SCORE_16", "MOB_WC_DEVILBUG"),
        ];
        let gate = |name: &str| Some(if name.contains("_A_") { 194 } else { 195 });
        let monster = |name: &str| (name == "MOB_WC_DEVILBUG").then_some(1960);
        let tables = [worlds, &settings.map(set).concat(), &npcs.concat(), ""];
        let arena = Arena {
            world: 48,
            gates: [194, 195],
            rewards: [15.0, 3.0, 5.0],
            monsters: vec![ArenaMonsters {
                ref_id: 1960,
                rarity: 0,
                tactics: Tactics::default(),
                around: Position::at(29_910, 754.0, 157.0, 339.0),
                radius: 130.0,
                levels: 1,
                count: 4,
                delay: 8,
                points: 1,
            }],
        };
        let read = read(tables, gate, monster).unwrap();
        assert_eq!(read, HashMap::from([((ArenaGame::Score, 8), arena)]));
    }
}
