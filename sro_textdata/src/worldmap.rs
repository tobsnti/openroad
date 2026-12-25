//! The rows of the world map's tables: `worldmap_mapinfo.txt` (one section
//! for the overworld and local maps, one for the dungeon floors) and
//! `worldmap_localinfo.txt` (the labels and icons on them). The client's
//! `worldmap` module projects them.

use crate::Row;

/// A row of `#section WLocalmap`: map id, kind (0 = the tiled world map,
/// 1 = a local map), texture and sizes, region rectangle, offsets, name key,
/// enabled flag.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(
    files = ["worldmap_mapinfo.txt"],
    columns = 22,
    section = "WLocalmap",
    block_comments
)]
pub struct WorldMapRow {
    pub id: u32,
    pub kind: u8,
    #[row(skip = 1)]
    pub texture: String,
    pub tex_w: f32,
    pub tex_h: f32,
    pub used_w: f32,
    pub used_h: f32,
    pub logical_w: f32,
    pub logical_h: f32,
    pub x1: i32,
    pub z1: i32,
    pub x2: i32,
    pub z2: i32,
    pub off_left: f32,
    pub off_top: f32,
    pub off_right: f32,
    pub off_bottom: f32,
    #[row(skip = 1)]
    pub name_key: String,
    pub enabled: bool,
}

/// A row of `#section Dungeonmap`: one floor of a dungeon.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["worldmap_mapinfo.txt"], columns = 23, section = "Dungeonmap")]
pub struct DungeonMapRow {
    pub map_id: u32,
    /// `F` for a floor, `B` for a basement.
    #[row(skip = 1)]
    pub level_kind: String,
    pub floor_number: i32,
    pub floor_count: i32,
    pub region_id: i32,
    pub tiles_x: i32,
    pub tiles_z: i32,
    pub logical_w: f32,
    pub logical_h: f32,
    pub x1: i32,
    pub z1: i32,
    pub x2: i32,
    pub z2: i32,
    pub scale: f32,
    pub tile_prefix: String,
    pub dungeon_id: i32,
    pub floor_string: String,
    pub enabled: bool,
}

/// A row of `worldmap_localinfo.txt`. Kind 1 is a label (column 3 its
/// string key), kind 2 an icon (column 3 its texture). The other columns are
/// empty on some rows: six labels carry no map (`worldmap_localinfo.txt:208`)
/// and 350 rows no colour.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["worldmap_localinfo.txt"], columns = 22)]
pub struct LocalInfoRow {
    pub live: bool,
    #[row(skip = 1)]
    pub kind: u8,
    pub text: String,
    #[row(skip = 3)]
    pub link_map: Option<u32>,
    pub map_id: Option<u32>,
    pub region_x: Option<i32>,
    pub region_z: Option<i32>,
    pub px: Option<f32>,
    pub pz: Option<f32>,
    pub w: Option<f32>,
    pub h: Option<f32>,
    pub color: [Option<u8>; 3],
}
