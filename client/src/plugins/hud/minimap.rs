//! Minimap (top-right): a 3x3 grid of per-region terrain tiles centered on
//! the player, entity dots, an area-name/coordinate readout and zoom buttons.
//!
//! Idea: the layout is hand-transcribed from the vanilla
//! `Media.pk2/resinfo/ifminimap.txt` (like the mini-info panel transcribes
//! ifplayerminiinfo.txt), uniformly scaled. The map is drawn in two clipped
//! bands that together approximate the frame's round hole, because the
//! `mm_window.ddj` frame is NOT an opaque plate (see `VIEWPORT_BANDS`).
//! Terrain tiles are `minimap/{x}x{z}.ddj`,
//! one 256px image per 1920-unit region, re-pointed when the player crosses a
//! region border; dots and tile offsets are recomputed per frame from the SRO
//! world positions (mind the mirrored render X, see `world_origin`).
//!
//! The tile/dot/arrow children carry per-frame-written absolute positions, so
//! they are spawned programmatically ([`populate_minimap_viewport`]) instead
//! of via bsn; sibling paint order inside the viewport is fixed with `ZIndex`
//! (tiles 0, dots 1, player arrow 2).

use bevy::asset::LoadState;
use bevy::log::warn_once;
use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui::{Overflow, UiTargetCamera, UiTransform};
use bevy::ui_widgets::Activate;

use crate::assets::dof::DofAsset;
use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::textdata::worldmap::DUNGEON_CENTER_REGION;
use crate::assets::FontAssets;
use crate::plugins::assets::sro::MediaArchive;
use crate::plugins::dungeon::ActiveDungeon;
use crate::plugins::hud::game_window::scaled;
use crate::plugins::hud::layer;
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::world_anchor::move_ui_node;
use crate::plugins::hud::world_map::model::{MapMarkers, MarkerKind};
use crate::plugins::net::entities::{DisplayName, RemoteEntity, UniqueMonster};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;
use crate::plugins::ui_v2::style::ImageButtonStyle;
use crate::plugins::ui_v2::widgets::{image_button, label};
use crate::plugins::world_origin::WorldOrigin;
use crate::util::region::{displayed_coords, region_id, world_to_du, REGION_SIZE};

// --- Layout constants (resinfo/ifminimap.txt, window space) -----------------

/// Window placement, verbatim from `resinfo/ginterface.txt:807`
/// (`GDR_MINIMAP:CIFMinimap`, ID 10): `Rect=RECT,"892,6,140,184"`, authored
/// against the vanilla 1024x768 canvas. 892 + 140 = 1032, so the window
/// overhangs the right screen edge by 8px — harmless, because mm_window.ddj's
/// rightmost 11 columns are fully transparent, so visible art still ends at
/// x=1020. Anchored from the right to preserve that overhang at any
/// resolution.
const WINDOW_RECT: (f32, f32, f32, f32) = (892.0, 6.0, 140.0, 184.0);
/// Width of the design canvas the resinfo rects are authored against.
const DESIGN_SCREEN_W: f32 = 1024.0;

/// mm_window.ddj frame art size (= the window rect's extent).
const FRAME_W: f32 = WINDOW_RECT.2;
const FRAME_H: f32 = WINDOW_RECT.3;
/// Top and right screen margins in unscaled px; the right one is negative,
/// which is the 8px overhang described above.
const WINDOW_TOP: f32 = WINDOW_RECT.1;
const WINDOW_RIGHT: f32 = DESIGN_SCREEN_W - WINDOW_RECT.0 - WINDOW_RECT.2;

// Element rects (x, y, w, h) in window space, verbatim from the resinfo.
const VIEWPORT_RECT: (f32, f32, f32, f32) = (14.0, 57.0, 105.0, 105.0);

// --- The round mask ---------------------------------------------------------
//
// Every number in this block is counted on the shipped art itself
// (`interface/minimap/mm_window.ddj` and `mm_alpha.ddj`, both uncompressed
// A1R5G5B5, so "transparent" is one bit per pixel), not taken on trust.
//
// The map area is a square and the frame drawn on top is not an opaque plate
// with a hole: `mm_window.ddj` is transparent over 13811 of its 25760 px,
// because its outer silhouette is round too. Inside the viewport rect the
// frame is transparent at 210 px that are not part of the map disc, all of
// them in rows 145..161 where the round silhouette curves back inside the
// square — so the map leaks past the ring in the bottom corners.
//
// bevy cannot clip a circle: `CalculatedClip` is a `Rect`, and `BorderRadius`
// only rounds a node's own surface, never its children, so a rounded viewport
// would leave the nine tile children square. An overlay cannot help either:
// the leaking pixels sit outside the window silhouette, where the world must
// show through.
//
// What the art offers instead is an exact two-rectangle cover. `mm_alpha.ddj`
// (104x104, 7999 opaque px) matches the frame's hole at offset (14,58) with
// zero differing pixels, so the disc is 101x101 at (14,58). Rows 57..145 of
// the square carry no leaking pixel at all, and rows 145..159 need only
// x 29..100 to hold every disc pixel while touching no leaking one. Both
// rects come from the alpha channel, so neither number is invented.
const VIEWPORT_BANDS: [(f32, f32, f32, f32); 2] =
    [(14.0, 57.0, 105.0, 88.0), (29.0, 145.0, 71.0, 14.0)];
/// The disc the two bands cover, in frame space: centre and radius of
/// `mm_alpha.ddj`'s opaque area (101x101 at (14,58)). Used to cull markers, so
/// a dot can never land on one of the 210 leaking pixels.
const DISC_CENTER: (f32, f32) = (64.0, 108.0);
const DISC_RADIUS: f32 = 50.5;
/// The markers (dots, party signs, player arrow) live in one node spanning the
/// whole disc, clipped to the square: 57..159 is where the disc has pixels.
const MARKER_LAYER_RECT: (f32, f32, f32, f32) = (14.0, 57.0, 105.0, 102.0);
const AREA_NAME_RECT: (f32, f32, f32, f32) = (12.0, 9.0, 104.0, 12.0);
// `GDR_MINIMAP_TEXT_POS_X` (ifminimap.txt:63) and `..._TEXT_POS_Y` (:44): the
// original labels the second readout **Y**, though it carries world Z.
const POS_X_RECT: (f32, f32, f32, f32) = (8.0, 32.0, 56.0, 11.0);
const POS_Z_RECT: (f32, f32, f32, f32) = (67.0, 32.0, 56.0, 11.0);
const ZOOM_IN_RECT: (f32, f32, f32, f32) = (107.0, 136.0, 20.0, 20.0);
const ZOOM_OUT_RECT: (f32, f32, f32, f32) = (90.0, 152.0, 20.0, 20.0);
const MAP_BUTTON_RECT: (f32, f32, f32, f32) = (99.0, 47.0, 24.0, 24.0);
/// `GDR_MINIMAP_DUNGEON_FLOOR_INFO` — the floor badge shown inside dungeons.
const FLOOR_BADGE_RECT: (f32, f32, f32, f32) = (1.0, 42.0, 32.0, 32.0);

const FRAME_TEXTURE: &str = "media://interface/minimap/mm_window.ddj";
const SIGN_CHARACTER: &str = "media://interface/minimap/mm_sign_character.ddj";
const SIGN_MONSTER: &str = "media://interface/minimap/mm_sign_monster.ddj";
const SIGN_NPC: &str = "media://interface/minimap/mm_sign_npc.ddj";
const SIGN_OTHER_PLAYER: &str = "media://interface/minimap/mm_sign_otherplayer.ddj";
const SIGN_UNIQUE: &str = "media://interface/minimap/mm_sign_unique.ddj";
/// The party pair, both previously unused art (`docs/re/ui/hud-minimap.md`
/// §4 lists 13 sign textures, 8 of them undrawn). Sizes are the DDS headers'
/// in the user's own PK2: the dot is 8x8 like every other dot, the arrow 16x16
/// like `mm_sign_character`.
const SIGN_PARTY: &str = "media://interface/minimap/mm_sign_party.ddj";
const SIGN_PARTY_ARROW: &str = "media://interface/minimap/mm_sign_partyarrow.ddj";
/// The quest-mark pair, from the same undrawn set, and drawn at *their* own
/// DDS header sizes rather than the party pair's: the user's PK2 has
/// `mm_sign_questnpc.ddj` at 16x16 and `mm_sign_questarrow.ddj` at 32x32,
/// twice the party dot and arrow. Fed by `0x30D6` (`net::quest`).
const SIGN_QUEST: &str = "media://interface/minimap/mm_sign_questnpc.ddj";
const SIGN_QUEST_ARROW: &str = "media://interface/minimap/mm_sign_questarrow.ddj";
/// The pair for who is in the player's academy: a dot as large as the others, and
/// an arrow as large as the quest's.
const SIGN_ACADEMY: &str = "media://interface/minimap/mm_sign_apprenticeship.ddj";
const SIGN_ACADEMY_ARROW: &str = "media://interface/minimap/mm_sign_apprenticeshiparrow.ddj";

/// Sign art sizes (window-space px): 8x8 dots, 12x12 unique, 16x16 arrow.
const DOT_SIZE: f32 = 8.0;
const UNIQUE_DOT_SIZE: f32 = 12.0;
const ARROW_SIZE: f32 = 16.0;
/// The quest signs' own DDS header sizes (see [`SIGN_QUEST`]).
const QUEST_SIGN_SIZE: f32 = 16.0;
const QUEST_ARROW_SIZE: f32 = 32.0;
const ACADEMY_ARROW_SIZE: f32 = 32.0;

/// AREA_NAME FontColor from the resinfo (ARGB 255,239,218,164).
const AREA_NAME_COLOR: Color = Color::srgb_u8(239, 218, 164);
/// One size for all four readouts, and it is the tree's. Every text block here
/// carries `FontIndex=0` — `GDR_MINIMAP_TEXT_AREANAME` (`ifminimap.txt:82`,
/// index on `:88`), `_TEXT_POS_X`/`_Y` (`:63,44`, indices on `:69,50`) and
/// `_DUNGEON_FLOOR_INFO` (`:6`, index on `:12`) — and slot 0 of the ladder is
/// 12 px ([`font_index_px`]). `hud-minimap.md` §9-U9 called both sizes invented
/// because "the resinfo carries only `FontIndex=0`"; that index *is* the size
/// once the ladder is read, and the area name's own `104x12` rect is exactly one
/// 12 px line. What stays UNKNOWN is the **face**: no font file is bound
/// anywhere in this tree.
///
/// The one thing the data does not corroborate: `_TEXT_POS_X`/`_Y` are `56x11`,
/// the only text rects in the tree shorter than their own line. Nothing clips
/// them, so a coordinate sits a window-space pixel lower than its box.
const TEXT_FONT_SIZE: f32 = font_index_px(0);

/// Map scale steps in window-space px per 1920-unit region (256 = the tiles'
/// native resolution). The minimum must stay above half the viewport width
/// (52.5) so the 3x3 grid still covers the viewport when the player stands
/// right on a region border.
///
/// UNKNOWN (hud-minimap.md §9-U4): only 256 is data-anchored — it is the
/// tiles' native resolution, so index 2 is 1:1. No PK2 file specifies a zoom
/// step table, so the other four steps and the default index are invented.
const ZOOM_LEVELS: [f32; 5] = [64.0, 128.0, 256.0, 384.0, 512.0];
const DEFAULT_ZOOM_IDX: usize = 2;

const DOT_POOL_SIZE: usize = 64;
/// A separate pool for party signs, sized to the party cap of 8
/// (`PartySetup::capacity()` — 8 when EXP is shared, else 4). They cannot
/// share the entity-dot pool: a member out of view still draws, as a rim
/// arrow, whereas an entity out of view is simply culled.
const PARTY_POOL_SIZE: usize = 8;
/// Sized to the eight distinct quest marks the capture shows one server
/// placing (`packet_dump/0x30d6.log`, 294 bodies / 8 targets).
const QUEST_POOL_SIZE: usize = 8;
/// An academy has room for eight, and the player is one of them.
const ACADEMY_POOL_SIZE: usize = 7;

/// One rim-clamped sign pool: which [`MapMarkers`] kind it draws, how many
/// slots it keeps, and the art with its own draw size.
///
/// Idea: party signs and quest pins are the same job — a marker that stays
/// visible as a rim arrow when it leaves the viewport — differing only in art
/// and slot count, so they share one pool mechanism and this table is the
/// single place that says what is pooled. The sizes are each texture's own
/// DDS header size in the user's PK2, not one shared number.
struct SignPool {
    kind: MarkerKind,
    slots: usize,
    dot: &'static str,
    dot_size: f32,
    arrow: &'static str,
    arrow_size: f32,
}

const SIGN_POOLS: [SignPool; 3] = [
    SignPool {
        kind: MarkerKind::Party,
        slots: PARTY_POOL_SIZE,
        dot: SIGN_PARTY,
        dot_size: DOT_SIZE,
        arrow: SIGN_PARTY_ARROW,
        arrow_size: ARROW_SIZE,
    },
    SignPool {
        kind: MarkerKind::Quest,
        slots: QUEST_POOL_SIZE,
        dot: SIGN_QUEST,
        dot_size: QUEST_SIGN_SIZE,
        arrow: SIGN_QUEST_ARROW,
        arrow_size: QUEST_ARROW_SIZE,
    },
    SignPool {
        kind: MarkerKind::Academy,
        slots: ACADEMY_POOL_SIZE,
        dot: SIGN_ACADEMY,
        dot_size: DOT_SIZE,
        arrow: SIGN_ACADEMY_ARROW,
        arrow_size: ACADEMY_ARROW_SIZE,
    },
];

// --- State ------------------------------------------------------------------

#[derive(Resource, Clone, Debug)]
pub struct MinimapState {
    pub zoom_idx: usize,
    /// Region sector (x, z) the tile grid is currently centered on; `None`
    /// until the first player position is seen.
    pub center_region: Option<(i32, i32)>,
}

impl Default for MinimapState {
    fn default() -> Self {
        Self {
            zoom_idx: DEFAULT_ZOOM_IDX,
            center_region: None,
        }
    }
}

/// Entity-dot sign textures, loaded once at spawn.
#[derive(Resource)]
pub struct MinimapAssets {
    monster: Handle<Image>,
    npc: Handle<Image>,
    other_player: Handle<Image>,
    unique: Handle<Image>,
    /// Per `SIGN_POOLS` entry, its `(dot, arrow)` pair — same order.
    signs: [(Handle<Image>, Handle<Image>); SIGN_POOLS.len()],
}

// --- Markers ----------------------------------------------------------------

#[derive(Component, Default, Clone)]
pub struct MinimapRoot;
/// One clipped map band; its terrain-tile children are added by
/// [`populate_minimap_viewport`]. There are two, indexing [`VIEWPORT_BANDS`]:
/// together they are the round map hole, which a single rect cannot be.
#[derive(Component, Default, Clone)]
pub struct MinimapViewport {
    pub band: usize,
}
/// The clipped square the markers (dots, party signs, player arrow) live in.
/// Separate from the tile bands because the markers are culled to the disc in
/// code and would otherwise have to be drawn once per band.
#[derive(Component, Default, Clone)]
pub struct MinimapMarkerLayer;
/// Marks a viewport or marker layer whose children have been populated.
#[derive(Component)]
pub struct MinimapViewportReady;
/// One of the 3x3 terrain tile slots, at grid offset (dx, dz) from the
/// player's region, in the band it was spawned into.
#[derive(Component)]
pub struct MinimapTile {
    dx: i8,
    dz: i8,
    band: usize,
}
/// One slot of the entity-dot pool.
#[derive(Component)]
pub struct MinimapDot;
/// One slot of a sign pool, for the kind it was spawned for. Separate from
/// [`MinimapDot`] because a party member or quest target outside the viewport
/// still draws (clamped to the rim as an arrow) instead of being culled.
#[derive(Component)]
pub struct MinimapMarkerSign(
    /// Index into `SIGN_POOLS` — the pool this slot was spawned for.
    pub usize,
);
#[derive(Component)]
pub struct MinimapArrow;
#[derive(Component, Default, Clone)]
pub struct MinimapAreaText;
#[derive(Component, Default, Clone)]
pub struct MinimapPosXText;
#[derive(Component, Default, Clone)]
pub struct MinimapPosZText;
/// The dungeon floor badge art (`mm_dungeonfloor.ddj`), hidden outside
/// dungeons.
#[derive(Component, Default, Clone)]
pub struct MinimapFloorBadge;
/// The floor-number text on the badge (`1F` / `B3`).
#[derive(Component, Default, Clone)]
pub struct MinimapFloorText;

// --- Dungeon floor context --------------------------------------------------

/// Present while the minimap should draw dungeon floor tiles instead of the
/// overworld grid. Kept in sync by [`sync_minimap_dungeon_context`].
#[derive(Resource, Clone, PartialEq)]
pub struct MinimapDungeonContext {
    pub region_id: u16,
    /// Lowercased floor label of the player's current block — the
    /// `minimap_d` tile filename stem.
    pub floor: String,
    /// `minimap_d/<group>` directory holding the floor's tiles; `None` when
    /// the archive ships none (tiles hide, fail-soft).
    pub group: Option<String>,
    /// `(basement, number)` for the badge, from the Dungeonmap rows.
    pub floor_number: Option<(bool, u32)>,
}

/// Floor-string (lowercased) → `minimap_d` group directory, discovered once
/// from the Media archive listing (`minimap_d/<group>/<floor>_<x>x<z>.ddj`).
/// This resolves the `<group>` UNKNOWN of `docs/formats/minimap.md`
/// operationally — the mapping lives nowhere in the data tables, but the
/// archive layout itself is authoritative.
#[derive(Resource, Default)]
pub struct MinimapDungeonGroups(pub std::collections::HashMap<String, String>);

fn build_dungeon_groups(archive: &bevy_pk2::prelude::Archive) -> MinimapDungeonGroups {
    let mut groups = std::collections::HashMap::new();
    for (path, entry) in archive.root.get_all_entries() {
        if !entry.is_file() {
            continue;
        }
        let lower = path.to_string_lossy().replace('\\', "/").to_lowercase();
        let Some(rest) = lower.strip_prefix("minimap_d/") else {
            continue;
        };
        let (Some((group, file)), true) = (rest.split_once('/'), rest.ends_with(".ddj")) else {
            continue;
        };
        // `dh_a01_floor01_127x126.ddj` → floor stem before the `_<x>x<z>`.
        let stem = file.trim_end_matches(".ddj");
        let Some((floor, _coords)) = stem.rsplit_once('_') else {
            continue;
        };
        groups
            .entry(floor.to_string())
            .or_insert_with(|| group.to_string());
    }
    info!(
        "minimap: indexed {} dungeon floor tile sets under minimap_d/",
        groups.len()
    );
    MinimapDungeonGroups(groups)
}

/// Keep [`MinimapDungeonContext`] in sync with the active dungeon and the
/// player's current floor; entering/leaving/floor changes reset the tile
/// grid's center so the tiles re-point.
#[allow(clippy::too_many_arguments)]
pub fn sync_minimap_dungeon_context(
    active: Option<Res<ActiveDungeon>>,
    dofs: Res<Assets<DofAsset>>,
    tables: Res<Tables>,
    media: Option<Res<MediaArchive>>,
    groups: Option<Res<MinimapDungeonGroups>>,
    context: Option<Res<MinimapDungeonContext>>,
    mut state: ResMut<MinimapState>,
    mut commands: Commands,
) {
    let worldmap = &tables.world_map;
    let Some(active) = active else {
        if context.is_some() {
            commands.remove_resource::<MinimapDungeonContext>();
            state.center_region = None;
        }
        return;
    };
    let Some(groups) = groups else {
        // Lazy one-time index; lands as a resource next frame.
        if let Some(media) = media {
            commands.insert_resource(build_dungeon_groups(&media.0));
        }
        return;
    };

    // Current floor: the player's block's floor label; single-floor
    // dungeons without labels fall back to their lone Dungeonmap row.
    let floor = dofs
        .get(&active.dof)
        .and_then(|dof| {
            active
                .current_block
                .and_then(|index| dof.blocks.get(index))
                .and_then(|block| dof.floor_names.get(block.floor_index as usize))
                .map(|name| name.to_lowercase())
        })
        .or_else(|| {
            worldmap.table().and_then(|table| {
                let floors = table.dungeon_floors(active.region_id);
                (floors.len() == 1).then(|| floors[0].floor_string.to_lowercase())
            })
        });
    let Some(floor) = floor else {
        if context.is_some() {
            commands.remove_resource::<MinimapDungeonContext>();
            state.center_region = None;
        }
        return;
    };

    let floor_number = worldmap
        .table()
        .and_then(|table| table.dungeon_floor(active.region_id, &floor))
        .map(|def| (def.basement, def.floor_number));
    let new = MinimapDungeonContext {
        region_id: active.region_id,
        group: groups.0.get(&floor).cloned(),
        floor,
        floor_number,
    };
    if context.as_deref() != Some(&new) {
        state.center_region = None;
        commands.insert_resource(new);
    }
}

/// Show the floor badge + number while a dungeon floor is displayed.
pub fn update_minimap_floor_badge(
    context: Option<Res<MinimapDungeonContext>>,
    mut badges: Query<&mut Visibility, (With<MinimapFloorBadge>, Without<MinimapFloorText>)>,
    mut texts: Query<(&mut Text, &mut Visibility), With<MinimapFloorText>>,
) {
    let target = if context.is_some() {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut visibility in badges.iter_mut() {
        if *visibility != target {
            *visibility = target;
        }
    }
    let label = context
        .as_ref()
        .map(|ctx| match ctx.floor_number {
            Some((true, n)) => format!("B{n}"),
            Some((false, n)) => format!("{n}F"),
            // No Dungeonmap row (e.g. donwhang_event): derive from the
            // floor string's trailing digits, else stay blank.
            None => ctx
                .floor
                .rsplit(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|digits| digits.parse::<u32>().ok())
                .map(|n| format!("{n}F"))
                .unwrap_or_default(),
        })
        .unwrap_or_default();
    for (mut text, mut visibility) in texts.iter_mut() {
        if text.0 != label {
            text.0 = label.clone();
        }
        if *visibility != target {
            *visibility = target;
        }
    }
}

// --- Spawn / cleanup --------------------------------------------------------

pub fn spawn_minimap(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    mut state: ResMut<MinimapState>,
    cam_query: Query<Entity, With<Camera2d>>,
) {
    let Some(camera) = cam_query.iter().next() else {
        warn!("no 2d camera found for the minimap");
        return;
    };

    // fresh session state (re-entry must re-point the tile grid)
    *state = MinimapState::default();

    commands.insert_resource(MinimapAssets {
        monster: asset_server.load(SIGN_MONSTER),
        npc: asset_server.load(SIGN_NPC),
        other_player: asset_server.load(SIGN_OTHER_PLAYER),
        unique: asset_server.load(SIGN_UNIQUE),
        signs: SIGN_POOLS.map(|pool| (asset_server.load(pool.dot), asset_server.load(pool.arrow))),
    });

    commands
        .spawn_scene(minimap(&asset_server, &fonts))
        .insert(UiTargetCamera(camera));
}

pub fn cleanup_minimap(mut commands: Commands, roots: Query<Entity, With<MinimapRoot>>) {
    for entity in roots.iter() {
        commands.entity(entity).despawn();
    }
    commands.remove_resource::<MinimapAssets>();
}

fn minimap(asset_server: &AssetServer, fonts: &FontAssets) -> impl Scene {
    let frame: Handle<Image> = asset_server.load(FRAME_TEXTURE);
    let floor_badge: Handle<Image> =
        asset_server.load("media://interface/minimap/mm_dungeonfloor.ddj");
    let zoom_in_style = button_style(asset_server, "mm_zoomin");
    let zoom_out_style = button_style(asset_server, "mm_zoomout");
    let map_button_style = button_style(asset_server, "mm_map_button");

    let area_font = fonts.nine.clone();
    let x_font = fonts.nine.clone();
    let z_font = fonts.nine.clone();
    let floor_font = fonts.nine.clone();

    let s = hud_scale();
    let (b0_l, b0_t, b0_w, b0_h) = scaled(VIEWPORT_BANDS[0], s);
    let (b1_l, b1_t, b1_w, b1_h) = scaled(VIEWPORT_BANDS[1], s);
    let (ml_l, ml_t, ml_w, ml_h) = scaled(MARKER_LAYER_RECT, s);
    let (an_l, an_t, an_w, an_h) = scaled(AREA_NAME_RECT, s);
    let (px_l, px_t, px_w, px_h) = scaled(POS_X_RECT, s);
    let (pz_l, pz_t, pz_w, pz_h) = scaled(POS_Z_RECT, s);
    let (zi_l, zi_t, zi_w, zi_h) = scaled(ZOOM_IN_RECT, s);
    let (zo_l, zo_t, zo_w, zo_h) = scaled(ZOOM_OUT_RECT, s);
    let (mb_l, mb_t, mb_w, mb_h) = scaled(MAP_BUTTON_RECT, s);
    let (fb_l, fb_t, fb_w, fb_h) = scaled(FLOOR_BADGE_RECT, s);
    // One value for all four readouts: rounded to a whole pixel (`scale::text_px`)
    // and used as *both* the font size and the line box, so the glyphs sit on the
    // pixel grid and the line is the authored one.
    let text_size = text_px(TEXT_FONT_SIZE, s);

    bsn! {
        MinimapRoot
        Name("Minimap")
        Node {
            position_type: PositionType::Absolute,
            top: px(WINDOW_TOP * s),
            right: px(WINDOW_RIGHT * s),
            width: px(FRAME_W * s),
            height: px(FRAME_H * s),
        }
        layer::STANDING
        Pickable::IGNORE
        Children [
            // The map, in the two measured bands that add up to the frame's
            // round hole (see VIEWPORT_BANDS). The black backdrop shows where
            // tiles are missing (world edge) or still streaming in.
            MinimapViewport { band: 0 }
            Node {
                position_type: PositionType::Absolute,
                left: px(b0_l),
                top: px(b0_t),
                width: px(b0_w),
                height: px(b0_h),
                overflow: {Overflow::clip()},
            }
            BackgroundColor(Color::BLACK)
            Pickable::IGNORE
        --
            MinimapViewport { band: 1 }
            Node {
                position_type: PositionType::Absolute,
                left: px(b1_l),
                top: px(b1_t),
                width: px(b1_w),
                height: px(b1_h),
                overflow: {Overflow::clip()},
            }
            BackgroundColor(Color::BLACK)
            Pickable::IGNORE
        --
            // the markers on top of both bands, in one square layer
            MinimapMarkerLayer
            Node {
                position_type: PositionType::Absolute,
                left: px(ml_l),
                top: px(ml_t),
                width: px(ml_w),
                height: px(ml_h),
                overflow: {Overflow::clip()},
            }
            Pickable::IGNORE
        --
            // the frame on top: the ring whose round hole the bands fill
            ImageNode { image: {frame}, image_mode: NodeImageMode::Stretch }
            Node {
                position_type: PositionType::Absolute,
                left: px(0),
                top: px(0),
                width: px(FRAME_W * s),
                height: px(FRAME_H * s),
            }
        --
            // `GDR_MINIMAP_TEXT_AREANAME` is a `CIFStatic`: its text keeps to one
            // line, and a name wider than the field sticks out as far on the left
            // as on the right [F OpenVSRO, e404152d5: `CIFStatic::OnContentChanged`]. A line
            // that is too wide starts at the left edge of its own node, so this
            // one centers it.
            Node {
                position_type: PositionType::Absolute,
                left: px(an_l),
                top: px(an_t),
                width: px(an_w),
                height: px(an_h),
                justify_content: JustifyContent::Center,
            }
            Pickable::IGNORE
            Children [
                @label("", area_font, text_size)
                TextLayout::no_wrap()
                // The field is `104x12` — one line, so the line box is the
                // *same* rounded value as the size (see `font_index_px`'s
                // "One-line boxes" and `scale::text_px`).
                LineHeight::Px(text_size)
                MinimapAreaText
                TextColor({AREA_NAME_COLOR})
            ]
        --
            @label("", x_font, text_size)
            // `56x11`: a pixel under its own line even pinned, which is the
            // tree's tightness, not ours — but 1.2 put it 3.4 px over.
            LineHeight::Px(text_size)
            MinimapPosXText
            TextColor(Color::WHITE)
            Node { position_type: PositionType::Absolute, left: px(px_l), top: px(px_t), width: px(px_w), height: px(px_h) }
        --
            @label("", z_font, text_size)
            LineHeight::Px(text_size)
            MinimapPosZText
            TextColor(Color::WHITE)
            Node { position_type: PositionType::Absolute, left: px(pz_l), top: px(pz_t), width: px(pz_w), height: px(pz_h) }
        --
            @image_button(zoom_in_style, zi_w, zi_h)
            Node { position_type: PositionType::Absolute, left: px(zi_l), top: px(zi_t) }
            on(|_activate: On<Activate>, mut state: ResMut<MinimapState>| {
                state.zoom_idx = (state.zoom_idx + 1).min(ZOOM_LEVELS.len() - 1);
            })
        --
            @image_button(zoom_out_style, zo_w, zo_h)
            Node { position_type: PositionType::Absolute, left: px(zo_l), top: px(zo_t) }
            on(|_activate: On<Activate>, mut state: ResMut<MinimapState>| {
                state.zoom_idx = state.zoom_idx.saturating_sub(1);
            })
        --
            // dungeon floor badge (art + number), shown only inside dungeons
            MinimapFloorBadge
            ImageNode { image: {floor_badge}, image_mode: NodeImageMode::Stretch }
            Node {
                position_type: PositionType::Absolute,
                left: px(fb_l),
                top: px(fb_t),
                width: px(fb_w),
                height: px(fb_h),
            }
            Visibility::Hidden
            Pickable::IGNORE
        --
            // the badge is `32x32`, not a one-line box, so this one keeps bevy's
            // 1.2 line box — only the rounded size is shared
            @label("", floor_font, text_size)
            MinimapFloorText
            TextColor(Color::WHITE)
            Node {
                position_type: PositionType::Absolute,
                left: px(fb_l),
                top: px(fb_t),
                width: px(fb_w),
                height: px(fb_h),
            }
            Visibility::Hidden
        --
            // world-map toggle (same behavior as the M key)
            @image_button(map_button_style, mb_w, mb_h)
            Node { position_type: PositionType::Absolute, left: px(mb_l), top: px(mb_t) }
            on(|_activate: On<Activate>,
                origin: Res<crate::plugins::world_origin::WorldOrigin>,
                tables: Res<Tables>,
                dungeon: Option<Res<MinimapDungeonContext>>,
                player: Query<&Transform, With<Player>>,
                mut state: ResMut<crate::plugins::hud::world_map::model::WorldMapState>| {
                if state.open {
                    state.open = false;
                } else {
                    crate::plugins::hud::world_map::model::open_for_player_region(
                        &origin, &tables.world_map, &player, dungeon.as_deref(), &mut state,
                    );
                }
            })
    ]
    }
}

fn button_style(asset_server: &AssetServer, stem: &str) -> ImageButtonStyle {
    ImageButtonStyle {
        normal: asset_server.load(format!("media://interface/minimap/{stem}.ddj")),
        hover: asset_server.load(format!("media://interface/minimap/{stem}_focus.ddj")),
        press: asset_server.load(format!("media://interface/minimap/{stem}_press.ddj")),
        ..Default::default()
    }
}

/// Add the per-frame-positioned children to a fresh viewport: 9 terrain tile
/// slots, the dot pool and the player arrow. Polling, because the scene's
/// entities only exist after a command flush.
pub fn populate_minimap_viewport(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    viewports: Query<(Entity, &MinimapViewport), Without<MinimapViewportReady>>,
    layers: Query<Entity, (With<MinimapMarkerLayer>, Without<MinimapViewportReady>)>,
) {
    let s = hud_scale();
    let h = VIEWPORT_RECT.2 / 2.0;
    // each band draws the whole 3x3 grid and shows the slice its clip admits
    for (viewport, band) in viewports.iter() {
        let band = band.band;
        commands
            .entity(viewport)
            .insert(MinimapViewportReady)
            .with_children(|parent| {
                for dz in -1..=1i8 {
                    for dx in -1..=1i8 {
                        parent.spawn((
                            MinimapTile { dx, dz, band },
                            ImageNode {
                                image_mode: NodeImageMode::Stretch,
                                ..default()
                            },
                            Node {
                                position_type: PositionType::Absolute,
                                ..default()
                            },
                            Visibility::Hidden,
                            ZIndex(0),
                            Pickable::IGNORE,
                        ));
                    }
                }
            });
    }
    for layer in layers.iter() {
        let arrow: Handle<Image> = asset_server.load(SIGN_CHARACTER);
        commands
            .entity(layer)
            .insert(MinimapViewportReady)
            .with_children(|parent| {
                for _ in 0..DOT_POOL_SIZE {
                    parent.spawn((
                        MinimapDot,
                        ImageNode {
                            image_mode: NodeImageMode::Stretch,
                            ..default()
                        },
                        Node {
                            position_type: PositionType::Absolute,
                            ..default()
                        },
                        Visibility::Hidden,
                        ZIndex(1),
                        Pickable::IGNORE,
                    ));
                }
                for (pool_index, pool) in SIGN_POOLS.iter().enumerate() {
                    for _ in 0..pool.slots {
                        parent.spawn((
                            MinimapMarkerSign(pool_index),
                            ImageNode {
                                image_mode: NodeImageMode::Stretch,
                                ..default()
                            },
                            Node {
                                position_type: PositionType::Absolute,
                                ..default()
                            },
                            // above the entity dots: a party member or quest
                            // target must not be hidden under a monster dot
                            // on the same pixel
                            ZIndex(2),
                            Visibility::Hidden,
                            Pickable::IGNORE,
                        ));
                    }
                }
                parent.spawn((
                    MinimapArrow,
                    ImageNode {
                        image: arrow,
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    },
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px((h - ARROW_SIZE / 2.0) * s),
                        top: Val::Px((h - ARROW_SIZE / 2.0) * s),
                        width: Val::Px(ARROW_SIZE * s),
                        height: Val::Px(ARROW_SIZE * s),
                        ..default()
                    },
                    UiTransform::default(),
                    ZIndex(2),
                    Pickable::IGNORE,
                ));
            });
    }
}

// --- Per-frame updates ------------------------------------------------------

/// Where a band's own origin sits relative to the square viewport's space,
/// so a child positioned in square space can be shifted into the band.
fn band_offset(band: usize) -> (f32, f32) {
    (
        VIEWPORT_BANDS[band].0 - VIEWPORT_RECT.0,
        VIEWPORT_BANDS[band].1 - VIEWPORT_RECT.1,
    )
}

/// Whether a marker of `size` centred at (cx, cy) in the square viewport's
/// space fits wholly inside the measured disc.
///
/// Culling against the disc and not the square is the point: the frame is
/// transparent at 210 px of the square's bottom corners, and anything drawn
/// there hangs outside the round window.
fn marker_inside_disc(cx: f32, cy: f32, size: f32) -> bool {
    let (dcx, dcy) = (
        DISC_CENTER.0 - VIEWPORT_RECT.0,
        DISC_CENTER.1 - VIEWPORT_RECT.1,
    );
    let reach = (DISC_RADIUS - size / 2.0).max(0.0);
    (cx - dcx).powi(2) + (cy - dcy).powi(2) <= reach.powi(2)
}

/// Server-global (gx, gz) of the local player, in world units. The render
/// world mirrors X relative to the region grid (`server_position_to_render`),
/// hence the negation.
fn player_global_xz(origin: &WorldOrigin, transform: &Transform) -> (f32, f32) {
    let sro = origin.to_sro(transform.translation);
    (-sro.x, sro.z)
}

/// Position (and, on a region change, re-point) the 3x3 terrain tiles so the
/// map stays centered on the player. East (+region x) runs right, north
/// (+region z) up.
pub fn update_minimap_tiles(
    mut state: ResMut<MinimapState>,
    origin: Res<WorldOrigin>,
    asset_server: Res<AssetServer>,
    dungeon: Option<Res<MinimapDungeonContext>>,
    player: Query<&Transform, With<Player>>,
    mut tiles: Query<(
        &MinimapTile,
        &mut Node,
        &mut UiTransform,
        &mut ImageNode,
        &mut Visibility,
    )>,
) {
    let Ok(player_tf) = player.single() else {
        return;
    };
    if tiles.is_empty() {
        return;
    }

    let (mut gx, mut gz) = player_global_xz(&origin, player_tf);
    if dungeon.is_some() {
        // Inside a dungeon (gx, gz) are raw dungeon-local coordinates; the
        // minimap_d tile grid lives in a sector space centred on (128,128).
        gx += DUNGEON_CENTER_REGION * REGION_SIZE;
        gz += DUNGEON_CENTER_REGION * REGION_SIZE;
    }
    let xsec = (gx / REGION_SIZE).floor() as i32;
    let ysec = (gz / REGION_SIZE).floor() as i32;
    let repoint = state.center_region != Some((xsec, ysec));
    if repoint {
        state.center_region = Some((xsec, ysec));
    }

    let s = hud_scale();
    let h = VIEWPORT_RECT.2 / 2.0;
    let p = ZOOM_LEVELS[state.zoom_idx];
    let k = p / REGION_SIZE;
    // A dungeon floor with no shipped tile set shows the black backdrop.
    let no_dungeon_tiles = dungeon.as_ref().is_some_and(|ctx| ctx.group.is_none());

    for (tile, mut node, mut ui_transform, mut image, mut visibility) in tiles.iter_mut() {
        let tx = xsec + tile.dx as i32;
        let tz = ysec + tile.dz as i32;
        let in_range = (0..=255).contains(&tx) && (0..=255).contains(&tz) && !no_dungeon_tiles;
        if repoint && in_range {
            let path = match &dungeon {
                Some(ctx) => {
                    let group = ctx.group.as_deref().unwrap_or_default();
                    format!("media://minimap_d/{group}/{}_{tx}x{tz}.ddj", ctx.floor)
                }
                None => format!("media://minimap/{tx}x{tz}.ddj"),
            };
            image.image = asset_server.load(path);
        }

        // tile top edge = its region's north edge. Positions are in the
        // square viewport's space, so a band that starts elsewhere in the
        // frame shifts them by its own origin — both bands then show the same
        // map through different clips. Positioned by UiTransform, not Node
        // left/top: the tiles scroll with every step, and a written Node re-runs
        // the UI layout (`move_ui_node`).
        let (band_x, band_y) = band_offset(tile.band);
        move_ui_node(
            &mut ui_transform,
            Vec2::new(
                (h + (tx as f32 * REGION_SIZE - gx) * k - band_x) * s,
                (h - ((tz + 1) as f32 * REGION_SIZE - gz) * k - band_y) * s,
            ),
        );
        let size = Val::Px(p * s);
        if node.width != size {
            node.width = size;
            node.height = size;
        }

        // hide world-edge tiles and tiles whose image doesn't exist (the
        // viewport's black backdrop shows through)
        let failed = matches!(
            asset_server.get_load_state(&image.image),
            Some(LoadState::Failed(_))
        );
        let target = if in_range && !failed {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *visibility != target {
            *visibility = target;
        }
    }
}

/// The displayed game coordinates — see `util::region` for the scale, the
/// origin sector and what each is sourced from.
pub fn update_minimap_coords(
    origin: Res<WorldOrigin>,
    dungeon: Option<Res<MinimapDungeonContext>>,
    player: Query<&Transform, With<Player>>,
    mut x_texts: Query<&mut Text, (With<MinimapPosXText>, Without<MinimapPosZText>)>,
    mut z_texts: Query<&mut Text, (With<MinimapPosZText>, Without<MinimapPosXText>)>,
) {
    let Ok(player_tf) = player.single() else {
        return;
    };
    let (gx, gz) = player_global_xz(&origin, player_tf);
    // Dungeon-local coordinates display as-is (no overworld origin to count
    // from, see `displayed_coords`).
    let (disp_x, disp_z) = if dungeon.is_some() {
        world_to_du(gx, gz)
    } else {
        displayed_coords(gx, gz)
    };
    let (disp_x, disp_z) = (disp_x.round() as i32, disp_z.round() as i32);

    let set_text = |text: &mut Text, value: String| {
        if text.0 != value {
            text.0 = value;
        }
    };
    for mut text in x_texts.iter_mut() {
        set_text(&mut text, coord_text('X', disp_x));
    }
    for mut text in z_texts.iter_mut() {
        set_text(&mut text, coord_text('Y', disp_z));
    }
}

/// One coordinate readout, e.g. `"X: 6400"`. The second axis is labelled **Y**
/// because the original element is `GDR_MINIMAP_TEXT_POS_Y`
/// (`resinfo/ifminimap.txt:44`), even though the value it shows is world Z.
///
/// UNKNOWN (hud-minimap.md §9-U8): the vanilla separator and sign handling are
/// unconfirmed; this is our own rendering of the same two values.
fn coord_text(axis: char, value: i32) -> String {
    format!("{axis}: {value}")
}

/// Area name of the player's region, from textzonename.txt. Inside a
/// dungeon the dungeon's own region id names the whole interior (textzonename
/// stores dungeon ids in the same u16 space, e.g. 32769 = Donwhang Stone
/// Cave); the sector-derived lookup only applies to the overworld.
pub fn update_minimap_area_name(
    state: Res<MinimapState>,
    dungeon: Option<Res<MinimapDungeonContext>>,
    tables: Res<Tables>,
    mut texts: Query<&mut Text, With<MinimapAreaText>>,
) {
    let zone_names = &tables.zone_names;
    let region = match &dungeon {
        Some(ctx) => ctx.region_id,
        None => {
            let Some((xsec, ysec)) = state.center_region else {
                return;
            };
            // Z is 7 bits wide, so 128..=255 is off the overworld grid —
            // composing it would set the dungeon flag and name this spot
            // after a dungeon. `update_minimap_tiles` gates on 0..=255
            // because its *dungeon* tile space is centred on sector 128;
            // this branch only runs with no dungeon context.
            if !(0..=255).contains(&xsec) || !(0..=127).contains(&ysec) {
                return;
            }
            region_id(xsec as u8, ysec as u8)
        }
    };
    let name = zone_names.name(region).unwrap_or("");
    for mut text in texts.iter_mut() {
        if text.0 != name {
            text.0 = name.to_string();
        }
    }
}

/// Rotate the center arrow to the player's heading. The arrow art points east
/// at zero rotation; `phi` is the server-space heading angle (0 = east,
/// counterclockwise looking down with north up), negated because UI rotation
/// runs clockwise on screen (y down).
pub fn update_minimap_arrow(
    player: Query<&Transform, With<Player>>,
    mut arrows: Query<&mut UiTransform, With<MinimapArrow>>,
) {
    let Ok(player_tf) = player.single() else {
        return;
    };
    // the model faces -Z at identity; un-mirror render X into server space
    let facing = player_tf.rotation * Vec3::NEG_Z;
    let phi = facing.z.atan2(-facing.x);
    let rotation = Rot2::radians(-phi);
    for mut ui_transform in arrows.iter_mut() {
        if ui_transform.rotation != rotation {
            ui_transform.rotation = rotation;
        }
    }
}

/// Project remote entities into the viewport and write them into the dot
/// pool. Decoded from the sign art: monsters red (255,0,0), NPCs blue
/// (65,131,255), other players yellow-green (189,230,0) and uniques purple
/// (156,0,255) at 12x12 — every other dot is 8x8.
pub fn update_minimap_dots(
    state: Res<MinimapState>,
    origin: Res<WorldOrigin>,
    assets: Option<Res<MinimapAssets>>,
    player: Query<&Transform, With<Player>>,
    entities: Query<(&Transform, &RemoteEntity, Has<UniqueMonster>)>,
    mut dots: Query<
        (&mut Node, &mut UiTransform, &mut ImageNode, &mut Visibility),
        With<MinimapDot>,
    >,
) {
    let Some(assets) = assets else {
        return;
    };
    let Ok(player_tf) = player.single() else {
        return;
    };
    let (gx, gz) = player_global_xz(&origin, player_tf);

    let s = hud_scale();
    let h = VIEWPORT_RECT.2 / 2.0;
    let k = ZOOM_LEVELS[state.zoom_idx] / REGION_SIZE;

    let mut visible: Vec<(f32, f32, f32, Handle<Image>)> = Vec::new();
    for (transform, kind, unique) in entities.iter() {
        let (image, size) = match kind {
            RemoteEntity::Item => continue,
            RemoteEntity::Monster if unique => (assets.unique.clone(), UNIQUE_DOT_SIZE),
            RemoteEntity::Monster => (assets.monster.clone(), DOT_SIZE),
            RemoteEntity::Npc => (assets.npc.clone(), DOT_SIZE),
            RemoteEntity::Player => (assets.other_player.clone(), DOT_SIZE),
        };
        let sro = origin.to_sro(transform.translation);
        let (ex, ez) = (-sro.x, sro.z);
        let cx = h + (ex - gx) * k;
        let cy = h - (ez - gz) * k;
        if !marker_inside_disc(cx, cy, size) {
            continue;
        }
        visible.push((cx, cy, size, image));
        if visible.len() > DOT_POOL_SIZE {
            warn_once!("minimap: more than {DOT_POOL_SIZE} entities in view, dropping overflow");
            break;
        }
    }

    let mut pending = visible.into_iter();
    for (mut node, mut ui_transform, mut image_node, mut visibility) in dots.iter_mut() {
        match pending.next() {
            Some((cx, cy, size, image)) => {
                move_ui_node(
                    &mut ui_transform,
                    Vec2::new((cx - size / 2.0) * s, (cy - size / 2.0) * s),
                );
                let px_size = Val::Px(size * s);
                if node.width != px_size {
                    node.width = px_size;
                    node.height = px_size;
                }
                if image_node.image != image {
                    image_node.image = image;
                }
                if *visibility != Visibility::Inherited {
                    *visibility = Visibility::Inherited;
                }
            }
            None => {
                if *visibility != Visibility::Hidden {
                    *visibility = Visibility::Hidden;
                }
            }
        }
    }
}

/// Where one pooled marker sign draws inside the round viewport.
///
/// Idea: a pooled sign is not an entity dot. An entity outside the hole is
/// simply culled, but a party member or quest target out of view is the case
/// the player most wants to see — which is what `mm_sign_partyarrow.ddj` and
/// `mm_sign_questarrow.ddj` exist for. The RE doc reads the four `*arrow`
/// sign textures as "rim-clamped direction indicators for off-map targets"
/// (`docs/re/ui/hud-minimap.md` §4, `[S]`), and that is what this implements:
/// inside the hole the dot at the true position, outside it the arrow pushed
/// back onto the rim along the same bearing, rotated to point at the target.
///
/// `radius` is the hole's radius; `pool` supplies the two art sizes, which
/// differ per kind. Both returned coordinates are viewport-space centres, like
/// [`update_minimap_dots`] produces.
fn marker_sign_placement(dx: f32, dy: f32, radius: f32, pool: &SignPool) -> MarkerSignPlacement {
    let distance = (dx * dx + dy * dy).sqrt();
    // Half the arrow, so a rim-clamped arrow sits fully inside the hole
    // instead of half-way under the frame ring.
    let rim = (radius - pool.arrow_size / 2.0).max(0.0);
    if distance <= rim {
        return MarkerSignPlacement {
            dx,
            dy,
            size: pool.dot_size,
            arrow: false,
            rotation: 0.0,
        };
    }
    // distance > rim >= 0 here, so it is never zero and the scale is finite.
    let scale = rim / distance;
    MarkerSignPlacement {
        dx: dx * scale,
        dy: dy * scale,
        size: pool.arrow_size,
        arrow: true,
        // Screen y grows downward, so the bearing is measured against -dy.
        rotation: dx.atan2(-dy),
    }
}

/// Result of [`marker_sign_placement`], in viewport-space offsets from centre.
#[derive(Clone, Copy, Debug, PartialEq)]
struct MarkerSignPlacement {
    dx: f32,
    dy: f32,
    size: f32,
    arrow: bool,
    rotation: f32,
}

/// Draw the pooled [`MapMarkers`] kinds on the minimap — the party roster
/// (EP-14.4), that of the academy and the server's quest marks (`0x30D6`).
///
/// Positions come from `world_map::model`, which folds `PartyRoster`,
/// `AcademyRoster` and `QuestMarks` into `MapMarkers` in the minimap's own
/// mirrored-X global convention (`(-sro.x, sro.z)`), including the rule that a member or target
/// inside a dungeon has no overworld position and is skipped. Which kinds draw
/// here, and with what art, is `SIGN_POOLS`; a kind without a pool (the
/// teleporter pins) stays a world-map-only layer.
///
/// **With one deliberate exception**: a member who is spawned near us is drawn
/// from their live `Transform` instead. The roster's position is only as fresh
/// as the last 0x3864 position delta — every few seconds — so a member standing
/// beside you visibly lagged their own character. The world map keeps the
/// throttled fold, so the two maps *can* now disagree by a few metres for
/// in-range members; that is the trade, and it is the right way round, because
/// the minimap is the one you read while moving.
///
/// The local player is not among these: 0x3065 sends the *whole* party, so the
/// player is one of its members, and a party sign under their own centre arrow
/// would be a duplicate. That filtering now happens once at the producer
/// (`world_map::model::party_markers`) rather than here — the world map needed
/// it too, and two copies of the same rule is one to forget.
pub fn update_minimap_marker_signs(
    state: Res<MinimapState>,
    origin: Res<WorldOrigin>,
    assets: Option<Res<MinimapAssets>>,
    markers: Option<Res<MapMarkers>>,
    player: Query<&Transform, With<Player>>,
    nearby: Query<(&DisplayName, &Transform), (With<RemoteEntity>, Without<Player>)>,
    mut signs: Query<(
        &MinimapMarkerSign,
        &mut Node,
        &mut ImageNode,
        &mut UiTransform,
        &mut Visibility,
    )>,
) {
    let (Some(assets), Some(markers)) = (assets, markers) else {
        return;
    };
    let Ok(player_tf) = player.single() else {
        return;
    };
    let (gx, gz) = player_global_xz(&origin, player_tf);

    let s = hud_scale();
    let h = VIEWPORT_RECT.2 / 2.0;
    let k = ZOOM_LEVELS[state.zoom_idx] / REGION_SIZE;

    // One queue per pool, in SIGN_POOLS order; a slot takes from its own.
    let mut queues: [Vec<MarkerSignPlacement>; SIGN_POOLS.len()] =
        std::array::from_fn(|_| Vec::new());
    for (pool_index, pool) in SIGN_POOLS.iter().enumerate() {
        for marker in markers.0.iter().filter(|m| m.kind == pool.kind) {
            if queues[pool_index].len() >= pool.slots {
                break;
            }
            // A member of the party or the academy: prefer a LIVE position
            // when it is spawned near us. The roster's position only moves when
            // the server pushes a 0x3864 type-6 kind-0x20 delta, every few
            // seconds, and that of the academy rarer still — which is why the
            // dot visibly trailed a member standing right beside you while your
            // own arrow moved smoothly. The join is the name, the same one the
            // producer uses to leave the local player out. A quest mark is a
            // fixed target and has nothing live to prefer.
            let (mx, mz) = if pool.kind != MarkerKind::Quest {
                nearby
                    .iter()
                    .find(|(name, _)| name.0 == marker.name)
                    .map(|(_, transform)| player_global_xz(&origin, transform))
                    .unwrap_or((marker.gx, marker.gz))
            } else {
                (marker.gx, marker.gz)
            };
            queues[pool_index].push(marker_sign_placement(
                (mx - gx) * k,
                -(mz - gz) * k,
                h,
                pool,
            ));
        }
    }

    let mut pending = queues.map(|queue| queue.into_iter());
    for (slot, mut node, mut image_node, mut ui_transform, mut visibility) in signs.iter_mut() {
        let Some(placement) = pending[slot.0].next() else {
            if *visibility != Visibility::Hidden {
                *visibility = Visibility::Hidden;
            }
            continue;
        };
        move_ui_node(
            &mut ui_transform,
            Vec2::new(
                (h + placement.dx - placement.size / 2.0) * s,
                (h + placement.dy - placement.size / 2.0) * s,
            ),
        );
        let px_size = Val::Px(placement.size * s);
        if node.width != px_size {
            node.width = px_size;
            node.height = px_size;
        }
        let (dot, arrow) = &assets.signs[slot.0];
        let image = if placement.arrow {
            arrow.clone()
        } else {
            dot.clone()
        };
        if image_node.image != image {
            image_node.image = image;
        }
        // The dot is round and must not spin with the bearing.
        let rotation = Rot2::radians(if placement.arrow {
            placement.rotation
        } else {
            0.0
        });
        if ui_transform.rotation != rotation {
            ui_transform.rotation = rotation;
        }
        if *visibility != Visibility::Inherited {
            *visibility = Visibility::Inherited;
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::scene::ScenePlugin;
    use bevy::ui::{ComputedNode, UiGlobalTransform};

    use super::*;
    use crate::plugins::hud::window_smoke::layout_app;

    /// EP-14.4: a member inside the hole is a dot at their true offset; one
    /// outside is the arrow, clamped to the rim on the same bearing. The
    /// clamp uses `radius - arrow_size/2` so the arrow sits fully inside the
    /// hole rather than half under the frame ring. Measured on the party pool
    /// (`SIGN_POOLS[0]`), whose arrow is 16x16.
    #[test]
    fn a_party_member_out_of_view_becomes_a_rim_arrow_on_the_same_bearing() {
        let h = VIEWPORT_RECT.2 / 2.0;
        let rim = h - ARROW_SIZE / 2.0;

        // well inside: the plain dot, untouched position, no rotation
        let inside = marker_sign_placement(10.0, -4.0, h, &SIGN_POOLS[0]);
        assert!(!inside.arrow);
        assert_eq!((inside.dx, inside.dy), (10.0, -4.0));
        assert_eq!(inside.size, DOT_SIZE);
        assert_eq!(inside.rotation, 0.0);

        // far away due north: clamped to the rim, still due north
        let north = marker_sign_placement(0.0, -10_000.0, h, &SIGN_POOLS[0]);
        assert!(north.arrow);
        assert_eq!(north.size, ARROW_SIZE);
        assert!((north.dx.abs()) < 1e-3);
        assert!(
            (north.dy + rim).abs() < 1e-3,
            "dy {} vs -rim {}",
            north.dy,
            -rim
        );
        // and it never overruns the hole
        assert!((north.dx.powi(2) + north.dy.powi(2)).sqrt() <= h - ARROW_SIZE / 2.0 + 1e-3);

        // the bearing survives the clamp: direction is preserved exactly
        let (dx, dy) = (300.0, 400.0);
        let far = marker_sign_placement(dx, dy, h, &SIGN_POOLS[0]);
        assert!(far.arrow);
        assert!((far.dx / far.dy - dx / dy).abs() < 1e-4);
        assert!(((far.dx.powi(2) + far.dy.powi(2)).sqrt() - rim).abs() < 1e-3);
    }

    /// Screen y grows downward, so a member due north must rotate to 0 and one
    /// due east to +90 degrees. Getting the sign wrong points every arrow the
    /// wrong way, which no compile error catches.
    #[test]
    fn the_arrow_rotation_follows_screen_space_not_world_space() {
        let h = VIEWPORT_RECT.2 / 2.0;
        let north = marker_sign_placement(0.0, -1000.0, h, &SIGN_POOLS[0]);
        assert!(north.rotation.abs() < 1e-4, "north {}", north.rotation);
        let east = marker_sign_placement(1000.0, 0.0, h, &SIGN_POOLS[0]);
        assert!(
            (east.rotation - std::f32::consts::FRAC_PI_2).abs() < 1e-4,
            "east {}",
            east.rotation
        );
        let south = marker_sign_placement(0.0, 1000.0, h, &SIGN_POOLS[0]);
        assert!((south.rotation.abs() - std::f32::consts::PI).abs() < 1e-4);
    }

    /// The party pool is the party cap, and the party art is the pair the RE
    /// doc lists as unused — both sizes are the DDS headers in the user's PK2.
    #[test]
    fn the_party_pool_and_art_match_the_data() {
        // PartySetup::capacity() is 8 when EXP is shared, else 4
        assert_eq!(PARTY_POOL_SIZE, 8);
        assert_eq!(SIGN_PARTY, "media://interface/minimap/mm_sign_party.ddj");
        assert_eq!(
            SIGN_PARTY_ARROW,
            "media://interface/minimap/mm_sign_partyarrow.ddj"
        );
        // mm_sign_party.ddj is 8x8 like every other dot; partyarrow 16x16
        // like mm_sign_character.
        assert_eq!(DOT_SIZE, 8.0);
        assert_eq!(ARROW_SIZE, 16.0);
    }

    /// The quest signs are drawn at their own DDS header sizes, not the party
    /// pair's: `mm_sign_questnpc.ddj` is 16x16 and `mm_sign_questarrow.ddj`
    /// 32x32 in the user's PK2, twice the party dot and arrow. Reusing the
    /// party numbers would halve both and no compile error would say so.
    #[test]
    fn the_quest_pool_draws_its_art_at_its_own_size() {
        let quest = &SIGN_POOLS[1];
        assert_eq!(quest.kind, MarkerKind::Quest);
        assert_eq!((quest.dot_size, quest.arrow_size), (16.0, 32.0));
        assert_eq!((DOT_SIZE, ARROW_SIZE), (8.0, 16.0), "the party pair");

        // the bigger arrow clamps to a smaller rim, so it still fits the hole
        let h = VIEWPORT_RECT.2 / 2.0;
        let far = marker_sign_placement(0.0, -10_000.0, h, quest);
        assert!(far.arrow);
        assert_eq!(far.size, 32.0);
        assert!((far.dy.abs() - (h - 16.0)).abs() < 1e-3, "dy {}", far.dy);
    }

    /// `mm_sign_apprenticeship.ddj` is 8x8 and its arrow 32x32 in the user's PK2.
    #[test]
    fn the_academy_pool_draws_its_art_at_its_own_size() {
        let academy = &SIGN_POOLS[2];
        assert_eq!(academy.kind, MarkerKind::Academy);
        assert_eq!((academy.dot_size, academy.arrow_size), (8.0, 32.0));
    }

    /// The window placement is a transcription of the v1.188 resinfo, so pin it
    /// to the cited bytes: it previously drifted to a hand-picked `(4, 4)`
    /// top-right margin (issue #305).
    #[test]
    fn window_anchor_matches_the_ginterface_rect() {
        // resinfo/ginterface.txt:807 — GDR_MINIMAP:CIFMinimap, ID 10.
        assert_eq!(WINDOW_RECT, (892.0, 6.0, 140.0, 184.0));
        assert_eq!((FRAME_W, FRAME_H), (140.0, 184.0));
        assert_eq!(WINDOW_TOP, 6.0);
        // 1024 - (892 + 140) = -8: the vanilla window overhangs the right edge.
        assert_eq!(WINDOW_RIGHT, -8.0);
    }

    /// Every element rect is byte-exact against `resinfo/ifminimap.txt`; the
    /// cited line is the element's block header.
    #[test]
    fn element_rects_match_ifminimap() {
        assert_eq!(VIEWPORT_RECT, (14.0, 57.0, 105.0, 105.0)); // :139 _ALPHA
        assert_eq!(AREA_NAME_RECT, (12.0, 9.0, 104.0, 12.0)); // :82 _TEXT_AREANAME
        assert_eq!(POS_X_RECT, (8.0, 32.0, 56.0, 11.0)); // :63 _TEXT_POS_X
        assert_eq!(POS_Z_RECT, (67.0, 32.0, 56.0, 11.0)); // :44 _TEXT_POS_Y
        assert_eq!(ZOOM_IN_RECT, (107.0, 136.0, 20.0, 20.0)); // :120 _ZOOMIN
        assert_eq!(ZOOM_OUT_RECT, (90.0, 152.0, 20.0, 20.0)); // :101 _ZOOMOUT
        assert_eq!(MAP_BUTTON_RECT, (99.0, 47.0, 24.0, 24.0)); // :25 _BTN_TOG_MAP
    }

    /// The readouts' size comes out of the same blocks as their rects, and the
    /// tree corroborates it: the area name's rect is `104x12`, exactly one 12 px
    /// line. §9-U9 called both sizes invented because the blocks "carry only
    /// `FontIndex=0`" — which *is* a size as soon as the ladder is read.
    #[test]
    fn the_readout_size_is_the_trees_font_index() {
        assert_eq!(TEXT_FONT_SIZE, 12.0);
        assert_eq!(TEXT_FONT_SIZE, AREA_NAME_RECT.3);
        // the coordinate boxes are the one pair shorter than their own line
        assert!(POS_X_RECT.3 < TEXT_FONT_SIZE);
        assert_eq!(POS_X_RECT.3, POS_Z_RECT.3);
    }

    /// The line box, not just the size — and both carry the **rounded** value
    /// since the one rounding rule landed (`scale::text_px`).
    ///
    /// Asserted as a *relation* at the two scales the client ships (1.0 and
    /// [`DEFAULT_HUD_SCALE`](crate::plugins::hud::scale::DEFAULT_HUD_SCALE)):
    /// the rounded size and the scaled one-line box are the same number, so the
    /// glyph box is the authored box and sits on the pixel grid. Bevy's default
    /// `RelativeToFont(1.2)` of that size is not — it asks for a fifth more
    /// than the rect has. The two coordinate rects stay a pixel under their
    /// line either way, which is the tree's own tightness.
    ///
    /// `[U]` at other scales: a rect keeps its fraction while the font size is
    /// rounded, so `12 * 1.1 = 13.2` against `round(13.2) = 13`. The two shipped
    /// scales both land on whole numbers, which is why they are the ones pinned.
    #[test]
    fn the_readout_line_box_is_the_authored_box() {
        for s in [1.0, crate::plugins::hud::scale::DEFAULT_HUD_SCALE] {
            let size = text_px(TEXT_FONT_SIZE, s);
            let one_line = scaled(AREA_NAME_RECT, s).3;
            assert_eq!(size, one_line, "the line box is the authored box at {s}");
            assert!(
                size * 1.2 > one_line,
                "bevy's default line box overflows the authored one"
            );
            // the coordinate boxes stay a pixel under their line, pinned or not
            assert!(size > scaled(POS_X_RECT, s).3);
        }
    }

    #[test]
    fn a_name_wider_than_its_field_keeps_to_one_line_over_the_middle_of_it() {
        let (mut app, _) = layout_app(UVec2::new(800, 600));
        app.add_plugins(ScenePlugin)
            .init_resource::<MinimapState>()
            .insert_resource(FontAssets {
                one: Handle::default(),
                two: Handle::default(),
                three: Handle::default(),
                nine: Handle::default(),
            });
        let world = app.world_mut();
        world
            .run_system_cached(spawn_minimap)
            .expect("spawn_minimap failed");
        let mut names = world.query_filtered::<(Entity, &mut Text), With<MinimapAreaText>>();
        let (name, mut text) = names.single_mut(world).expect("one name");
        text.0 = "Entrance-Western China Donwhang".to_string();
        app.update();

        let world = app.world();
        let rect = |entity: Entity| {
            Rect::from_center_size(
                world.get::<UiGlobalTransform>(entity).unwrap().translation,
                world.get::<ComputedNode>(entity).unwrap().size(),
            )
        };
        let field = rect(world.get::<ChildOf>(name).unwrap().parent());
        let name = rect(name);
        assert!(name.width() > field.width(), "{name:?} in {field:?}");
        assert!(
            name.height() < 1.5 * field.height(),
            "{name:?} in {field:?}"
        );
        assert!((name.center().x - field.center().x).abs() <= 1.0);
    }

    /// The second readout is `GDR_MINIMAP_TEXT_POS_Y` (ifminimap.txt:44), so it
    /// is labelled "Y" — it used to emit "Z" after the world-space field name.
    #[test]
    fn coordinate_labels_use_the_original_axis_letters() {
        assert_eq!(coord_text('X', 6400), "X: 6400");
        assert_eq!(coord_text('Y', -70), "Y: -70");
    }

    /// Dot sizes are the sign textures' own dimensions: 8x8 for
    /// monster/npc/otherplayer, 12x12 for unique, 16x16 for the player arrow.
    #[test]
    fn dot_sizes_match_the_sign_art() {
        assert_eq!(DOT_SIZE, 8.0);
        assert_eq!(UNIQUE_DOT_SIZE, 12.0);
        assert_eq!(ARROW_SIZE, 16.0);
    }

    /// True if the frame-space point (x, y) is drawn by one of the map bands.
    fn in_a_band(x: f32, y: f32) -> bool {
        VIEWPORT_BANDS
            .iter()
            .any(|(bx, by, bw, bh)| x >= *bx && x < bx + bw && y >= *by && y < by + bh)
    }

    /// The map used to stick out of the round frame at the bottom corners.
    ///
    /// Two facts counted on the shipped art are pinned here. (1) The disc
    /// `mm_alpha.ddj` cuts is 101x101 at (14,58), i.e. centre (64,108) radius
    /// 50.5 — the bands must draw all of it, or the map would show a chord.
    /// (2) Inside the viewport rect the frame is transparent at 210 px that
    /// are NOT disc: none above row 145, and in rows 145..158 only at columns
    /// x <= 27 or x >= 107. Anything the bands draw there hangs outside the
    /// round window.
    ///
    /// The red control is the old single square (14,57,105,105): the same two
    /// checks run against it below, and the second one fails — which is the
    /// defect. Without it this test would only be asserting that a rectangle
    /// contains itself.
    #[test]
    fn the_map_bands_cover_the_disc_and_nothing_that_leaks_past_the_frame() {
        let old_square = |x: f32, y: f32| {
            x >= VIEWPORT_RECT.0
                && x < VIEWPORT_RECT.0 + VIEWPORT_RECT.2
                && y >= VIEWPORT_RECT.1
                && y < VIEWPORT_RECT.1 + VIEWPORT_RECT.3
        };

        // (1) every pixel of the measured disc is drawn — by both shapes
        let mut disc_px = 0;
        for row in 58..159 {
            for col in 14..115 {
                let (dx, dy) = (
                    col as f32 + 0.5 - DISC_CENTER.0,
                    row as f32 + 0.5 - DISC_CENTER.1,
                );
                if dx * dx + dy * dy <= DISC_RADIUS * DISC_RADIUS {
                    disc_px += 1;
                    assert!(
                        in_a_band(col as f32 + 0.5, row as f32 + 0.5),
                        "disc pixel ({col},{row}) is not in any band"
                    );
                    assert!(old_square(col as f32 + 0.5, row as f32 + 0.5));
                }
            }
        }
        // ~pi * 50.5^2; the loop must have actually run over the disc
        assert!(disc_px > 7900 && disc_px < 8100, "disc pixels {disc_px}");

        // (2) the measured leaking columns are drawn by NEITHER band ...
        let mut leaking = 0;
        for row in 145..162 {
            for col in [14, 20, 27, 107, 112, 118] {
                if row >= 159 || !(28..107).contains(&col) {
                    leaking += 1;
                    assert!(
                        !in_a_band(col as f32 + 0.5, row as f32 + 0.5),
                        "band draws the leaking pixel ({col},{row})"
                    );
                }
            }
        }
        assert!(leaking > 0, "the leak sample must not be empty");
        // ... and red: the old square drew them, which is the defect
        assert!(old_square(14.5, 150.5));
        assert!(old_square(118.5, 157.5));
        assert!(old_square(66.5, 160.5));
    }

    /// Both bands must show the SAME map: a tile placed at square-space
    /// (sx, sy) has to land on the same frame pixel whichever band draws it,
    /// which is what the band offset is for. Red control: an offset of (0, 0)
    /// (the state before the split) moves band 1's copy of the map by the
    /// band's own origin, so the two halves no longer line up.
    #[test]
    fn a_tile_lands_on_the_same_frame_pixel_in_both_bands() {
        let frame_pos = |band: usize, sx: f32, sy: f32| {
            let (ox, oy) = band_offset(band);
            (
                VIEWPORT_BANDS[band].0 + sx - ox,
                VIEWPORT_BANDS[band].1 + sy - oy,
            )
        };
        assert_eq!(band_offset(0), (0.0, 0.0));
        assert_eq!(band_offset(1), (15.0, 88.0));
        for (sx, sy) in [(0.0, 0.0), (52.5, 52.5), (104.0, 101.0)] {
            assert_eq!(frame_pos(0, sx, sy), frame_pos(1, sx, sy));
            assert_eq!(
                frame_pos(0, sx, sy),
                (VIEWPORT_RECT.0 + sx, VIEWPORT_RECT.1 + sy)
            );
        }
    }

    /// A marker may only be drawn where the frame really is a hole: fully
    /// inside the measured disc. Red control: the cull this replaced measured
    /// from the *square's* centre with radius `h + size/2` = 56.5, which
    /// admits points well outside the 50.5 disc.
    #[test]
    fn a_marker_is_culled_against_the_disc_not_the_square() {
        let h = VIEWPORT_RECT.2 / 2.0;
        let (dcx, dcy) = (
            DISC_CENTER.0 - VIEWPORT_RECT.0,
            DISC_CENTER.1 - VIEWPORT_RECT.1,
        );
        let disc_keeps = marker_inside_disc;
        let old_keeps = |cx: f32, cy: f32, size: f32| {
            (cx - h).powi(2) + (cy - h).powi(2) <= (h + size / 2.0).powi(2)
        };

        // the centre dot stays either way
        assert!(disc_keeps(dcx, dcy, DOT_SIZE));
        // a dot in the square's bottom-left corner is outside the disc: the
        // old rule kept it (it is 55.6 from the square centre, under 56.5),
        // the new one drops it
        let (cx, cy) = (13.0, 91.0);
        assert!(old_keeps(cx, cy, DOT_SIZE), "the red control must be red");
        assert!(!disc_keeps(cx, cy, DOT_SIZE));
        // and a dot right at the rim is only kept while it fits whole
        assert!(disc_keeps(
            dcx + DISC_RADIUS - DOT_SIZE / 2.0 - 0.01,
            dcy,
            DOT_SIZE
        ));
        assert!(!disc_keeps(
            dcx + DISC_RADIUS - DOT_SIZE / 2.0 + 0.01,
            dcy,
            DOT_SIZE
        ));
    }
}

/// Self-registration for the minimap (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct MinimapPlugin;

impl Plugin for MinimapPlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        app.init_resource::<MinimapState>()
            .add_systems(OnEnter(SceneState::GameWorld), spawn_minimap)
            .add_systems(OnExit(SceneState::GameWorld), cleanup_minimap)
            // The Dungeons test scene runs the map widgets without the rest
            // of the HUD.
            .add_systems(OnExit(SceneState::Dungeons), cleanup_minimap)
            .add_systems(
                Update,
                (
                    sync_minimap_dungeon_context,
                    populate_minimap_viewport,
                    update_minimap_tiles,
                    update_minimap_coords,
                    update_minimap_area_name,
                    update_minimap_arrow,
                    update_minimap_dots,
                    update_minimap_marker_signs,
                    update_minimap_floor_badge,
                )
                    .run_if(super::map_scenes),
            );
    }
}
