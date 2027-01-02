//! World map window layout + rendering.
//!
//! Idea: vanilla's GDR_WORLDMAP is a 652x424 mframe window (ginterface.txt);
//! the content is a clipped, drag-pannable viewport over a map canvas drawn
//! at the map's native pixel size (worldmap.rs projection). The world map
//! canvas holds one 128px `map_world_<x>x<z>.ddj` image per 4x4-region block
//! (grid gaps simply fail to load and are hidden); a city map is a single
//! image scaled so its used sub-rect spans the logical size. On top of the
//! canvas: the localinfo POIs (SN_ZONE text labels, `xy_*.ddj` icons, and
//! clickable `city_*.ddj` buttons that switch to the city map), the
//! [`MapMarkers`] layer, and the minimap-sign player arrow (same heading
//! math). The window rebuilds on any state change (open/close/map switch);
//! the arrow, auto-follow centering and the follow-label repaint run per
//! frame. Corner controls: back-to-world (city maps) and the follow toggle.
//!
//! Ours: the wheel enlarges the map around the pointer ([`on_wheel`]). What lies
//! on the canvas has its place in shares of it ([`on_map`]), so the canvas alone
//! changes its size: the pictures of the data grow with it, names and signs keep
//! theirs.

use bevy::asset::LoadState;
use bevy::input::mouse::MouseScrollPixelsPerLine;
use bevy::picking::events::PointerScroll;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{UiGlobalTransform, UiTransform};
use bevy::ui_widgets::{Activate, Button};
use sro_ui::fit::FitText;
use sro_ui::screen::UiScreen;
use sro_ui::scroll_bar::notches;
use sro_ui::tooltip::{Tooltip, TooltipSource};

use sro_textdata::media_path;

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::textdata::worldmap::{
    dungeon_du, DungeonMapDef, MapDef, PoiKind, WorldMapTable, DU_PER_REGION,
};
use crate::assets::FontAssets;
use crate::plugins::cursor::TakesWheel;
use crate::plugins::hud::game_window::{self, abs_node};
use crate::plugins::hud::own_mark::plant;
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::window_positions::PersistedWindow;
use crate::plugins::hud::world_map::crests::spawn_crests;
use crate::plugins::hud::world_map::model::{
    arrow_turn, player_global_xz, MapMarkers, MarkerKind, WorldMapFollow, WorldMapState,
};
use crate::plugins::net::guild::crest::CrestPictures;
use crate::plugins::net::siege::FortressHolders;
use crate::plugins::player::Player;
use crate::plugins::settings::window_positions::WndPosSlot;
use crate::plugins::textdata::{ClientUiStrings, Tables};
use crate::plugins::ui_v2::style::ImageButtonStyle;
use crate::plugins::world_origin::WorldOrigin;
use crate::util::region::world_to_du;

/// Vanilla window 652x424 minus the mframe chrome.
const CONTENT_W: f32 = 628.0;
const CONTENT_H: f32 = 372.0;
/// Spawn anchor derived from vanilla's own rect instead of hand-placed (#318):
/// `GDR_WORLDMAP` sits at `Rect="100,100,652,424"` in the classic tree's
/// 1024x768 design space (`resinfo/ginterface.txt:240`), and the chrome anchors
/// windows by their right/top corner, so right = `1024 - 100 - 652` = 272.
/// Caveat, unchanged from before: like every other HUD window these are passed
/// as physical px, i.e. the design canvas is not rescaled to the real window.
const WINDOW_RIGHT: f32 = 272.0;
const WINDOW_TOP: f32 = 100.0;

/// `ifworldmap.txt` control rects, in vanilla window space.
/// `GDR_WM_BTN_TO_WMAP` id 6 — 16x16 at `590,10`, i.e. inside the chrome's
/// title strip (band y 6..28) beside the caption, not over the map.
const TO_WMAP_BTN_RECT: (f32, f32, f32, f32) = (590.0, 10.0, 16.0, 16.0);
/// `GDR_WM_BTN_AUTO_MOVE` id 20 — 96x28 at `543,43`; content-local after
/// subtracting the chrome's content origin (12, 36).
const AUTO_MOVE_BTN_RECT: (f32, f32, f32, f32) = (531.0, 7.0, 96.0, 28.0);

/// Same sign as the minimap's player arrow (map_arrow.ddj is a tiny plain
/// triangle; the minimap sign reads much better at this size).
const ARROW_DDJ: &str = "media://interface/minimap/mm_sign_character.ddj";
const ARROW_SIZE: f32 = 16.0;

const WORLD_BTN_DDJ: &str = "media://interface/worldmap/wmap_button_world";
const FOLLOW_BTN_DDJ: &str = "media://interface/ifcommon/com_mid_button";

/// The ground behind the name of a marker: a quarter black, under white words
/// in font 0. [F OpenVSRO, e404152d5: the labels of the map's party members]
const MARKER_LABEL_GROUND: Color = Color::srgba(0.0, 0.0, 0.0, 0.25);

/// `wmap_sign_location.ddj` is not one sign: it is a 432x36 strip of twelve
/// 36x36 frames. Drawn whole into the 16x16 marker box it collapses into a
/// striped band, which is what the map showed at every teleporter.
///
/// Which frame the original picks, and whether it plays the sequence, is not
/// established here. Frame 0 is the smallest assumption.
const LOCATION_SIGN_STRIP_WIDTH: f32 = 432.0;
const LOCATION_SIGN_FRAMES: f32 = 12.0;
/// One frame: the strip divided by its frame count, and square.
const LOCATION_SIGN_FRAME: f32 = LOCATION_SIGN_STRIP_WIDTH / LOCATION_SIGN_FRAMES;

/// How much larger a notch of the wheel makes the map, and how large it gets. Ours: the original
/// has the one size, which is also the smallest here. Beyond three times it the art is a blur.
const ZOOM_NOTCH: f32 = 1.25;
const ZOOM_MAX: f32 = 3.0;

/// The source rect of the frame drawn for a generic location marker.
fn location_sign_frame() -> Rect {
    Rect::new(0.0, 0.0, LOCATION_SIGN_FRAME, LOCATION_SIGN_FRAME)
}

#[derive(Component)]
pub struct WmWindowRoot;

/// The pannable map canvas (child of the clipped viewport).
#[derive(Component)]
pub struct WmCanvas {
    /// Its size in UI px (map px * scale) in the size of the original.
    whole: Vec2,
    /// How much larger than that it is.
    zoom: f32,
    /// The map on it: [`WorldMapState::current_map`] and [`WorldMapState::dungeon_map`].
    shows: (u32, Option<(u16, u32)>),
}

impl WmCanvas {
    fn size(&self) -> Vec2 {
        self.whole * self.zoom
    }

    /// Where `(gx, gz)`, as [`player_global_xz`] has it, lies on the map, in shares of it, and
    /// whether the map reaches there.
    pub fn share(&self, maps: &WorldMapTable, (gx, gz): (f32, f32)) -> Option<(bool, Vec2)> {
        let (current_map, dungeon_map) = self.shows;
        // Dungeon floor maps project the raw dungeon-local position through the
        // 128-centred sector space; overworld maps keep the du projection.
        if let Some((region, map_id)) = dungeon_map {
            let floors = maps.dungeon_floors(region);
            let def = floors.iter().find(|def| def.map_id == map_id)?;
            let du = dungeon_du(gx, gz);
            let at = def.project(du.x, du.y) / Vec2::new(def.logical_w, def.logical_h);
            return Some((def.contains_du(du.x, du.y), at));
        }
        let map = maps.map(current_map)?;
        let (gx, gz) = world_to_du(gx, gz);
        let is_on_map = (map.left_du()..=map.right_du()).contains(&gx)
            && (map.bottom_du()..=map.top_du()).contains(&gz);
        let at = map.project(gx, gz) / Vec2::new(map.logical_w, map.logical_h);
        Some((is_on_map, at))
    }

    /// The place that [`Self::share`] puts there. Each axis of a map has one scale, so two places
    /// tell it.
    pub fn place(&self, maps: &WorldMapTable, share: Vec2) -> Option<(f32, f32)> {
        const FAR: f32 = 100_000.0;
        let (_, zero) = self.share(maps, (0.0, 0.0))?;
        let (_, far) = self.share(maps, (FAR, FAR))?;
        Some(((share - zero) / (far - zero) * FAR).into())
    }

    /// The region of the dungeon whose map it is.
    pub fn dungeon(&self) -> Option<u16> {
        self.shows.1.map(|(region, _)| region)
    }
}

/// A place on the map as `left` and `top` in shares of the `whole` map, both in the same pixels.
pub fn on_map(place: Vec2, whole: Vec2) -> (Val, Val) {
    let share = place / whole * 100.0;
    (percent(share.x), percent(share.y))
}

/// A part of the map that grows with it.
pub(super) fn map_part(place: Vec2, size: Vec2, whole: Vec2) -> Node {
    let (left, top) = on_map(place, whole);
    let (width, height) = on_map(size, whole);
    Node {
        position_type: PositionType::Absolute,
        left,
        top,
        width,
        height,
        ..default()
    }
}

/// A sign of the size `side` with its middle on a place of the map; it keeps its size.
pub fn map_sign((left, top): (Val, Val), side: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left,
        top,
        width: px(side),
        height: px(side),
        margin: UiRect {
            left: px(-side / 2.0),
            top: px(-side / 2.0),
            ..default()
        },
        ..default()
    }
}

/// The clipped viewport the canvas pans inside.
#[derive(Component)]
pub struct WmViewport;

/// A party/academy marker on the canvas — hoverable, so its name can be read.
#[derive(Component)]
pub struct WmMarkerSign;

/// The marker's name label, hidden until its marker is hovered.
#[derive(Component)]
pub struct WmMarkerLabel;

/// Canvas offset at drag start.
#[derive(Component)]
struct WmPanStart(Vec2);

/// One of the tiles the map is made of, and the part of the map it covers, in shares of it.
#[derive(Component)]
pub struct WmTile(Rect);

/// The tile at `place`, both in the same pixels as the `whole` map. [`lay_tiles`] lays it.
fn map_tile(place: Vec2, size: Vec2, whole: Vec2) -> impl Bundle {
    let covers = Rect::from_corners(place / whole, (place + size) / whole);
    let exact = LayoutConfig {
        use_rounding: false,
    };
    (WmTile(covers), map_part(place, size, whole), exact)
}

#[derive(Component)]
pub struct WmArrow;

#[derive(Component)]
struct WmCityButton {
    link_map: u32,
}

/// The "back to the world map" corner button (city maps only).
#[derive(Component)]
pub struct WmWorldButton;

/// One dungeon floor-selector button.
#[derive(Component)]
struct WmFloorButton {
    region: u16,
    map_id: u32,
}

/// `1F` / `B3` label of a dungeon floor.
fn floor_label(def: &DungeonMapDef) -> String {
    if def.basement {
        format!("B{}", def.floor_number)
    } else {
        format!("{}F", def.floor_number)
    }
}

/// The title of `map`. The rows with the names of two fortresses are switched off in the user's
/// tables; the land in the middle of such a map has the name too.
fn title_of(map: &MapDef, tables: &Tables) -> String {
    let key = &map.name_key;
    if !key.starts_with("SN_") {
        return tables.ui_strings.get_or(key, "World map").to_string();
    }
    let name = tables.text_names.name(key);
    let name = name.or_else(|| tables.zone_names.name(map.middle()));
    name.unwrap_or("World map").to_string()
}

/// The auto-follow toggle's label (text switches with [`WorldMapFollow`]).
#[derive(Component)]
pub struct WmFollowLabel;

/// Rebuild the window on any state change.
#[allow(clippy::too_many_arguments)]
pub fn sync_world_map_window(
    state: Res<WorldMapState>,
    existing: Query<Entity, With<WmWindowRoot>>,
    old_canvas: Query<(&WmCanvas, &Node)>,
    tables: Res<Tables>,
    markers: Res<MapMarkers>,
    holders: Res<FortressHolders>,
    pictures: Res<CrestPictures>,
    follow: Res<WorldMapFollow>,
    fonts: Res<FontAssets>,
    asset_server: Res<AssetServer>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    let worldmap = &tables.world_map;
    let zone_names = &tables.zone_names;
    let has_new_crests = holders.is_changed() || pictures.is_changed();
    if !state.is_changed() && !markers.is_changed() && !has_new_crests {
        return;
    }
    for entity in existing.iter() {
        commands.entity(entity).despawn();
    }
    if !state.open {
        return;
    }
    let Some(table) = worldmap.table() else {
        warn!("world map: worldmap_mapinfo not loaded");
        return;
    };
    // Dungeon mode: a Dungeonmap floor def replaces the WLocalmap pick.
    let dungeon = state.dungeon_map.and_then(|(region, map_id)| {
        table
            .dungeon_floors(region)
            .iter()
            .find(|def| def.map_id == map_id)
            .map(|def| (region, def))
    });
    let map = match dungeon {
        Some(_) => None,
        None => match table.map(state.current_map) {
            Some(map) => Some(map),
            None => {
                warn!("world map: unknown map id {}", state.current_map);
                return;
            }
        },
    };
    let Ok(camera) = cam_query.single() else {
        return;
    };
    let s = hud_scale();

    let title = match (dungeon, map) {
        (Some((region, def)), _) => format!(
            "{} {}",
            zone_names.name(region).unwrap_or("Dungeon"),
            floor_label(def)
        ),
        (None, Some(map)) => title_of(map, &tables),
        (None, None) => unreachable!("either a dungeon def or a map def is set"),
    };

    let window = game_window::spawn_game_window(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        &title,
        (CONTENT_W, CONTENT_H),
        (WINDOW_RIGHT, WINDOW_TOP),
        s,
    );
    commands
        .entity(window.root)
        .insert((WmWindowRoot, PersistedWindow(WndPosSlot::WorldMap)));
    commands
        .entity(window.expect_close_button())
        .observe(on_close_button);

    let button_label = || {
        (
            TextFont {
                font: fonts.two.clone().into(),
                font_size: FontSize::Px(text_px(font_index_px(1), s)),
                ..default()
            },
            TextLayout::no_wrap(),
            Pickable::IGNORE,
        )
    };
    let canvas_size = match (dungeon, map) {
        (Some((_, def)), _) => Vec2::new(def.logical_w, def.logical_h) * s,
        (None, Some(map)) => Vec2::new(map.logical_w, map.logical_h) * s,
        (None, None) => unreachable!(),
    };
    // a new marker builds the window anew, and the map stays where the player has it
    let shows = (state.current_map, state.dungeon_map);
    let old = old_canvas.iter().find(|(canvas, _)| canvas.shows == shows);
    let (zoom, left, top) = old.map_or((1.0, Val::ZERO, Val::ZERO), |(canvas, node)| {
        (canvas.zoom, node.left, node.top)
    });
    let canvas = WmCanvas {
        whole: canvas_size,
        zoom,
        shows,
    };
    let canvas_node = Node {
        position_type: PositionType::Absolute,
        left,
        top,
        width: px(canvas.size().x),
        height: px(canvas.size().y),
        ..default()
    };

    commands.entity(window.content).with_children(|content| {
        let mut viewport_node = abs_node((0.0, 0.0, CONTENT_W, CONTENT_H), s);
        viewport_node.overflow = Overflow::clip();
        content
            .spawn((WmViewport, viewport_node, Hovered::default(), TakesWheel))
            .observe(on_pan_start)
            .observe(on_pan)
            .observe(on_wheel)
            .observe(plant)
            .with_children(|viewport| {
                viewport
                    .spawn((canvas, canvas_node, Pickable::IGNORE))
                    .with_children(|canvas| {
                        match (dungeon, map) {
                            (Some((_, def)), _) => {
                                spawn_dungeon_map_images(canvas, def, &asset_server);
                            }
                            (None, Some(map)) => {
                                let k = map.px_per_du();
                                spawn_map_images(canvas, map, k, &asset_server);
                                spawn_pois(canvas, &tables, &holders, map, &fonts, &asset_server);
                                if map.tiled {
                                    let worn = (&*tables, &*holders, &*pictures);
                                    spawn_crests(canvas, worn, map, s, &asset_server);
                                }

                                // marker layer (party/academy plug in later)
                                for marker in &markers.0 {
                                    let (mx, mz) = world_to_du(marker.gx, marker.gz);
                                    let at = map.project(mx, mz) * s;
                                    let (sign, sign_rect) = match marker.kind {
                                        MarkerKind::Party => ("wmap_sign_party", None),
                                        // 16x16 single frame in the user's
                                        // PK2, unlike the location strip.
                                        MarkerKind::Quest => ("wmap_sign_questnpc", None),
                                        MarkerKind::UnionParty => ("wmap_sign_unionparty", None),
                                        MarkerKind::Academy => ("wmap_sign_apprenticeship", None),
                                        MarkerKind::Generic => {
                                            ("wmap_sign_location", Some(location_sign_frame()))
                                        }
                                    };
                                    // Hoverable, unlike the decorations around
                                    // it: the marker carries a name and the
                                    // only way to read it is to point at one.
                                    canvas
                                        .spawn((
                                            WmMarkerSign,
                                            Button,
                                            Hovered::default(),
                                            map_sign(on_map(at, canvas_size), 16.0 * s),
                                            ImageNode {
                                                image: asset_server.load(format!(
                                                    "media://interface/worldmap/{sign}.ddj"
                                                )),
                                                rect: sign_rect,
                                                image_mode: NodeImageMode::Stretch,
                                                ..default()
                                            },
                                        ))
                                        .observe(plant)
                                        .with_children(|sign| {
                                            if marker.name.is_empty() {
                                                return;
                                            }
                                            // Spawned hidden and flipped by
                                            // `update_marker_labels`, so
                                            // hide-on-exit needs no observer
                                            // and the label survives the
                                            // window's periodic rebuild.
                                            sign.spawn((
                                                WmMarkerLabel,
                                                Visibility::Hidden,
                                                name_anchor((px(8.0 * s), px(-14.0 * s))),
                                            ))
                                            .with_child((
                                                name_text(&fonts, &marker.name, FontWeight::NORMAL),
                                                BackgroundColor(MARKER_LABEL_GROUND),
                                            ));
                                        });
                                }
                            }
                            (None, None) => unreachable!(),
                        }

                        // player arrow on top
                        canvas.spawn((
                            WmArrow,
                            map_sign((Val::ZERO, Val::ZERO), ARROW_SIZE * s),
                            ImageNode {
                                image: asset_server.load(ARROW_DDJ),
                                image_mode: NodeImageMode::Stretch,
                                ..default()
                            },
                            UiTransform::default(),
                            Visibility::Hidden,
                            Pickable::IGNORE,
                        ));
                    });
            });

        // dungeon floor selector: one button per floor of the current
        // dungeon region (donwhang: 4 floors share the region; jinsi floors
        // are separate regions, so a single button shows)
        if let Some((region, current_def)) = dungeon {
            let floors = table.dungeon_floors(region);
            if floors.len() > 1 {
                let button_style = ImageButtonStyle {
                    normal: asset_server.load(format!("{FOLLOW_BTN_DDJ}.ddj")),
                    hover: asset_server.load(format!("{FOLLOW_BTN_DDJ}_focus.ddj")),
                    press: asset_server.load(format!("{FOLLOW_BTN_DDJ}_press.ddj")),
                    ..Default::default()
                };
                for (index, def) in floors.iter().enumerate() {
                    let selected = def.map_id == current_def.map_id;
                    content
                        .spawn((
                            WmFloorButton {
                                region,
                                map_id: def.map_id,
                            },
                            Button,
                            Hovered::default(),
                            label_box((4.0 + index as f32 * 34.0, CONTENT_H - 22.0, 30.0, 20.0)),
                            ImageNode {
                                image: if selected {
                                    button_style.press.clone()
                                } else {
                                    button_style.normal.clone()
                                },
                                image_mode: NodeImageMode::Stretch,
                                ..default()
                            },
                            button_style.clone(),
                        ))
                        .observe(on_floor_button)
                        .with_children(|button| {
                            button.spawn((
                                Text::new(floor_label(def)),
                                TextColor(if selected {
                                    Color::WHITE
                                } else {
                                    Color::srgb(0.8, 0.8, 0.8)
                                }),
                                button_label(),
                            ));
                        });
                }
            }
        }

        // the auto-move toggle (`GDR_WM_BTN_AUTO_MOVE`); the back-to-world
        // button lives in the title strip and is spawned on the root below
        let follow_style = ImageButtonStyle {
            normal: asset_server.load(format!("{FOLLOW_BTN_DDJ}.ddj")),
            hover: asset_server.load(format!("{FOLLOW_BTN_DDJ}_focus.ddj")),
            press: asset_server.load(format!("{FOLLOW_BTN_DDJ}_press.ddj")),
            ..Default::default()
        };
        content
            .spawn((
                Button,
                Hovered::default(),
                label_box(AUTO_MOVE_BTN_RECT),
                ImageNode {
                    image: follow_style.normal.clone(),
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                },
                follow_style,
            ))
            .observe(on_follow_button)
            .with_children(|button| {
                button.spawn((
                    WmFollowLabel,
                    Text::new(follow_label(&ui_strings, follow.0)),
                    FitText::default(),
                    TextColor(Color::srgb(0.92, 0.92, 0.92)),
                    button_label(),
                ));
            });
    });

    // `GDR_WM_BTN_TO_WMAP` (back to the world map from a city map): vanilla
    // puts it at `590,10`, inside the title strip beside the close button, so
    // it is a child of the window root rather than of the content area. From the
    // map of a fortress no way leads there [F OpenVSRO, e404152d5].
    if map.is_some_and(|map| map.id != 0 && !map.is_fortress()) {
        let world_style = ImageButtonStyle {
            normal: asset_server.load(format!("{WORLD_BTN_DDJ}.ddj")),
            hover: asset_server.load(format!("{WORLD_BTN_DDJ}_focus.ddj")),
            press: asset_server.load(format!("{WORLD_BTN_DDJ}_press.ddj")),
            ..Default::default()
        };
        commands.entity(window.root).with_children(|root| {
            root.spawn((
                WmWorldButton,
                Button,
                Hovered::default(),
                abs_node(TO_WMAP_BTN_RECT, s),
                ImageNode {
                    image: world_style.normal.clone(),
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                },
                world_style,
            ))
            .observe(on_world_button);
        });
    }
}

/// The follow toggle's label: vanilla's move-state strings.
fn follow_label(ui_strings: &ClientUiStrings, follow: bool) -> String {
    if follow {
        ui_strings.get_or("UIIT_STT_WORLDMAP_AUTO_MOVE", "Auto Move State")
    } else {
        ui_strings.get_or("UIIT_STT_WORLDMAP_MANUAL_MOVE", "Manual Move State")
    }
    .to_string()
}

/// The map art: 4x4-region tiles for the world map, one scaled image for a
/// city map.
fn spawn_map_images(
    canvas: &mut ChildSpawnerCommands,
    map: &MapDef,
    k: f32,
    asset_server: &AssetServer,
) {
    let whole = Vec2::new(map.logical_w, map.logical_h);
    if map.tiled {
        // tile files are named after their top-left region (min x, max z)
        // and cover 4x4 regions; grid positions without a file fail to load
        // and get hidden by `hide_failed_tiles`.
        let tile = Vec2::splat(4.0 * DU_PER_REGION * k);
        let mut tz = map.z2 + 3;
        while tz <= map.z1 {
            let mut tx = map.x1;
            while tx + 3 <= map.x2 {
                let origin =
                    map.project(tx as f32 * DU_PER_REGION, (tz + 1) as f32 * DU_PER_REGION);
                canvas.spawn((
                    map_tile(origin, tile, whole),
                    ImageNode {
                        image: asset_server
                            .load(media_path(&format!("{}{}x{}.ddj", map.texture, tx, tz))),
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    },
                    Pickable::IGNORE,
                ));
                tx += 4;
            }
            tz += 4;
        }
    } else {
        // the art occupies the used_w x used_h sub-rect of the texture; draw
        // the full texture scaled so that sub-rect spans the logical size
        // (the overhang holds padding and is clipped by the viewport)
        let full_w = map.tex_w * map.logical_w / map.used_w.max(1.0);
        let full_h = map.tex_h * map.logical_h / map.used_h.max(1.0);
        canvas.spawn((
            map_part(Vec2::ZERO, Vec2::new(full_w, full_h), whole),
            ImageNode {
                image: asset_server.load(media_path(&map.texture)),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
            Pickable::IGNORE,
        ));
    }
}

/// A dungeon floor's map art: one 256px `{prefix}{x}x{z}.ddj` tile per
/// region cell over the floor's inclusive rect; missing tiles fail to load
/// and get hidden like the world map's grid gaps.
fn spawn_dungeon_map_images(
    canvas: &mut ChildSpawnerCommands,
    def: &DungeonMapDef,
    asset_server: &AssetServer,
) {
    let k = def.px_per_du();
    let whole = Vec2::new(def.logical_w, def.logical_h);
    let tile = Vec2::splat(DU_PER_REGION * k);
    for tz in def.z2..=def.z1 {
        for tx in def.x1..=def.x2 {
            let origin = def.project(tx as f32 * DU_PER_REGION, (tz + 1) as f32 * DU_PER_REGION);
            canvas.spawn((
                map_tile(origin, tile, whole),
                ImageNode {
                    image: asset_server
                        .load(media_path(&format!("{}{}x{}.ddj", def.tile_prefix, tx, tz))),
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                },
                Pickable::IGNORE,
            ));
        }
    }
}

/// The box of a button whose label stands in its middle.
fn label_box(rect: (f32, f32, f32, f32)) -> Node {
    Node {
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..abs_node(rect, hud_scale())
    }
}

/// The point of the map a name hangs from by the middle of its upper edge.
/// The point is 0 wide, so that the name stands over on both sides alike.
fn name_anchor((left, top): (Val, Val)) -> impl Bundle {
    let node = Node {
        position_type: PositionType::Absolute,
        left,
        top,
        width: Val::ZERO,
        justify_content: JustifyContent::Center,
        ..default()
    };
    (node, Pickable::IGNORE)
}

fn name_text(fonts: &FontAssets, name: &str, weight: FontWeight) -> impl Bundle {
    (
        Text::new(name),
        TextFont {
            font: fonts.two.clone().into(),
            font_size: FontSize::Px(text_px(font_index_px(0), hud_scale())),
            weight,
            ..default()
        },
        TextLayout::no_wrap(),
        Pickable::IGNORE,
    )
}

/// What the picture of a fortress on the map of the world says when pointed at: its name and size
/// and who holds it [F OpenVSRO, e404152d5]. `name_key` is the name of the map behind it, which can
/// be that of a city.
fn fortress_tip(tables: &Tables, holders: &FortressHolders, name_key: &str) -> Option<Tooltip> {
    let mut fortresses = tables.fortresses.rows().iter();
    let fortress = fortresses.find(|row| row.name_key == name_key)?;
    let text = |key, fallback| tables.ui_strings.get_or(key, fallback);
    let size = match fortress.small {
        0 => text("UIIT_STT_FORT_SCALE_BIG", "Large"),
        _ => text("UIIT_STT_FORT_SCALE_SMALL", "Small"),
    };
    let name = tables.text_names.name(name_key);
    let mut lines = vec![format!("{}({size})", name.unwrap_or(&fortress.codename))];
    if let Some(holder) = holders.of(fortress.id) {
        let holds = text("UIIT_STT_FORT_OFFICAL_OCCUPYGUILD", "Occupying guild");
        lines.push(format!("{holds} : {}", holder.guild));
        let master = text("UIIT_STT_MAP_FORTRESS_GUILD_MASTER", "Guild Master: %s");
        lines.push(master.replacen("%s", &holder.master, 1));
        if !holder.greeting.is_empty() {
            lines.push(holder.greeting.clone());
        }
    }
    Some(Tooltip::plain(lines.join("\n")))
}

/// The localinfo POIs of the current map: all pictures, and the names over
/// them. The name of a capital belongs on the plate at the foot of its button.
fn spawn_pois(
    canvas: &mut ChildSpawnerCommands,
    tables: &Tables,
    holders: &FortressHolders,
    map: &MapDef,
    fonts: &FontAssets,
    asset_server: &AssetServer,
) {
    let Some(table) = tables.world_map.table() else {
        return;
    };
    let whole = Vec2::new(map.logical_w, map.logical_h);
    let (labels, icons): (Vec<_>, Vec<_>) = table
        .pois_for(map.id)
        .partition(|poi| matches!(poi.kind, PoiKind::Label(_)));
    for poi in icons.into_iter().chain(labels) {
        let at = poi.map_px(map);
        match &poi.kind {
            PoiKind::Label(key) => {
                let Some(name) = tables.text_names.name(key) else {
                    continue;
                };
                let [r, g, b] = poi.color;
                let weight = if poi.bold {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                };
                let anchor = name_anchor(on_map(at, whole));
                canvas.spawn(anchor).with_children(|anchor| {
                    let mut text = anchor.spawn(name_text(fonts, name, weight));
                    text.insert(TextColor(Color::srgb_u8(r, g, b)));
                    if poi.shadow {
                        text.insert(TextShadow {
                            offset: Vec2::ONE,
                            color: Color::BLACK,
                        });
                    }
                });
            }
            PoiKind::Icon(path) => {
                let size = if poi.w > 0.0 {
                    Vec2::new(poi.w, poi.h)
                } else {
                    Vec2::splat(16.0)
                };
                // top-left anchored at the data point
                let node = map_part(at, size, whole);
                let image = ImageNode {
                    image: asset_server.load(media_path(path)),
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                };
                if let Some(link_map) = poi.link_map {
                    let mut button = canvas.spawn((
                        WmCityButton { link_map },
                        Button,
                        Hovered::default(),
                        node,
                        image,
                    ));
                    button.observe(on_city_button);
                    let behind = table.map(link_map);
                    let tip = behind.and_then(|map| fortress_tip(tables, holders, &map.name_key));
                    if let Some(tip) = tip {
                        button.insert(TooltipSource(tip));
                    }
                } else {
                    canvas.spawn((node, image, Pickable::IGNORE));
                }
            }
        }
    }
}

fn on_close_button(_: On<Activate>, mut state: ResMut<WorldMapState>) {
    state.open = false;
}

fn on_floor_button(
    activate: On<Activate>,
    buttons: Query<&WmFloorButton>,
    mut state: ResMut<WorldMapState>,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    if state.dungeon_map != Some((button.region, button.map_id)) {
        state.dungeon_map = Some((button.region, button.map_id));
        state.center_on_player = true;
    }
}

fn on_world_button(_: On<Activate>, mut state: ResMut<WorldMapState>) {
    state.current_map = 0;
    state.center_on_player = true;
}

fn on_follow_button(_: On<Activate>, mut follow: ResMut<WorldMapFollow>) {
    follow.0 = !follow.0;
}

/// Repaint the follow toggle's label when the mode flips.
pub fn update_follow_label(
    follow: Res<WorldMapFollow>,
    tables: Res<Tables>,
    mut labels: Query<&mut Text, With<WmFollowLabel>>,
) {
    let ui_strings = &tables.ui_strings;
    if !follow.is_changed() {
        return;
    }
    for mut text in labels.iter_mut() {
        text.0 = follow_label(&ui_strings, follow.0);
    }
}

fn on_city_button(
    activate: On<Activate>,
    buttons: Query<&WmCityButton>,
    mut state: ResMut<WorldMapState>,
) {
    if let Ok(button) = buttons.get(activate.entity) {
        state.current_map = button.link_map;
        state.center_on_player = true;
    }
}

/// Drag-to-pan: remember the canvas offset, then move it with the pointer. Not with the right
/// button, which puts the mark of the player ([`plant`]).
fn on_pan_start(
    drag: On<PointerDragStart>,
    viewports: Query<Entity, With<WmViewport>>,
    canvases: Query<&Node, With<WmCanvas>>,
    mut commands: Commands,
) {
    if drag.button == PointerButton::Secondary {
        return;
    }
    let (Ok(viewport), Ok(node)) = (viewports.single(), canvases.single()) else {
        return;
    };
    let (Val::Px(left), Val::Px(top)) = (node.left, node.top) else {
        return;
    };
    commands
        .entity(viewport)
        .insert(WmPanStart(Vec2::new(left, top)));
}

fn on_pan(
    drag: On<PointerDrag>,
    starts: Query<&WmPanStart>,
    mut canvases: Query<(&WmCanvas, &mut Node)>,
    mut follow: ResMut<WorldMapFollow>,
    screen: UiScreen,
) {
    if drag.button == PointerButton::Secondary {
        return;
    }
    let Ok(start) = starts.get(drag.entity) else {
        return;
    };
    let Ok((canvas, mut node)) = canvases.single_mut() else {
        return;
    };
    // a manual pan takes over from auto-follow
    if follow.0 {
        follow.0 = false;
    }
    let target = start.0 + screen.ui(drag.distance);
    apply_pan(canvas, &mut node, target);
}

/// Where the upper left corner of the canvas goes when it grows by `growth`, so that what is under
/// the pointer stays there. Both places count from the corner of the viewport.
fn zoomed_about(pointer: Vec2, corner: Vec2, growth: f32) -> Vec2 {
    pointer - (pointer - corner) * growth
}

/// The wheel enlarges the map around the pointer.
fn on_wheel(
    mut wheel: On<PointerScroll>,
    viewports: Query<(&ComputedNode, &UiGlobalTransform)>,
    mut canvases: Query<(&mut WmCanvas, &mut Node)>,
    mut follow: ResMut<WorldMapFollow>,
    pixels_per_line: Res<MouseScrollPixelsPerLine>,
    screen: UiScreen,
) {
    wheel.propagate(false);
    let (Ok((view, place)), Ok((mut canvas, mut node)), Some(pointer)) = (
        viewports.get(wheel.entity),
        canvases.single_mut(),
        screen.cursor(),
    ) else {
        return;
    };
    let (Val::Px(left), Val::Px(top)) = (node.left, node.top) else {
        return;
    };
    let turned = notches(wheel.unit, wheel.y, *pixels_per_line);
    let zoom = (canvas.zoom * ZOOM_NOTCH.powf(turned)).clamp(1.0, ZOOM_MAX);
    if zoom == canvas.zoom {
        return;
    }
    // like a pan, it takes over from auto-follow, which would put the player in the middle
    if follow.0 {
        follow.0 = false;
    }
    let view_corner = (place.translation - view.size() / 2.0) * view.inverse_scale_factor();
    let growth = zoom / canvas.zoom;
    let target = zoomed_about(pointer - view_corner, Vec2::new(left, top), growth);
    canvas.zoom = zoom;
    node.width = px(canvas.size().x);
    node.height = px(canvas.size().y);
    apply_pan(&canvas, &mut node, target);
}

/// Clamp the canvas offset so the viewport never shows past the map edge
/// (small maps center instead).
fn apply_pan(canvas: &WmCanvas, node: &mut Node, target: Vec2) {
    let s = hud_scale();
    let view = Vec2::new(CONTENT_W, CONTENT_H) * s;
    let clamp_axis = |value: f32, canvas_extent: f32, view_extent: f32| {
        if canvas_extent <= view_extent {
            (view_extent - canvas_extent) * 0.5
        } else {
            value.clamp(view_extent - canvas_extent, 0.0)
        }
    };
    node.left = Val::Px(clamp_axis(target.x, canvas.size().x, view.x));
    node.top = Val::Px(clamp_axis(target.y, canvas.size().y, view.y));
}

/// Per-frame while open: place/rotate the player arrow and run the one-shot
/// center-on-player.
pub fn update_world_map_arrow(
    mut state: ResMut<WorldMapState>,
    follow: Res<WorldMapFollow>,
    tables: Res<Tables>,
    origin: Res<WorldOrigin>,
    player: Query<&Transform, With<Player>>,
    mut canvases: Query<(&WmCanvas, &mut Node), Without<WmArrow>>,
    mut arrows: Query<(&mut Node, &mut UiTransform, &mut Visibility), With<WmArrow>>,
) {
    let worldmap = &tables.world_map;
    if !state.open {
        return;
    }
    let (Some(table), Ok(player_tf)) = (worldmap.table(), player.single()) else {
        return;
    };
    let Ok((mut arrow_node, mut ui_transform, mut visibility)) = arrows.single_mut() else {
        return;
    };
    let Ok((canvas, mut canvas_node)) = canvases.single_mut() else {
        return;
    };
    let s = hud_scale();

    let Some((is_on_map, at)) = canvas.share(table, player_global_xz(&origin, player_tf)) else {
        return;
    };
    *visibility = if is_on_map {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    (arrow_node.left, arrow_node.top) = on_map(at, Vec2::ONE);

    let rotation = arrow_turn(player_tf);
    if ui_transform.rotation != rotation {
        ui_transform.rotation = rotation;
    }

    // auto-follow keeps the player centered every frame; the one-shot
    // `center_on_player` covers open/map-switch jumps while in manual mode
    if follow.0 || state.center_on_player {
        let view = Vec2::new(CONTENT_W, CONTENT_H) * s;
        apply_pan(canvas, &mut canvas_node, view * 0.5 - at * canvas.size());
        // bypass_change_detection: this is a render-side one-shot, not a
        // state change the rebuild system should react to
        state.bypass_change_detection().center_on_player = false;
    }
}

/// The pixels of the screen that a tile covers on a canvas of `size`. Two tiles side by side have
/// their common edge at the same one.
fn on_whole_pixels(covers: Rect, size: Vec2) -> Rect {
    Rect::from_corners((covers.min * size).round(), (covers.max * size).round())
}

/// Lays the tiles without a seam. The original draws them on whole pixels in their own size
/// [F OpenVSRO, e404152d5]; ours grow with the map, where two things draw a line between them.
/// The layout rounds the place of a node in its parent, but its size by its place on the screen,
/// which can leave a pixel free: so the tiles are rounded here. And at the edge of a picture the
/// filter mixes in the opposite one: so half a pixel of the picture is left out all around.
pub fn lay_tiles(
    canvases: Query<(&WmCanvas, &ComputedNode)>,
    images: Res<Assets<Image>>,
    mut tiles: Query<(&WmTile, &mut Node, &mut ImageNode)>,
) {
    let Ok((canvas, laid_out)) = canvases.single() else {
        return;
    };
    let pixel = laid_out.inverse_scale_factor();
    for (tile, mut node, mut image) in &mut tiles {
        let at = on_whole_pixels(tile.0, canvas.size() / pixel);
        let [left, top] = (at.min * pixel).to_array().map(px);
        let [width, height] = (at.size() * pixel).to_array().map(px);
        if [node.left, node.top, node.width, node.height] != [left, top, width, height] {
            (node.left, node.top) = (left, top);
            (node.width, node.height) = (width, height);
        }
        if image.rect.is_none() {
            if let Some(picture) = images.get(&image.image) {
                image.rect = Some(Rect::from_corners(Vec2::ZERO, picture.size_f32()).inflate(-0.5));
            }
        }
    }
}

/// Hide world-map tiles whose file doesn't exist (the 33x11 grid has gaps).
pub fn hide_failed_tiles(
    asset_server: Res<AssetServer>,
    mut tiles: Query<(&ImageNode, &mut Visibility), With<WmTile>>,
) {
    for (image, mut visibility) in tiles.iter_mut() {
        let failed = matches!(
            asset_server.get_load_state(image.image.id()),
            Some(LoadState::Failed(_))
        );
        let wanted = if failed {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
        if *visibility != wanted {
            *visibility = wanted;
        }
    }
}

/// OnExit cleanup.
pub fn cleanup_world_map(
    mut commands: Commands,
    windows: Query<Entity, With<WmWindowRoot>>,
    mut state: ResMut<WorldMapState>,
) {
    for entity in windows.iter() {
        commands.entity(entity).despawn();
    }
    *state = WorldMapState::default();
}

#[cfg(test)]
mod test {
    use sro_textdata::Table;

    use super::*;
    use crate::assets::textdata::zonenames::ZoneNames;
    use crate::plugins::textdata::ClientZoneNames;

    /// Side by side at every size of the map, also where a tile is no whole number of pixels.
    #[test]
    fn two_tiles_share_their_edge() {
        let whole = Vec2::new(4224.0, 1408.0);
        let tile = |nth: f32| {
            let corner = Vec2::new(nth * 128.0, 0.0);
            Rect::from_corners(corner / whole, (corner + 128.0) / whole)
        };
        for zoom in [1.25, 1.5, 1.871, 3.3, 7.77] {
            for nth in 0..32 {
                let [this, next] = [nth, nth + 1].map(|nth| {
                    let at = on_whole_pixels(tile(nth as f32), whole * zoom);
                    assert_eq!(at, Rect::from_corners(at.min.round(), at.max.round()));
                    at
                });
                assert_eq!(this.max.x, next.min.x, "{nth} at {zoom}");
            }
        }
    }

    /// A click on the map finds the place that is drawn there.
    #[test]
    fn a_place_of_the_map_is_where_it_is_drawn() {
        let row = "#section\tWLocalmap\t\t\n\
            1003\t1\tF\tf.ddj\t1024\t1024\t727\t1024\t727\t1024\t68\t64\t73\t57\t0\t192\t96\t48\tF\tSN_F\t0\txxx\t\n";
        let maps = WorldMapTable::parse(row, "").unwrap();
        let canvas = WmCanvas {
            whole: Vec2::new(727.0, 1024.0),
            zoom: 1.0,
            shows: (1003, None),
        };
        let place = (70.3 * 1920.0, 60.8 * 1920.0);
        let (_, share) = canvas.share(&maps, place).unwrap();
        let (x, z) = canvas.place(&maps, share).unwrap();
        assert!(
            (x - place.0).abs() < 2.0 && (z - place.1).abs() < 2.0,
            "{x} {z}"
        );
    }

    /// Where the row with the name of a fortress is switched off, its land still has it.
    #[test]
    fn the_map_of_a_fortress_has_its_name() {
        let row = "#section\tWLocalmap\t\t\n\
            1003\t1\tF\tf.ddj\t1024\t1024\t727\t1024\t727\t1024\t68\t64\t73\t57\t0\t192\t96\t48\tF\tSN_F\t0\txxx\t\n";
        let maps = WorldMapTable::parse(row, "").unwrap();
        let map = maps.map(1003).unwrap();
        let land = ZoneNames::parse("1\t15430\t\t\t\t\t\t\t\tFort F\n").unwrap();
        let tables = Tables {
            zone_names: ClientZoneNames::from_table(land),
            ..default()
        };
        assert_eq!(title_of(map, &tables), "Fort F");
        assert_eq!(title_of(map, &default()), "World map");
    }

    /// The names are the rows' own words where the texts are missing, as here.
    #[test]
    fn a_fortress_on_the_map_says_who_holds_it() {
        let row = "1\t6\tFORTRESS_A\t\tSN_A\tGATE\t1\t0\t0\t0\t0\t0\t\t\n";
        let tables = Tables {
            fortresses: Table::parse(row).unwrap(),
            ..default()
        };
        let tip = |holders: FortressHolders, key| fortress_tip(&tables, &holders, key);
        let nobodys = tip(default(), "SN_A");
        assert_eq!(nobodys, Some(Tooltip::plain("FORTRESS_A(Small)")));
        let reds = tip(FortressHolders::with(6, "Reds", "Hero"), "SN_A");
        let says = "FORTRESS_A(Small)\nOccupying guild : Reds\nGuild Master: Hero";
        assert_eq!(reds, Some(Tooltip::plain(says)));
        let greets = FortressHolders::with(6, "Reds", "Hero").greeting(6, "Ours!");
        let says = format!("{says}\nOurs!");
        assert_eq!(tip(greets, "SN_A"), Some(Tooltip::plain(says)));
        assert_eq!(tip(default(), "SN_CITY"), None);
    }

    /// The place of the map under the pointer is still there after a turn of the wheel, and what
    /// lies on the map keeps its share of it.
    #[test]
    fn the_wheel_enlarges_the_map_around_the_pointer() {
        let (pointer, corner) = (Vec2::new(300.0, 100.0), Vec2::new(-200.0, -60.0));
        let there = zoomed_about(pointer, corner, 2.0);
        assert_eq!(there, Vec2::new(-700.0, -220.0));
        assert_eq!((pointer - there) / 2.0, pointer - corner);
        let place = on_map(Vec2::new(50.0, 30.0), Vec2::new(200.0, 40.0));
        assert_eq!(place, (percent(25.0), percent(75.0)));
    }

    /// The generic location sign is a strip, not a single image: 432 = 12 * 36.
    /// A frame that does not divide the strip would show parts of two signs,
    /// which is how the striped band on the map came about.
    #[test]
    fn the_location_sign_strip_holds_twelve_square_frames() {
        assert_eq!(LOCATION_SIGN_FRAME, 36.0);
        assert_eq!(
            LOCATION_SIGN_STRIP_WIDTH,
            LOCATION_SIGN_FRAME * LOCATION_SIGN_FRAMES
        );
        let frame = location_sign_frame();
        assert_eq!(frame.min, Vec2::ZERO);
        assert_eq!(frame.max, Vec2::splat(LOCATION_SIGN_FRAME));
        assert!(frame.max.x <= LOCATION_SIGN_STRIP_WIDTH);
    }

    /// `ginterface.txt:240` `GDR_WORLDMAP` `Rect="100,100,652,424"`: the
    /// content box must reconstruct that outer size, and the spawn anchor must
    /// be the rect's own origin in the classic tree's 1024x768 design space —
    /// before #318 both anchor values (200/40) derived from nothing.
    #[test]
    fn window_anchor_comes_from_the_vanilla_rect() {
        assert_eq!(
            game_window::outer_size((CONTENT_W, CONTENT_H)),
            (652.0, 424.0)
        );
        assert_eq!(WINDOW_RIGHT, 1024.0 - 100.0 - 652.0);
        assert_eq!(WINDOW_TOP, 100.0);
    }

    /// `ifworldmap.txt`: id 6 is 16x16 at `590,10` — inside the chrome's title
    /// band (y 6..28), not over the map; id 20 is 96x**28** at `543,43`, which
    /// is content-local `(531,7)` and leaves vanilla's 1px right margin.
    #[test]
    fn button_rects_match_ifworldmap() {
        assert_eq!(TO_WMAP_BTN_RECT, (590.0, 10.0, 16.0, 16.0));
        let (_, y, _, h) = TO_WMAP_BTN_RECT;
        assert!(y >= 6.0 && y + h <= 28.0, "id 6 must sit in the title band");

        let (x, y, w, h) = AUTO_MOVE_BTN_RECT;
        assert_eq!(
            (
                x + game_window::FRAME_VIS_SIDE + game_window::CHROME_PAD,
                y + game_window::CONTENT_TOP,
                w,
                h
            ),
            (543.0, 43.0, 96.0, 28.0)
        );
        assert_eq!(CONTENT_W - x - w, 1.0);
    }
}

/// Show a party marker's name while it is hovered.
///
/// The label is a hidden child spawned with the marker, so this only flips
/// visibility — no tooltip rig, no observers, and nothing to clean up when the
/// world map rebuilds its canvas (which it does on every roster position
/// update, taking the labels with it).
pub fn update_marker_labels(
    markers: Query<(&Hovered, &Children), With<WmMarkerSign>>,
    mut labels: Query<&mut Visibility, With<WmMarkerLabel>>,
) {
    for (hovered, children) in markers.iter() {
        let wanted = if hovered.get() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        for child in children.iter() {
            if let Ok(mut visibility) = labels.get_mut(child) {
                if *visibility != wanted {
                    *visibility = wanted;
                }
            }
        }
    }
}
