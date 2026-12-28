//! The game worlds: two tables of the vSRO server's shard database, which the client's
//! `textdata` does not hold in full (as those of [`crate::nest`]). A world is the land that
//! all share, a dungeon of which each group gets a copy, an arena or a fortress in a war.
//! Which nests a world has is said by [`crate::nest::RefHive::world`]. What the server does
//! with each column is [F OpenVSRO, e404152d5].

use crate::npcpos::region as unsigned;
use crate::Row;

/// `_RefGame_World`: one world. `gameworlddata.txt` has its first columns too.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["refgame_world.tsv"], columns = 11)]
pub struct RefGameWorld {
    #[row(key)]
    pub id: u16,
    pub code_name: String,
    /// 0: it has one copy, which is always there. 1: copies come and go.
    pub kind: u8,
    /// The most copies at a time, 0 for no limit.
    pub copies: u16,
    /// The most characters in a copy, 0 for no limit.
    pub players: u16,
    /// How long a copy is there, and how long one that nobody is in, in milliseconds;
    /// 0 for no end.
    #[row(skip = 3)]
    pub lasts: u32,
    pub lasts_empty: u32,
    /// Its rows in `gameworldconfigdata.txt`.
    pub config: String,
}

/// `_RefInstance_World_Start_Pos`: a place where characters come into a world. A world can
/// have several.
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
