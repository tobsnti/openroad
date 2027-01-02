//! World-map definitions from `worldmap_mapinfo.txt` (+ the POI table
//! `worldmap_localinfo.txt`, read as a sibling).
//!
//! Idea: the `#section WLocalmap` rows declare every map the M window can
//! show — row 0 is the tiled world map (one 128px `map_world_<x>x<z>.ddj`
//! tile per 4x4-region block), the kind-1 rows are single-image city/area
//! maps. Each row carries the map's region rectangle plus per-edge offsets in
//! *display units* (du, 1/10 world unit; 1 region = 192 du), from which the
//! du→pixel projection follows (verified against the data: world map =
//! 1/6 px per du, Jangan = 4/3):
//!
//! ```text
//! left_du = x1*192 + off_left        top_du    = z1*192 + off_top
//! right_du = x2*192 + off_right      bottom_du = z2*192 + off_bottom
//! px_per_du = logical_w / (right_du - left_du)
//! px = ((gx_du - left_du) * k,  (top_du - gz_du) * k)
//! ```
//!
//! A kind-1 row whose region rectangle contains the player's region is "the
//! city map to show here" — this is also the client's only town test.
//! localinfo POIs are either text labels (`SN_ZONE_*`) or `xy_*.ddj` icons,
//! keyed on the map id: world-map POIs carry a region + du offset, city-map
//! POIs carry raw pixels on the city image. The `city_*.ddj` icon rows link
//! to their city map (the world map's clickable city buttons). Docs:
//! `docs/formats/worldmap.md`.

use std::collections::HashMap;

use glam::Vec2;
use packets::region::REGION_SIZE;

use crate::{LoadError, Row, Table};

/// World units per *display unit* — the client's coordinate readouts and the
/// `worldmap_mapinfo.txt` offsets count in tenths of a world unit, which puts
/// one region at [`REGION_SIZE`] / 10 = 192 du.
pub const WORLD_UNITS_PER_DU: f32 = 10.0;

/// Server-global world units to display units (the axis `worldmap_mapinfo.txt`
/// and the coordinate readouts share).
pub fn world_to_du(gx: f32, gz: f32) -> (f32, f32) {
    (gx / WORLD_UNITS_PER_DU, gz / WORLD_UNITS_PER_DU)
}

/// Display units per region edge, derived from the grid step rather than
/// written down twice.
pub const DU_PER_REGION: f32 = REGION_SIZE / WORLD_UNITS_PER_DU;

/// Dungeon interiors live in a local frame centred on region (128,128) —
/// the `#section Dungeonmap` rects and the `minimap_d` tile names both use
/// these absolute sector coordinates. OpenSilkroadMap's `coord.ts` (MIT) uses
/// the same centre, written 128/127 because its map-space Y sits one sector
/// below the game's Z sector (see the client's `util::region`).
pub const DUNGEON_CENTER_REGION: f32 = 128.0;

#[derive(Debug, Clone, Default)]
pub struct WorldMapTable {
    pub maps: Vec<MapDef>,
    pub pois: Vec<PoiDef>,
    /// `#section Dungeonmap`: per dungeon region id, its floor maps sorted by
    /// floor number. Donwhang shares one region across 4 floor rows; jinsi
    /// has one region (and one row) per floor.
    pub dungeon_maps: HashMap<u16, Vec<DungeonMapDef>>,
}

/// One `#section Dungeonmap` row: a dungeon floor's map/tile geometry.
#[derive(Debug, Clone)]
pub struct DungeonMapDef {
    pub map_id: u32,
    /// `B` rows are basements (floors count downward), `F` count up.
    pub basement: bool,
    pub floor_number: u32,
    pub floor_count: u32,
    /// `0x8000 | dungeoninfo id`.
    pub region_id: u16,
    pub tiles_x: u32,
    pub tiles_z: u32,
    pub logical_w: f32,
    pub logical_h: f32,
    /// Inclusive region-cell rect (left/top/right/bottom; top = north =
    /// larger z), in the 128-centred dungeon sector space. Unlike WLocalmap
    /// rows, the covered edges run x1..x2+1 / z2..z1+1. The per-edge offset
    /// columns (19-22) are 0 in 19 of the 23 rows and are not read; the four
    /// Jupiter floors (map ids 2020-2023) do carry values there, so they
    /// project as if the offsets were 0 — see `docs/formats/worldmap.md`.
    pub x1: i32,
    pub z1: i32,
    pub x2: i32,
    pub z2: i32,
    /// Zoom: `logical = tiles · 256 · scale` (holds for every corpus row).
    pub scale: f32,
    /// World-map tile prefix, forward slashes
    /// (`interface/worldmap/dungeon/map_world_donf01_`); tile name =
    /// `{prefix}{x}x{z}.ddj`.
    pub tile_prefix: String,
    pub dungeon_id: u16,
    /// `DH_A01_FLOOR01`-style key — matches the `.dof` floor label and,
    /// lowercased, the `minimap_d` tile filename stem.
    pub floor_string: String,
}

impl DungeonMapDef {
    pub fn left_du(&self) -> f32 {
        self.x1 as f32 * DU_PER_REGION
    }
    pub fn top_du(&self) -> f32 {
        (self.z1 + 1) as f32 * DU_PER_REGION
    }
    pub fn right_du(&self) -> f32 {
        (self.x2 + 1) as f32 * DU_PER_REGION
    }
    pub fn bottom_du(&self) -> f32 {
        self.z2 as f32 * DU_PER_REGION
    }
    pub fn px_per_du(&self) -> f32 {
        self.logical_w / (self.right_du() - self.left_du())
    }
    /// Project global display-unit coordinates onto the floor map image
    /// (pixels, y down from the top edge).
    pub fn project(&self, gx_du: f32, gz_du: f32) -> Vec2 {
        let k = self.px_per_du();
        Vec2::new((gx_du - self.left_du()) * k, (self.top_du() - gz_du) * k)
    }
    /// Whether a point (in dungeon display units) lies on the map.
    pub fn contains_du(&self, gx_du: f32, gz_du: f32) -> bool {
        (self.left_du()..=self.right_du()).contains(&gx_du)
            && (self.bottom_du()..=self.top_du()).contains(&gz_du)
    }
}

/// Raw dungeon-local coordinates as global display units in the 128-centred
/// dungeon sector space.
pub fn dungeon_du(raw_x: f32, raw_z: f32) -> Vec2 {
    let (du_x, du_z) = world_to_du(raw_x, raw_z);
    Vec2::new(
        DUNGEON_CENTER_REGION * DU_PER_REGION + du_x,
        DUNGEON_CENTER_REGION * DU_PER_REGION + du_z,
    )
}

/// The dungeon-space sector holding a raw dungeon-local coordinate pair.
pub fn dungeon_sector(raw_x: f32, raw_z: f32) -> (i32, i32) {
    (
        DUNGEON_CENTER_REGION as i32 + (raw_x / REGION_SIZE).floor() as i32,
        DUNGEON_CENTER_REGION as i32 + (raw_z / REGION_SIZE).floor() as i32,
    )
}

#[derive(Debug, Clone)]
pub struct MapDef {
    pub id: u32,
    /// false = single image (`texture` is the full path), true = 4x4-region
    /// tiles (`texture` is the `map_world_` prefix).
    pub tiled: bool,
    pub texture: String,
    /// The texture's full extent vs the sub-rect that carries the art (e.g.
    /// Khotan draws into 512x838 of a 512x1024 texture).
    pub tex_w: f32,
    pub tex_h: f32,
    pub used_w: f32,
    pub used_h: f32,
    pub logical_w: f32,
    pub logical_h: f32,
    /// Region rectangle: x1..x2 west→east, z1 (north) down to z2 (south).
    pub x1: i32,
    pub z1: i32,
    pub x2: i32,
    pub z2: i32,
    pub off_left: f32,
    pub off_top: f32,
    pub off_right: f32,
    pub off_bottom: f32,
    /// `UIIT_*` / `SN_*` display key.
    pub name_key: String,
    pub enabled: bool,
}

impl MapDef {
    pub fn left_du(&self) -> f32 {
        self.x1 as f32 * DU_PER_REGION + self.off_left
    }
    pub fn top_du(&self) -> f32 {
        self.z1 as f32 * DU_PER_REGION + self.off_top
    }
    pub fn right_du(&self) -> f32 {
        self.x2 as f32 * DU_PER_REGION + self.off_right
    }
    pub fn bottom_du(&self) -> f32 {
        self.z2 as f32 * DU_PER_REGION + self.off_bottom
    }
    /// Map pixels per display unit, from west to east.
    pub fn px_per_du(&self) -> f32 {
        self.logical_w / (self.right_du() - self.left_du())
    }
    /// Project global display-unit coordinates onto the map image (pixels,
    /// y down from the image's top edge). Each axis has its own scale
    /// [F OpenVSRO, e404152d5]: the map of the fortress of Jangan is 3.5 % taller.
    pub fn project(&self, gx_du: f32, gz_du: f32) -> Vec2 {
        let down = self.logical_h / (self.top_du() - self.bottom_du());
        let (east, south) = (gx_du - self.left_du(), self.top_du() - gz_du);
        Vec2::new(east * self.px_per_du(), south * down)
    }
    /// The maps of the fortresses have numbers of their own [F OpenVSRO, e404152d5].
    pub fn is_fortress(&self) -> bool {
        (1001..2001).contains(&self.id)
    }
    /// The id of the region in its middle.
    pub fn middle(&self) -> u16 {
        let [x, z] = [(self.x1 + self.x2) / 2, (self.z1 + self.z2) / 2];
        (z << 8 | x) as u16
    }
    /// The point `offset` map pixels right of and below the NW corner of a region cell, which is
    /// how the tables of the client place what they draw on a map.
    pub fn in_region(&self, (rx, rz): (i32, i32), offset: Vec2) -> Vec2 {
        self.project(rx as f32 * DU_PER_REGION, (rz + 1) as f32 * DU_PER_REGION) + offset
    }
    /// Whether the player's region falls inside this map's rectangle (the
    /// city-map test; note z1 is the NORTH/larger bound).
    pub fn contains_region(&self, rx: i32, rz: i32) -> bool {
        self.x1 <= rx && rx <= self.x2 && self.z2 <= rz && rz <= self.z1
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PoiKind {
    /// Text label — an `SN_ZONE_*` key into textdataname.
    Label(String),
    /// Icon — an `interface\worldmap\...` ddj path.
    Icon(String),
}

#[derive(Debug, Clone)]
pub struct PoiDef {
    /// The `MapDef.id` this POI belongs to (0 = world map).
    pub map_id: u32,
    pub kind: PoiKind,
    /// City-button link: clicking switches to this map id.
    pub link_map: Option<u32>,
    /// World-map POIs: region + a *map pixel* offset from the region cell's
    /// north-west corner (a region is 32 px on the world map; e.g. the
    /// city_jangan button at region 167x98 + (16, 2) lands centered on
    /// Jangan). City-map POIs: `None`, `px`/`pz` are raw pixels on the city
    /// image.
    pub region: Option<(i32, i32)>,
    pub px: f32,
    pub pz: f32,
    pub w: f32,
    pub h: f32,
    /// Label text colour, `worldmap_localinfo` columns 15..17. Vanilla gives
    /// every label row its own colour — white for shops and small points, warm
    /// gold for city districts, pale green for field regions, pale yellow for
    /// the five capitals, pale blue for dungeon entrances. Icon rows carry
    /// `0,0,0` here and are not styled by it, so only `PoiKind::Label` reads
    /// this.
    pub color: [u8; 3],
    /// A label's face, columns 18 to 20: the map writes a "blurred" label
    /// with the same shadow as a shadowed one.
    pub bold: bool,
    pub shadow: bool,
}

impl PoiDef {
    /// The POI's position on its map image, in map pixels: the upper left
    /// corner of an icon, the middle of a label's upper edge.
    pub fn map_px(&self, map: &MapDef) -> Vec2 {
        let offset = Vec2::new(self.px, self.pz);
        match self.region {
            Some(region) => map.in_region(region, offset),
            None => offset,
        }
    }
}

impl WorldMapTable {
    pub fn map(&self, id: u32) -> Option<&MapDef> {
        self.maps.iter().find(|map| map.id == id)
    }

    /// The map of the city, area or fortress covering a region, if any. The rows of the
    /// fortresses are not marked as enabled, and the original looks at them after the others
    /// [F OpenVSRO, e404152d5].
    pub fn local_map_for_region(&self, rx: i32, rz: i32) -> Option<&MapDef> {
        let mut maps = self.maps.iter();
        maps.find(|map| {
            let is_local = !map.tiled && (map.enabled || map.is_fortress());
            is_local && map.contains_region(rx, rz)
        })
    }

    pub fn pois_for(&self, map_id: u32) -> impl Iterator<Item = &PoiDef> {
        self.pois.iter().filter(move |poi| poi.map_id == map_id)
    }

    /// A dungeon region's floor maps (sorted by floor number), empty if the
    /// data declares none.
    pub fn dungeon_floors(&self, region_id: u16) -> &[DungeonMapDef] {
        self.dungeon_maps
            .get(&region_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// The floor map matching a `.dof` floor label, case-insensitive.
    pub fn dungeon_floor(&self, region_id: u16, floor_string: &str) -> Option<&DungeonMapDef> {
        self.dungeon_floors(region_id)
            .iter()
            .find(|def| def.floor_string.eq_ignore_ascii_case(floor_string))
    }

    pub fn parse(mapinfo: &str, localinfo: &str) -> Result<Self, LoadError> {
        let mut table = WorldMapTable::default();

        for row in Table::<WorldMapRow>::parse(mapinfo)?.into_rows() {
            table.maps.push(MapDef {
                id: row.id,
                tiled: row.kind == 0,
                texture: row.texture.trim().replace('\\', "/"),
                tex_w: row.tex_w,
                tex_h: row.tex_h,
                used_w: row.used_w,
                used_h: row.used_h,
                logical_w: row.logical_w,
                logical_h: row.logical_h,
                x1: row.x1,
                z1: row.z1,
                x2: row.x2,
                z2: row.z2,
                off_left: row.off_left,
                off_top: row.off_top,
                off_right: row.off_right,
                off_bottom: row.off_bottom,
                name_key: row.name_key.trim().to_owned(),
                // the world map row itself carries 0 here; kind-1 rows use it
                enabled: row.enabled || row.kind == 0,
            });
        }
        for row in Table::<DungeonMapRow>::parse(mapinfo)?.into_rows() {
            if !row.enabled {
                continue; // disabled floor row
            }
            let region_id = row.region_id as u16;
            table
                .dungeon_maps
                .entry(region_id)
                .or_default()
                .push(DungeonMapDef {
                    map_id: row.map_id,
                    basement: row.level_kind.trim().eq_ignore_ascii_case("B"),
                    floor_number: row.floor_number.max(0) as u32,
                    floor_count: row.floor_count.max(0) as u32,
                    region_id,
                    tiles_x: row.tiles_x.max(0) as u32,
                    tiles_z: row.tiles_z.max(0) as u32,
                    logical_w: row.logical_w,
                    logical_h: row.logical_h,
                    x1: row.x1,
                    z1: row.z1,
                    x2: row.x2,
                    z2: row.z2,
                    scale: row.scale,
                    tile_prefix: row.tile_prefix.trim().replace('\\', "/"),
                    dungeon_id: row.dungeon_id as u16,
                    floor_string: row.floor_string.trim().to_owned(),
                });
        }
        for floors in table.dungeon_maps.values_mut() {
            floors.sort_by_key(|def| def.floor_number);
        }

        for row in Table::<LocalInfoRow>::parse(localinfo)?.into_rows() {
            if !row.live {
                continue;
            }
            let text = row.text.trim();
            let kind = match row.kind {
                1 => PoiKind::Label(text.to_owned()),
                // Icon rows without a texture path exist in the data; keeping
                // them would queue an asset load for an empty path.
                2 if text.is_empty() => continue,
                2 => PoiKind::Icon(text.replace('\\', "/")),
                _ => continue,
            };
            let Some(map_id) = row.map_id else {
                continue;
            };
            let region = match (row.region_x, row.region_z) {
                (Some(rx), Some(rz)) if rx >= 0 && rz >= 0 => Some((rx, rz)),
                _ => None,
            };
            // A handful of label rows are truncated and carry no style
            // fields at all. White is the file's own dominant value and what
            // their neighbours use, so it is the fallback rather than a
            // colour of our choosing.
            table.pois.push(PoiDef {
                map_id,
                kind,
                link_map: row.link_map.filter(|&link| link > 0),
                region,
                px: row.px.unwrap_or(0.0),
                pz: row.pz.unwrap_or(0.0),
                w: row.w.unwrap_or(0.0),
                h: row.h.unwrap_or(0.0),
                color: row.color.map(|channel| channel.unwrap_or(255)),
                bold: row.bold == Some(true),
                shadow: row.shadow == Some(true) || row.blur == Some(true),
            });
        }
        Ok(table)
    }
}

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
    pub shadow: Option<bool>,
    pub bold: Option<bool>,
    pub blur: Option<bool>,
}

#[cfg(test)]
mod test {
    use super::*;

    const MAPINFO: &str = "#section\tWLocalmap\t\t\n\
        0\t0\tW\tinterface\\worldmap\\map\\map_world_\t128\t128\t128\t128\t4224\t1408\t46\t113\t177\t70\t0\t192\t192\t0\txxx\tUIIT_PAG_WORLDMAP\t0\t4x4\t\n\
        1\t1\tJ\tinterface\\worldmap\\map\\map_jangan.ddj\t1024\t1024\t1024\t768\t1024\t768\t166\t99\t170\t96\t96\t96\t96\t96\txxx\tUIIT_STT_JANGAN\t1\txxx\t\n\
        1001\t1\tF\tinterface\\worldmap\\map\\map_fort_jangan.ddj\t1024\t1024\t1024\t819\t1024\t819\t69\t71\t74\t67\t-48\t48\t48\t0\tINS_FORT_JA\tSN_FORTRESS_JANGAN\t0\txxx\t\n\
        #section\tDungeonmap\t\t\n\
        2001\tKR\tF\t1\t4\t32769\t3\t3\t768\t768\t127\t128\t129\t126\t1.0\tinterface\\worldmap\\dungeon\\map_world_donf01_\t1\tDH_A01_FLOOR01\t1\t0\t0\t0\t0\n\
        2002\tKR\tF\t2\t4\t32769\t3\t3\t768\t768\t127\t128\t129\t126\t1.0\tinterface\\worldmap\\dungeon\\map_world_donf02_\t1\tDH_A01_FLOOR02\t0\t0\t0\t0\t0\n";

    const LOCALINFO: &str = "1\t11001\t1\tSN_ZONE_11001\tJ\tSmith\tlocal\t0\t1\t-1\t-1\t413\t459\t0\t0\t255\t255\t255\t0\t0\t1\txxx\n\
        1\t91001\t2\tinterface\\worldmap\\map\\city_jangan.ddj\tCH\tJangan\tworld\t1\t0\t167\t98\t16\t2\t64\t64\t0\t0\t0\t0\t0\t1\txxx\n";

    // Verbatim row from the shipped table: kind 2, no texture path.
    const LOCALINFO_EMPTY_ICON: &str =
        "1\t91517\t2\t\t왕가의 계곡\t특산품 상인 카엘라\t월드맵\t\t0\t\t\t\t\t\t\t\t\t\t\t\t\tSN_NPC_SD_M_AREA_SPECIAL2\n";

    #[test]
    fn skips_icon_rows_without_a_texture_path() {
        let table = WorldMapTable::parse(MAPINFO, LOCALINFO_EMPTY_ICON).unwrap();
        assert!(table.pois.is_empty());
    }

    #[test]
    fn parses_maps_and_projects() {
        let table = WorldMapTable::parse(MAPINFO, LOCALINFO).unwrap();
        assert_eq!(table.maps.len(), 3);

        let world = table.map(0).unwrap();
        assert!(world.tiled);
        // 4224 px over regions 46..178 → exactly 1/6 px per du
        assert!((world.px_per_du() - 1.0 / 6.0).abs() < 1e-6);

        let jangan = table.map(1).unwrap();
        assert!(!jangan.tiled);
        // 1024 px over 768 du → 4/3 px per du
        assert!((jangan.px_per_du() - 4.0 / 3.0).abs() < 1e-6);
        // Jangan region 168x97 is inside the city rect, 150x97 is not
        assert!(jangan.contains_region(168, 97));
        assert!(!jangan.contains_region(150, 97));
        assert_eq!(table.local_map_for_region(168, 97).unwrap().id, 1);

        // the city rect center projects into the image
        let center_du = (jangan.left_du() + jangan.right_du()) / 2.0;
        let center = jangan.project(center_du, (jangan.top_du() + jangan.bottom_du()) / 2.0);
        assert!((center.x - 512.0).abs() < 1.0);
        assert!((center.y - 384.0).abs() < 1.0);
    }

    /// The land of the fortresses lies at the lower edge of the map of the world, which shows
    /// nothing there. Who is in one sees its own map, though the row is not enabled.
    #[test]
    fn a_fortress_has_a_map_of_its_own_that_fills_its_picture() {
        let table = WorldMapTable::parse(MAPINFO, LOCALINFO).unwrap();
        let map = table.local_map_for_region(71, 69).unwrap();
        assert_eq!((map.id, map.is_fortress()), (1001, true));
        let corner = map.project(map.right_du(), map.bottom_du());
        assert!(corner.distance(Vec2::new(1024.0, 819.0)) < 0.01);
    }

    #[test]
    fn parses_dungeonmap_rows() {
        let table = WorldMapTable::parse(MAPINFO, LOCALINFO).unwrap();
        // Dungeonmap rows never leak into the WLocalmap set.
        assert_eq!(table.maps.len(), 3);

        // Donwhang region 0x8001: floor 1 enabled, floor 2's disabled row
        // dropped.
        let floors = table.dungeon_floors(0x8001);
        assert_eq!(floors.len(), 1);
        let floor = &floors[0];
        assert_eq!(floor.floor_number, 1);
        assert!(!floor.basement);
        assert_eq!(floor.floor_count, 4);
        assert_eq!((floor.tiles_x, floor.tiles_z), (3, 3));
        assert_eq!(
            floor.tile_prefix,
            "interface/worldmap/dungeon/map_world_donf01_"
        );
        assert_eq!(floor.dungeon_id, 1);
        assert_eq!(
            table
                .dungeon_floor(0x8001, "dh_a01_floor01")
                .unwrap()
                .map_id,
            2001
        );

        // Inclusive-cell rect: 3 regions of 256px at scale 1.0 → 4/3 px/du.
        assert!((floor.px_per_du() - 4.0 / 3.0).abs() < 1e-6);
        // The Donwhang arrival (raw 1011, -862) sits in sector (128, 127),
        // inside the floor rect, and projects into the 768px image.
        let du = dungeon_du(1011.0, -862.0);
        assert_eq!(dungeon_sector(1011.0, -862.0), (128, 127));
        assert!(floor.contains_du(du.x, du.y));
        let px = floor.project(du.x, du.y);
        assert!((0.0..=768.0).contains(&px.x) && (0.0..=768.0).contains(&px.y));

        // Unknown region → empty, no panic.
        assert!(table.dungeon_floors(0x8FFF).is_empty());
    }

    // Verbatim rows: a capital (pale yellow), a dungeon entrance (pale blue),
    // and a truncated label that carries no style fields at all.
    const LOCALINFO_COLOURS: &str = "1\t22001\t1\tSN_ZONE_22001\tCH\tJangan\tworld\t0\t0\t168\t97\t15\t10\t0\t0\t255\t247\t182\t0\t1\t1\txxx\n\
        1\t23001\t1\tSN_ZONE_23001\tCH\tTomb\tworld\t0\t0\t172\t102\t20\t27\t0\t0\t196\t231\t255\t0\t1\t1\txxx\n\
        1\t11002\t1\tSN_ZONE_11002\tJ\tStall\tlocal\t0\t1\t-1\t-1\t200\t200\t0\t0\n";

    #[test]
    fn label_colour_comes_from_the_row() {
        let table = WorldMapTable::parse(MAPINFO, LOCALINFO_COLOURS).unwrap();
        assert_eq!(table.pois.len(), 3);
        // Vanilla gives each label row its own colour; one house colour for
        // all of them is what this replaces.
        assert_eq!(table.pois[0].color, [255, 247, 182]);
        assert_eq!(table.pois[1].color, [196, 231, 255]);
        assert_ne!(table.pois[0].color, table.pois[1].color);
        // Truncated row: white, the file's own dominant value.
        assert_eq!(table.pois[2].color, [255, 255, 255]);
    }

    /// The name of a capital belongs on the plate at the foot of its button,
    /// and its point is the middle of that plate.
    #[test]
    fn a_label_hangs_from_the_middle_of_its_upper_edge() {
        let rows = format!("{LOCALINFO}{LOCALINFO_COLOURS}");
        let table = WorldMapTable::parse(MAPINFO, &rows).unwrap();
        let world = table.map(0).unwrap();
        let (button, name) = (&table.pois[1], &table.pois[2]);
        assert_eq!((button.w, button.h), (64.0, 64.0));
        let inside = name.map_px(world) - button.map_px(world);
        assert_eq!(inside, Vec2::new(31.0, 40.0));
    }

    #[test]
    fn label_face_comes_from_the_row() {
        let table = WorldMapTable::parse(MAPINFO, LOCALINFO_COLOURS).unwrap();
        let faces: Vec<_> = table
            .pois
            .iter()
            .map(|poi| (poi.bold, poi.shadow))
            .collect();
        assert_eq!(faces, [(true, true), (true, true), (false, false)]);
        // Smith's third flag alone gives the shadow.
        let table = WorldMapTable::parse(MAPINFO, LOCALINFO).unwrap();
        assert_eq!((table.pois[0].bold, table.pois[0].shadow), (false, true));
    }

    #[test]
    fn parses_pois() {
        let table = WorldMapTable::parse(MAPINFO, LOCALINFO).unwrap();
        assert_eq!(table.pois.len(), 2);

        let city_poi = &table.pois[0];
        assert_eq!(city_poi.map_id, 1);
        assert_eq!(city_poi.region, None);
        let jangan = table.map(1).unwrap();
        assert_eq!(city_poi.map_px(jangan), Vec2::new(413.0, 459.0));

        let button = &table.pois[1];
        assert_eq!(button.map_id, 0);
        assert_eq!(button.link_map, Some(1));
        assert!(matches!(&button.kind, PoiKind::Icon(path) if path.ends_with("city_jangan.ddj")));
        // region 167x98's NW corner is ((167-46)*32, (114-99)*32) = (3872, 480)
        // on the 32-px-per-region world map; + the (16, 2) pixel offset
        let world = table.map(0).unwrap();
        assert_eq!(button.map_px(world), Vec2::new(3888.0, 482.0));
    }
}
