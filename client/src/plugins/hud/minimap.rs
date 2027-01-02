//! Minimap (top-right): a 3x3 grid of per-region terrain tiles centered on
//! the player, entity dots, an area-name/coordinate readout and zoom buttons. Ours: the
//! wheel over the window steps the zoom as the buttons do.
//!
//! Idea: the window is built from the player's own data, like every window the
//! renderer draws (`sro_ui::build`): `ifminimap.txt` gives the controls and
//! `ginterface.txt` (`GDR_MINIMAP`) the place and the art of the frame. The map
//! is code and hangs in `GDR_MINIMAP_ALPHA`, the control the original draws it
//! in. It is drawn in two clipped bands that together approximate the frame's
//! round hole, because the `mm_window.ddj` frame is NOT an opaque plate (see
//! `VIEWPORT_BANDS`), and the frame lies over the bands.
//! Terrain tiles are `minimap/{x}x{z}.ddj`,
//! one 256px image per 1920-unit region, re-pointed when the player crosses a
//! region border; dots and tile offsets are recomputed per frame from the SRO
//! world positions (mind the mirrored render X, see `world_origin`).
//!
//! The tile/dot/arrow children carry per-frame-written absolute positions, so
//! they are spawned programmatically ([`populate_minimap_viewport`]); sibling
//! paint order inside the viewport is fixed with `ZIndex`
//! (tiles 0, dots 1, player arrow 2).

use bevy::asset::LoadState;
use bevy::input::mouse::MouseScrollPixelsPerLine;
use bevy::log::warn_once;
use bevy::picking::events::PointerScroll;
use bevy::prelude::*;
use bevy::ui::{Overflow, UiTargetCamera, UiTransform};
use bevy::ui_widgets::Activate;
use sro_layout::register::Register;
use sro_layout::tree::{CtlKey, IRect, LayoutDoc};
use sro_ui::build::spawn_window;
use sro_ui::fit::CutText;
use sro_ui::scroll_bar::notches;

use crate::assets::dof::DofAsset;
use crate::assets::resinfo::interface_text::InterfaceTextAsset;
use crate::assets::textdata::worldmap::DUNGEON_CENTER_REGION;
use crate::assets::FontAssets;
use crate::plugins::assets::sro::MediaArchive;
use crate::plugins::cursor::TakesWheel;
use crate::plugins::dungeon::ActiveDungeon;
use crate::plugins::hud::layer;
use crate::plugins::hud::layout::HudLayouts;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::world_anchor::move_ui_node;
use crate::plugins::hud::world_map::model::{arrow_turn, MapMarkers, MarkerKind};
use crate::plugins::hud::world_map::ui::on_map;
use crate::plugins::net::entities::{DisplayName, RemoteEntity, UniqueMonster};
use crate::plugins::player::Player;
use crate::plugins::stealth::{Look, Stealth};
use crate::plugins::textdata::Tables;
use crate::plugins::world_origin::WorldOrigin;
use crate::util::region::{displayed_coords, region_id, world_to_du, REGION_SIZE};

// --- The window (resinfo/ifminimap.txt, resinfo/ginterface.txt) -------------

const MINIMAP_FILE: &str = "ifminimap.txt";
const MINIMAP_SECTION: &str = "Create";
const REGISTER_FILE: &str = "ginterface.txt";
/// The window in the register: `GDR_MINIMAP:CIFMinimap`, ID 10 (`ginterface.txt:798`).
/// Its `Rect` is the window's place and size, its `DDJ` the frame.
const REGISTER_ENTRY: &str = "GDR_MINIMAP";

/// Width of the design canvas the resinfo rects are authored against. The
/// register puts the window at `Rect=RECT,"892,6,140,184"` (`ginterface.txt:807`):
/// 892 + 140 = 1032, so it overhangs the right screen edge by 8px — harmless,
/// because mm_window.ddj's rightmost 11 columns are fully transparent, so
/// visible art still ends at x=1020. It is anchored from the right to keep that
/// overhang at any resolution.
const DESIGN_SCREEN_W: f32 = 1024.0;

// The controls of `ifminimap.txt`, by the names the original finds them with.
const ALPHA: &str = "GDR_MINIMAP_ALPHA";
const AREA_NAME: &str = "GDR_MINIMAP_TEXT_AREANAME";
// the original labels the second readout **Y**, though it carries world Z
const POS_X: &str = "GDR_MINIMAP_TEXT_POS_X";
const POS_Y: &str = "GDR_MINIMAP_TEXT_POS_Y";
const ZOOM_IN: &str = "GDR_MINIMAP_ZOOMIN";
const ZOOM_OUT: &str = "GDR_MINIMAP_ZOOMOUT";
const MAP_BUTTON: &str = "GDR_MINIMAP_BTN_TOG_MAP";
const FLOOR_INFO: &str = "GDR_MINIMAP_DUNGEON_FLOOR_INFO";
/// The register's frame as a control of its own, lying over the map.
const FRAME: &str = "MINIMAP_FRAME";

/// The rect of `GDR_MINIMAP_ALPHA` (`Rect=RECT,"14,57,105,105"`): the square the
/// map is drawn in, in window space. Everything of the map is measured from its
/// corner.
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

const SIGN_CHARACTER: &str = "media://interface/minimap/mm_sign_character.ddj";
const SIGN_MONSTER: &str = "media://interface/minimap/mm_sign_monster.ddj";
const SIGN_NPC: &str = "media://interface/minimap/mm_sign_npc.ddj";
const SIGN_OTHER_PLAYER: &str = "media://interface/minimap/mm_sign_otherplayer.ddj";
const SIGN_UNIQUE: &str = "media://interface/minimap/mm_sign_unique.ddj";
/// The party pair, both previously unused art (8 of the
/// 13 sign textures were undrawn). Sizes are the DDS headers'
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

/// Map scale steps in window-space px per 1920-unit region (256 = the tiles'
/// native resolution). The minimum must stay above half the viewport width
/// (52.5) so the 3x3 grid still covers the viewport when the player stands
/// right on a region border.
///
/// UNKNOWN: only 256 is data-anchored — it is the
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
/// More than any quest of the data has NPCs.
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

impl MinimapState {
    /// `steps` nearer, or farther below zero.
    fn zoom_by(&mut self, steps: isize) {
        let idx = self.zoom_idx.saturating_add_signed(steps);
        self.zoom_idx = idx.min(ZOOM_LEVELS.len() - 1);
    }

    /// Whether the map shows the place that is `away` from the player, at least `margin` within
    /// its rim.
    pub fn reaches(&self, away: Vec2, margin: f32) -> bool {
        let from_middle = away.length() * ZOOM_LEVELS[self.zoom_idx] / REGION_SIZE;
        from_middle <= VIEWPORT_RECT.2 / 2.0 - margin
    }

    /// Where in the [`MinimapMarkerLayer`] a sign of the size `side` has its middle, for a place
    /// that is `away` from the player to the east and to the north: at the rim if the map does
    /// not reach there.
    pub fn sign_place(&self, away: Vec2, side: f32) -> (Val, Val) {
        let h = VIEWPORT_RECT.2 / 2.0;
        let from_middle = Vec2::new(away.x, -away.y) * ZOOM_LEVELS[self.zoom_idx] / REGION_SIZE;
        let at = h + from_middle.clamp_length_max(h - side / 2.0);
        on_map(at, Vec2::new(MARKER_LAYER_RECT.2, MARKER_LAYER_RECT.3))
    }
}

/// The wheel over the window: a step for each notch, which a trackpad tells in small pieces.
fn zoom_with_wheel(
    mut wheel: On<PointerScroll>,
    pixels_per_line: Res<MouseScrollPixelsPerLine>,
    mut state: ResMut<MinimapState>,
    mut turned: Local<f32>,
) {
    wheel.propagate(false);
    *turned += notches(wheel.unit, wheel.y, *pixels_per_line);
    let steps = turned.trunc();
    *turned -= steps;
    if steps != 0.0 {
        state.zoom_by(steps as isize);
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
/// The root, until the files its window is made of have loaded ([`build_minimap`]).
#[derive(Component)]
pub struct MinimapPending;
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

    // Place and size come with the data ([`build_minimap`]).
    commands.spawn((
        MinimapRoot,
        MinimapPending,
        Name::new("Minimap"),
        Node {
            position_type: PositionType::Absolute,
            ..default()
        },
        layer::STANDING,
        Pickable::IGNORE,
        UiTargetCamera(camera),
    ));
}

/// Fill the root once the two files its window is made of have loaded: the
/// controls from `ifminimap.txt`, the place and the frame from the register.
pub fn build_minimap(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    tables: Res<Tables>,
    fonts: Res<FontAssets>,
    mut layouts: ResMut<HudLayouts>,
    files: Res<Assets<InterfaceTextAsset>>,
    pending: Query<Entity, With<MinimapPending>>,
) {
    let Ok(root) = pending.single() else {
        return;
    };
    for file in [MINIMAP_FILE, REGISTER_FILE] {
        layouts.request(&asset_server, file);
    }
    let (Some(controls), Some(register)) = (
        layouts.get(MINIMAP_FILE, &files),
        layouts.get(REGISTER_FILE, &files),
    ) else {
        if [MINIMAP_FILE, REGISTER_FILE]
            .iter()
            .any(|file| layouts.failed(file, &asset_server))
        {
            warn!("minimap: resinfo/{MINIMAP_FILE} or resinfo/{REGISTER_FILE} did not load; no map will show");
            commands.entity(root).remove::<MinimapPending>();
        }
        return;
    };
    commands.entity(root).remove::<MinimapPending>();

    let entry = Register::from_doc(&LayoutDoc::from_resinfo(REGISTER_FILE, register))
        .entries
        .into_iter()
        .find(|entry| entry.name == REGISTER_ENTRY);
    let window = LayoutDoc::from_resinfo(MINIMAP_FILE, controls)
        .windows
        .into_iter()
        .find(|window| window.section == MINIMAP_SECTION);
    let map = window
        .as_ref()
        .and_then(|window| window.root.iter().position(|node| node.name == ALPHA));
    let (Some(entry), Some(mut window), Some(map)) = (entry, window, map) else {
        warn!("minimap: no {REGISTER_ENTRY} in {REGISTER_FILE}, or no {ALPHA} in {MINIMAP_FILE}; no map will show");
        return;
    };

    // The window is as large as the register says, in the corner of the root.
    let place = entry.rect;
    window.rect = IRect {
        x: 0,
        y: 0,
        ..place
    };
    // The frame lies over the map and under the rest. It is a copy of the map's
    // control with the register's art.
    let mut frame = window.root[map].clone();
    frame.key = CtlKey(FRAME.into());
    frame.name = FRAME.into();
    frame.id = 0;
    frame.rect = window.rect;
    frame.art = entry.frame;
    frame.uv = None;
    window.root.insert(map + 1, frame);
    // The badge has art and no text of the file's; the floor is the code's.
    if let Some(badge) = window.root.iter_mut().find(|node| node.name == FLOOR_INFO) {
        badge.text_key = Some(String::new());
    }

    let s = hud_scale();
    let font = TextFont {
        font: fonts.nine.clone().into(),
        ..default()
    };
    let (shell, drawn) = spawn_window(
        &mut commands,
        &asset_server,
        &tables.ui_strings,
        &font,
        &window,
        s,
    );
    commands.entity(shell).insert(ChildOf(root));
    let node = Node {
        position_type: PositionType::Absolute,
        top: px(place.y as f32 * s),
        right: px((DESIGN_SCREEN_W - (place.x + place.w) as f32) * s),
        width: px(place.w as f32 * s),
        height: px(place.h as f32 * s),
        ..default()
    };
    let mut window_root = commands.entity(root);
    window_root
        .insert((node, TakesWheel))
        .observe(zoom_with_wheel);
    // what lies over the map takes the clicks that would walk the character
    commands
        .entity(drawn.by_name[FRAME])
        .insert(Pickable::default());

    // The map: the black backdrop shows where tiles are missing (world edge) or
    // still streaming in, and the markers lie on top of both bands.
    let alpha = drawn.by_name[ALPHA];
    for (band, &(_, _, w, h)) in VIEWPORT_BANDS.iter().enumerate() {
        let (x, y) = band_offset(band);
        commands.spawn((
            MinimapViewport { band },
            clipped_node((x, y, w, h), s),
            BackgroundColor(Color::BLACK),
            Pickable::IGNORE,
            ChildOf(alpha),
        ));
    }
    let layer_rect = (
        MARKER_LAYER_RECT.0 - VIEWPORT_RECT.0,
        MARKER_LAYER_RECT.1 - VIEWPORT_RECT.1,
        MARKER_LAYER_RECT.2,
        MARKER_LAYER_RECT.3,
    );
    commands.spawn((
        MinimapMarkerLayer,
        clipped_node(layer_rect, s),
        Pickable::IGNORE,
        ChildOf(alpha),
    ));

    // The readouts are the text nodes of their controls.
    let text_of = |name: &str| {
        let id = window.root.iter().find(|node| node.name == name)?.id;
        drawn.text_by_id.get(&id).copied()
    };
    if let Some(text) = text_of(AREA_NAME) {
        commands.entity(text).insert(MinimapAreaText);
    }
    if let Some(text) = text_of(POS_X) {
        commands.entity(text).insert(MinimapPosXText);
    }
    if let Some(text) = text_of(POS_Y) {
        commands.entity(text).insert(MinimapPosZText);
    }
    if let Some(text) = text_of(FLOOR_INFO) {
        commands.entity(text).insert(MinimapFloorText);
    }
    // dungeon floor badge (art + number), shown only inside dungeons
    if let Some(&badge) = drawn.by_name.get(FLOOR_INFO) {
        commands
            .entity(badge)
            .insert((MinimapFloorBadge, Visibility::Hidden));
    }

    if let Some(&button) = drawn.by_name.get(ZOOM_IN) {
        commands
            .entity(button)
            .observe(|_: On<Activate>, mut state: ResMut<MinimapState>| {
                state.zoom_by(1);
            });
    }
    if let Some(&button) = drawn.by_name.get(ZOOM_OUT) {
        commands
            .entity(button)
            .observe(|_: On<Activate>, mut state: ResMut<MinimapState>| {
                state.zoom_by(-1);
            });
    }
    // world-map toggle (same behavior as the M key)
    if let Some(&button) = drawn.by_name.get(MAP_BUTTON) {
        commands.entity(button).observe(
            |_: On<Activate>,
             origin: Res<crate::plugins::world_origin::WorldOrigin>,
             tables: Res<Tables>,
             dungeon: Option<Res<MinimapDungeonContext>>,
             player: Query<&Transform, With<Player>>,
             mut state: ResMut<crate::plugins::hud::world_map::model::WorldMapState>| {
                if state.open {
                    state.open = false;
                } else {
                    crate::plugins::hud::world_map::model::open_for_player_region(
                        &origin,
                        &tables.world_map,
                        &player,
                        dungeon.as_deref(),
                        &mut state,
                    );
                }
            },
        );
    }
}

/// A child of the map square that clips what it holds, at (x, y) of that square.
fn clipped_node((x, y, w, h): (f32, f32, f32, f32), s: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(x * s),
        top: px(y * s),
        width: px(w * s),
        height: px(h * s),
        overflow: Overflow::clip(),
        ..default()
    }
}

pub fn cleanup_minimap(mut commands: Commands, roots: Query<Entity, With<MinimapRoot>>) {
    for entity in roots.iter() {
        commands.entity(entity).despawn();
    }
    commands.remove_resource::<MinimapAssets>();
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
/// UNKNOWN: the vanilla separator and sign handling are
/// unconfirmed; this is our own rendering of the same two values.
fn coord_text(axis: char, value: i32) -> String {
    format!("{axis}: {value}")
}

/// Area name of the player's region, from textzonename.txt. Inside a
/// dungeon the dungeon's own region id names the whole interior (textzonename
/// stores dungeon ids in the same u16 space, e.g. 32769 = Donwhang Stone
/// Cave); the sector-derived lookup only applies to the overworld. The frame
/// ends beside the field, so a long name is cut; the original writes it over
/// the edge [F OpenVSRO, e404152d5].
pub fn update_minimap_area_name(
    state: Res<MinimapState>,
    dungeon: Option<Res<MinimapDungeonContext>>,
    tables: Res<Tables>,
    texts: Query<(Entity, Option<&CutText>), With<MinimapAreaText>>,
    mut commands: Commands,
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
    for (text, shown) in &texts {
        if shown.is_none_or(|shown| shown.0 != name) {
            commands.entity(text).insert(CutText(name.to_string()));
        }
    }
}

/// Rotate the center arrow to the player's heading.
pub fn update_minimap_arrow(
    player: Query<&Transform, With<Player>>,
    mut arrows: Query<&mut UiTransform, With<MinimapArrow>>,
) {
    let Ok(player_tf) = player.single() else {
        return;
    };
    let rotation = arrow_turn(player_tf);
    for mut ui_transform in arrows.iter_mut() {
        if ui_transform.rotation != rotation {
            ui_transform.rotation = rotation;
        }
    }
}

/// Project remote entities into the viewport and write them into the dot
/// pool. Decoded from the sign art: monsters red (255,0,0), NPCs blue
/// (65,131,255), other players yellow-green (189,230,0) and uniques purple
/// (156,0,255) at 12x12 — every other dot is 8x8. Who is hidden from the player
/// has none [F OpenVSRO, e404152d5].
pub fn update_minimap_dots(
    state: Res<MinimapState>,
    origin: Res<WorldOrigin>,
    assets: Option<Res<MinimapAssets>>,
    player: Query<&Transform, With<Player>>,
    stealth: Stealth,
    entities: Query<(Entity, &Transform, &RemoteEntity, Has<UniqueMonster>)>,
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
    for (who, transform, kind, unique) in entities.iter() {
        if stealth.look(who) == Look::Nothing {
            continue;
        }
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
/// `mm_sign_questarrow.ddj` exist for. The four `*arrow`
/// sign textures read as rim-clamped direction indicators for off-map targets
/// (`[S]`), and that is what this implements:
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
/// (EP-14.4), that of the academy and the NPCs of the selected quest.
///
/// Positions come from `world_map::model`, which folds `PartyRoster`,
/// `AcademyRoster` and `QuestJournal` into `MapMarkers` in the minimap's own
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
            // producer uses to leave the local player out. An NPC of a quest
            // stands still.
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
    use bevy::ui::{ComputedNode, UiGlobalTransform};
    use sro_layout::preprocess::Defines;
    use sro_layout::resinfo::DEFINE_FILE;
    use sro_layout::tree::{read_resinfo, Art};
    use sro_textdata::decode_textdata;

    use super::*;
    use crate::assets::resinfo::interface_text::InterfaceText;
    use crate::plugins::hud::layout::media_path;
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

    /// Where the register puts the window in these tests: x, y, width, height.
    const PLACE: [i32; 4] = [900, 10, 120, 160];
    /// The frame's art as the data spells a path.
    const FRAME_ART: &str = r"interface\\minimap\\mm_window.ddj";

    /// The player's file is not here: this is the window of `ifminimap.txt` by the
    /// names the code finds its controls with, topmost first like the file, at
    /// places of our own. The readouts are centred like the data's.
    fn minimap_file() -> InterfaceText {
        let block = |name: &str, class: &str, id: i32, keys: &str| {
            format!(
                "{name}:{class}\n{{\nID=INTEGER,\"{id}\"\nRect=RECT,\"0,0,100,12\"\n{keys}\n}}\n"
            )
        };
        let art = |file: &str| format!("DDJ=STRING,\"interface\\\\minimap\\\\{file}\"");
        let centred = "HAlign=INTEGER,\"1\"";
        let blocks = [
            block(FLOOR_INFO, "CIFStatic", 1, &art("mm_dungeonfloor.ddj")),
            block(MAP_BUTTON, "CIFButton", 2, &art("mm_map_button.ddj")),
            block(POS_Y, "CIFStatic", 3, centred),
            block(POS_X, "CIFStatic", 4, centred),
            block(AREA_NAME, "CIFStatic", 5, centred),
            block(ZOOM_OUT, "CIFButton", 6, &art("mm_zoomout.ddj")),
            block(ZOOM_IN, "CIFButton", 7, &art("mm_zoomin.ddj")),
            block(ALPHA, "CIFStatic", 8, &art("mm_alpha.ddj")),
        ]
        .concat();
        let text = format!("Section = Create,\"0\",\"0\"\n{{\n{blocks}}}");
        InterfaceText::from(text.lines().map(str::to_string).collect::<Vec<_>>())
    }

    /// The register's block of the window: where it stands and what its frame is.
    fn register_file() -> InterfaceText {
        let [x, y, w, h] = PLACE;
        let text = format!(
            "Section = Create,\"0\",\"0\"\n{{\n{REGISTER_ENTRY}:CIFMinimap\n{{\nID=INTEGER,\"10\"\n\
             Rect=RECT,\"{x},{y},{w},{h}\"\nDDJ=STRING,\"{FRAME_ART}\"\n}}\n}}"
        );
        InterfaceText::from(text.lines().map(str::to_string).collect::<Vec<_>>())
    }

    /// Put `text` in the place of the player's own `file`, which the minimap has asked for.
    fn plant(app: &mut App, file: &str, text: InterfaceText) {
        let handle = app
            .world()
            .resource::<AssetServer>()
            .get_handle::<InterfaceTextAsset>(format!("media://resinfo/{file}"))
            .expect("the minimap asks for its file");
        app.world_mut()
            .resource_mut::<Assets<InterfaceTextAsset>>()
            .insert(&handle, text.into())
            .expect("the handle is alive");
    }

    /// The minimap on a screen, built from the two files above: the first frame
    /// asks for them, the second builds the window.
    fn minimap_app() -> App {
        let (mut app, _) = layout_app(UVec2::new(800, 600));
        app.init_asset::<InterfaceTextAsset>()
            .init_resource::<HudLayouts>()
            .init_resource::<MinimapState>()
            .init_resource::<Tables>()
            .insert_resource(FontAssets {
                one: default(),
                two: default(),
                three: default(),
                nine: default(),
            })
            .add_systems(Startup, spawn_minimap)
            .add_systems(Update, build_minimap);
        app.update();
        plant(&mut app, MINIMAP_FILE, minimap_file());
        plant(&mut app, REGISTER_FILE, register_file());
        app.update();
        app
    }

    fn named(world: &mut World, name: &str) -> Entity {
        let mut all = world.query::<(Entity, &Name)>();
        let control = all.iter(world).find(|(_, it)| it.as_str() == name);
        control
            .map(|(entity, _)| entity)
            .unwrap_or_else(|| panic!("no control `{name}`"))
    }

    /// The name of the control whose text carries `M`.
    fn text_of<M: Component>(world: &mut World) -> String {
        let mut texts = world.query_filtered::<&ChildOf, (With<M>, With<Text>)>();
        let control = texts.single(world).expect("one such text").parent();
        world
            .get::<Name>(control)
            .expect("a named control")
            .to_string()
    }

    /// The window is what the two files say, and the map hangs in the control the
    /// original draws it in: the register places the root and gives the frame its
    /// art, the frame lies over the map and under the rest and takes the clicks that
    /// would walk the character, and each readout is the text of its own control.
    #[test]
    fn the_window_is_made_of_its_two_files_and_the_map_hangs_in_the_map_control() {
        let mut app = minimap_app();
        let world = app.world_mut();

        let [x, y, w, h] = PLACE.map(|n| n as f32);
        let mut roots = world.query_filtered::<&Node, With<MinimapRoot>>();
        let root = roots.single(world).expect("one root");
        // the scale the window was built with, read back from its width: the global
        // scale is shared by every test of the crate
        let Val::Px(width) = root.width else {
            panic!("the root is as wide as the register says, in pixels");
        };
        let s = width / w;
        assert_eq!(
            (root.top, root.right, root.width, root.height),
            (
                px(y * s),
                px((DESIGN_SCREEN_W - (x + w)) * s),
                px(w * s),
                px(h * s)
            )
        );
        let mut pending = world.query::<&MinimapPending>();
        assert_eq!(pending.iter(world).count(), 0, "the window is built");

        let alpha = named(world, ALPHA);
        let window = world.get::<ChildOf>(alpha).expect("in the window").parent();
        let controls = world.get::<Children>(window).expect("with controls");
        let names: Vec<String> = controls
            .iter()
            .map(|control| world.get::<Name>(control).expect("named").to_string())
            .collect();
        assert_eq!(names[..2], [ALPHA, FRAME]);
        let mut others = names[2..].to_vec();
        others.sort();
        let mut want = [
            ZOOM_IN, ZOOM_OUT, AREA_NAME, POS_X, POS_Y, MAP_BUTTON, FLOOR_INFO,
        ];
        want.sort();
        assert_eq!(others, want);

        let frame = named(world, FRAME);
        let picture = world.get::<ImageNode>(frame).expect("a picture");
        let art = picture.image.path().map(ToString::to_string);
        assert_eq!(art, Some(media_path(FRAME_ART)));
        let pickable = world.get::<Pickable>(frame).expect("it takes clicks");
        assert!(pickable.should_block_lower && pickable.is_hoverable);

        assert_eq!(text_of::<MinimapAreaText>(world), AREA_NAME);
        assert_eq!(text_of::<MinimapPosXText>(world), POS_X);
        assert_eq!(text_of::<MinimapPosZText>(world), POS_Y);
        assert_eq!(text_of::<MinimapFloorText>(world), FLOOR_INFO);
        let badge = named(world, FLOOR_INFO);
        assert!(world.get::<MinimapFloorBadge>(badge).is_some());
        assert_eq!(world.get::<Visibility>(badge), Some(&Visibility::Hidden));

        let mut mounted = world
            .query_filtered::<&ChildOf, Or<(With<MinimapViewport>, With<MinimapMarkerLayer>)>>();
        let parents: Vec<Entity> = mounted.iter(world).map(ChildOf::parent).collect();
        assert_eq!(parents, [alpha; 3], "two bands and the marker layer");
    }

    /// The buttons are found by their names in the file, so a press on one is a
    /// step of the zoom.
    #[test]
    fn the_zoom_buttons_are_found_by_their_names() {
        let mut app = minimap_app();
        let start = app.world().resource::<MinimapState>().zoom_idx;
        for (control, want) in [
            (ZOOM_IN, start + 1),
            (ZOOM_OUT, start),
            (ZOOM_OUT, start - 1),
        ] {
            let entity = named(app.world_mut(), control);
            app.world_mut().trigger(Activate { entity });
            assert_eq!(
                app.world().resource::<MinimapState>().zoom_idx,
                want,
                "{control}"
            );
        }
    }

    /// The wheel over the frame reaches the window: a notch is a step, a trackpad needs the pixels
    /// of a notch for one, and the steps end where the buttons end.
    #[test]
    fn the_wheel_steps_the_zoom_as_the_buttons_do() {
        use bevy::camera::NormalizedRenderTarget;
        use bevy::input::mouse::MouseScrollUnit::{self, Line, Pixel};
        use bevy::input::touch::TouchPhase;
        use bevy::picking::backend::HitData;
        use bevy::picking::events::Pointer;
        use bevy::picking::pointer::{Location, PointerId};

        let mut app = minimap_app();
        app.init_resource::<MouseScrollPixelsPerLine>();
        let notch = **app.world().resource::<MouseScrollPixelsPerLine>();
        let entity = named(app.world_mut(), FRAME);
        let target = NormalizedRenderTarget::None {
            width: 1,
            height: 1,
        };
        let position = Vec2::ZERO;
        let pointer = Pointer::new(PointerId::Mouse, Location { target, position });
        let turns: [(MouseScrollUnit, f32, usize); 5] = [
            (Line, 1.0, DEFAULT_ZOOM_IDX + 1),
            (Pixel, notch * -0.5, DEFAULT_ZOOM_IDX + 1),
            (Pixel, notch * -0.5, DEFAULT_ZOOM_IDX),
            (Line, 9.0, ZOOM_LEVELS.len() - 1),
            (Line, -9.0, 0),
        ];
        for (unit, y, want) in turns {
            app.world_mut().trigger(PointerScroll {
                entity,
                pointer: pointer.clone(),
                unit,
                x: 0.0,
                y,
                hit: HitData::new(entity, 0.0, None, None),
                phase: TouchPhase::Moved,
            });
            assert_eq!(app.world().resource::<MinimapState>().zoom_idx, want);
        }
    }

    #[test]
    fn a_name_wider_than_its_field_keeps_to_one_line_over_the_middle_of_it() {
        let mut app = minimap_app();
        let world = app.world_mut();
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

    /// What the code relies on is in the player's data: the controls it finds by
    /// name, the map square its bands are measured from, and the window in the
    /// register with art for a frame. Run with
    /// `SRO_MEDIA_DIR=<dir> cargo test -p client --bin client minimap -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn the_controls_the_map_square_and_the_frame_are_in_the_players_data() {
        let media =
            std::path::PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
        let defines = Defines::parse(&decode_textdata(
            &std::fs::read(media.join(DEFINE_FILE)).unwrap(),
        ));
        let read = |file: &str| {
            let bytes = std::fs::read(media.join("resinfo").join(file)).unwrap();
            read_resinfo(file, &bytes, &defines).unwrap()
        };

        let doc = read(MINIMAP_FILE);
        let window = doc.windows.iter().find(|it| it.section == MINIMAP_SECTION);
        let window = window.expect("the window's section");
        let control = |name: &str| window.root.iter().find(|node| node.name == name);
        for name in [
            ALPHA, AREA_NAME, POS_X, POS_Y, ZOOM_IN, ZOOM_OUT, MAP_BUTTON, FLOOR_INFO,
        ] {
            assert!(control(name).is_some(), "no {name} in {MINIMAP_FILE}");
        }
        let map = control(ALPHA).unwrap().rect;
        let map = (map.x as f32, map.y as f32, map.w as f32, map.h as f32);
        assert_eq!(map, VIEWPORT_RECT);

        let register = Register::from_doc(&read(REGISTER_FILE));
        let entry = register.entries.iter().find(|it| it.name == REGISTER_ENTRY);
        let entry = entry.expect("the register names the window");
        assert_eq!(entry.class, "CIFMinimap");
        assert!(matches!(entry.frame, Art::Image(_)), "{:?}", entry.frame);
        assert!(entry.rect.w > 0 && entry.rect.h > 0, "{:?}", entry.rect);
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
                    build_minimap,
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
