//! Spawn HUD controls straight from the original's resinfo layout files.
//!
//! Idea: the original never hard-codes a window. Every window is a retained
//! tree read from `Media.pk2\resinfo\*.txt` ("Interface Text"): each control
//! carries its own rect, art (`DDJ` + UV corners), colours, text key and
//! alignment, and the window's code only finds its children *by control ID*
//! to give them behaviour. Our HUD windows instead copy those rects into Rust
//! constants by hand, one citation comment each. This module is the other
//! way round: a window asks for the controls it wants, gets one Bevy UI node
//! per control placed and painted from the data, and binds behaviour through
//! the returned [`LayoutEntities`] map. The layout then matches the original
//! by construction instead of by transcription.
//!
//! What the data alone decides (spec: the ferdoran/silkroad-re UI notes,
//! measured over all 238 Interface Text files):
//!
//! - **Placement.** `Rect` is window-local and absolute for every control,
//!   nested or not, so all controls of a window are siblings under one parent.
//! - **Draw order.** The first control listed is the topmost, so controls are
//!   spawned in reverse and Bevy's later-sibling-on-top rule reproduces it.
//! - **Frames.** A `DDJ` ending in `_` is not a file but the prefix of an
//!   8-piece frame (`left_up … right_down`, no centre). Pieces are laid out
//!   from their own art sizes once loaded, with the same 1-unit join overlap
//!   as `game_window`'s chrome. A piece missing from the data is left out.
//!   A `CIFStretchWnd` has art for six: its top and its bottom are the left
//!   and the right side, a quarter turned
//!   [F OpenVSRO, e404152d5: `CIFStretchWnd::LoadFrameTextures`].
//!   A `CIFBarWnd` has three in a row: `left` and `right`, as wide as their
//!   art, and `mid` between them. Its text is in the middle, whatever the
//!   data says [F OpenVSRO, e404152d5: `CIFBarWnd::OnCreate`].
//! - **Tiles.** `CIFNormalTile` repeats its art instead of stretching it.
//! - **Pointer.** A frame and a tile take the pointer where they stand, so no
//!   click on a window reaches the world. Other art, text, strips and grids of
//!   cells let it through, and a button takes it for itself.
//! - **Captions.** The `Text` of a frame is its caption, set by `HAlign`,
//!   `VAlign` and `ClientRect` like any text. A `CIFSubFrame` always has one,
//!   for its window to write into as into a label. Where the data sets no
//!   `ClientRect` the caption lies in the band across the top of the art: right
//!   of its left corner, left of its right one, centred over its top piece.
//! - **Gauges.** A `CIFGauge` crops its art to how full it is
//!   ([`crate::gauge`]).
//! - **Slot grids.** A `CIFLattice`'s prefix names cell images, not a
//!   frame ([`crate::lattice`]).
//! - **Buttons.** The button family (`CIFButton`, `CIFCheckBox`, …) becomes
//!   its `bevy_ui_widgets` widget ([`crate::widget`]) with its state images,
//!   found next to its base image by name ending ([`crate::skin`]).
//! - **Atlas cut-outs.** `UV_LT`/`UV_RB` other than the full `0,0`-`1,1`
//!   select a sub-rect of the art; it is converted to pixels once the image's
//!   size is known.
//! - **Sprite sheets.** A control with an animation set (`FrameCount`, …)
//!   pages its cut through the tiles of its art ([`crate::flipbook`]).
//! - **Text.** `Text` is a `textuisystem` key, drawn in the control's
//!   `FontColor` with its `HAlign`/`VAlign`, inside the margins its
//!   `ClientRect` gives (left, top, right, bottom)
//!   [F OpenVSRO, e404152d5: `SetClientMargins`]. A line wider than that gets a
//!   smaller font ([`crate::fit`]).
//! - **Art-sized controls.** A `Rect` with a zero width or height (`0,299,0,0`
//!   for the skill window's SP box, `56,339,0,0` for every party button) means
//!   "as big as the art": the size is taken from the image (or its UV cut)
//!   once it has loaded. Most decorations and buttons in the corpus are
//!   authored this way.
//! - **`Color` is not a tint.** It is an editor colour: sibling controls carry
//!   unrelated random values (`255,72,211,143` on the SP box, `255,23,197,62`
//!   on the number next to it, `255,207,364,303` — not even a colour — on the
//!   party sub-frame), so painting with it would dye every piece of art. Art
//!   is drawn untinted, like the original.
//!
//! What the caller still decides: which controls to spawn, the face of the
//! font (the `FontIndex` → face mapping is [U] in this client, see
//! `FontAssets`), and all behaviour. The size is the data's.

use std::collections::HashMap;

use bevy::prelude::*;
use bevy::text::{EditableText, LineHeight};
use bevy::ui::UiSystems;
use bevy::ui_widgets::TextInput;
use sro_layout::kind::{kind_of, Kind};
use sro_layout::resinfo::{Element, InterfaceText, Section, Value};
use sro_layout::tree::{self, CtlKey, IRect, LayoutNode};

use crate::fit::{fit_texts, FitText};
use crate::flipbook::{turn_pages, LayoutFlipbook};
use crate::gauge::{fill_gauges, insert_gauge};
use crate::lattice::{resolve_layout_lattices, LayoutLattice, CELL_PIECES};
use crate::loader::InterfaceTextAsset;
use crate::node::{abs_node, quarter_turned, text_px};
use crate::properties::{font_index_px, Properties};
use crate::skin::{drawable, update_button_labels, update_image_button_visuals};
use crate::strings::UiStrings;
use crate::widget::insert_widget;

/// Registers the layout cache, the systems that finish art-size-dependent
/// controls (atlas cut-outs, frames, slot grids) once their images have loaded,
/// the paging of sprite sheets, the one system that shows each button's state
/// image, and the one that fits texts into their controls, in every scene.
pub struct HudLayoutPlugin;

impl Plugin for HudLayoutPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HudLayouts>()
            .add_systems(
                Update,
                (
                    resolve_layout_art,
                    // over the cut `resolve_layout_art` writes once the art has loaded
                    turn_pages.after(resolve_layout_art),
                    resolve_layout_frames,
                    resolve_layout_lattices,
                    fill_gauges,
                    update_image_button_visuals,
                    update_button_labels,
                ),
            )
            .add_systems(PostUpdate, fit_texts.after(UiSystems::PostLayout));
    }
}

/// The name of a layout file of our own begins so.
pub const OWN_LAYOUT_PREFIX: &str = "or_";
/// Where our layout files lie, under the repository's `assets/`.
pub const OWN_LAYOUT_DIR: &str = "ui/layout";

/// The resinfo files windows have asked for, by file name (`ifskill.txt`).
///
/// Loading is asynchronous like every other PK2 read, so a window requests
/// its file early and builds the data-driven part of itself on the first
/// frame [`HudLayouts::get`] answers.
#[derive(Resource, Default)]
pub struct HudLayouts {
    files: HashMap<String, Handle<InterfaceTextAsset>>,
}

impl HudLayouts {
    /// Start loading `file` (idempotent): from `Media.pk2\resinfo\`, or a
    /// layout of our own (`or_…`) from `assets/ui/layout/`.
    pub fn request(&mut self, asset_server: &AssetServer, file: &str) {
        let path = match file.starts_with(OWN_LAYOUT_PREFIX) {
            true => format!("{OWN_LAYOUT_DIR}/{file}"),
            false => format!("media://resinfo/{file}"),
        };
        self.files
            .entry(file.to_string())
            .or_insert_with(|| asset_server.load(path));
    }

    /// The parsed file, once loaded.
    pub fn get<'a>(
        &self,
        file: &str,
        assets: &'a Assets<InterfaceTextAsset>,
    ) -> Option<&'a InterfaceText> {
        assets.get(self.files.get(file)?).map(|asset| &asset.0)
    }

    /// Whether `file` was requested and its load failed (missing from the
    /// user's PK2, or not Interface Text), so a waiting window can give up.
    pub fn failed(&self, file: &str, asset_server: &AssetServer) -> bool {
        self.files
            .get(file)
            .is_some_and(|handle| asset_server.load_state(handle).is_failed())
    }
}

/// The section that declares the control named `control`.
///
/// Windows are looked up by a control they are known to contain rather than
/// by section name: most files name their main section `Create`, so the name
/// alone does not say which window it is.
pub fn section_with<'a>(text: &'a InterfaceText, control: &str) -> Option<&'a Section> {
    text.0
        .iter()
        .find(|section| section.structs.iter().any(|e| e.name == control))
}

/// A section's control by name.
pub fn control<'a>(section: &'a Section, name: &str) -> Option<&'a Element> {
    section.structs.iter().find(|e| e.name == name)
}

/// A section's control by its `ID` — how the original's window code finds
/// its children.
pub fn control_by_id(section: &Section, id: i32) -> Option<&Element> {
    section
        .structs
        .iter()
        .find(|e| matches!(e.entries.get("ID"), Some(Value::Integer(v)) if *v == id))
}

/// The spawned controls, for binding behaviour.
#[derive(Debug, Default)]
pub struct LayoutEntities {
    pub by_name: HashMap<String, Entity>,
    /// Unique within a window, also for `.2dt`, whose `ID`s repeat.
    pub by_key: HashMap<CtlKey, Entity>,
    pub by_id: HashMap<i32, Entity>,
    /// The `Text` child of each control that has one, by control `ID` — what
    /// a window writes its live values into.
    pub text_by_id: HashMap<i32, Entity>,
}

/// What a control paints, decided from its `DDJ` and class alone.
#[derive(Debug, Clone, PartialEq)]
pub enum Art {
    None,
    /// One image, stretched to the rect (or tiled, for `CIFNormalTile`).
    Image {
        path: String,
        tiled: bool,
    },
    /// A frame of 8 pieces, `{prefix}left_up.ddj` … `{prefix}right_down.ddj`, or a strip of 3.
    Frame {
        prefix: String,
    },
}

/// The 8 frame pieces, in the order [`frame_piece_rects`] returns them.
pub const FRAME_PIECES: [&str; 8] = [
    "left_up",
    "mid_up",
    "right_up",
    "left_side",
    "right_side",
    "left_down",
    "mid_down",
    "right_down",
];

/// The pieces of a `CIFStretchWnd`, in the same order.
const STRETCH_PIECES: [&str; 8] = [
    "left_up",
    "left_side",
    "right_up",
    "left_side",
    "right_side",
    "left_down",
    "right_side",
    "right_down",
];

/// The places of the top and the bottom among the 8.
const LYING: [usize; 2] = [1, 6];

/// A strip: the header or a row of a list.
const BAR_CLASS: &str = "CIFBarWnd";
/// How far the text of a strip stays from its ends.
const BAR_MARGIN: i32 = 5;
/// How far the text of a button stays from its ends: the pictures have a frame of 4 to 5 px. Ours.
const BUTTON_FRAME: f32 = 4.0;
/// A grid of slot cells: its prefix names cell images, not a frame.
const LATTICE_CLASS: &str = "CIFLattice";
/// The art of a tick box that names none, as the five of the message filter
/// [F OpenVSRO, e404152d5].
const CHECK_BOX_ART: &str = "interface\\ifcommon\\com_checkbutton_off.ddj";

/// A resinfo `DDJ` value as an asset path, by the one rule of the data.
pub use sro_textdata::media_path;

/// Classify a control's art.
pub fn art_of(element: &Element) -> Art {
    node_art(&LayoutNode::from_element(element))
}

/// Whether the control is of this class of the resinfo files. A `.2dt` has the
/// class of the later generation in its place, `CNIFButton` for `CIFButton`.
fn is_a(node: &LayoutNode, class: &str) -> bool {
    node.class == class || node.class.strip_prefix("CN") == class.strip_prefix('C')
}

fn node_art(node: &LayoutNode) -> Art {
    match &node.art {
        tree::Art::None if kind_of(&node.class) == Some(Kind::Check) => Art::Image {
            path: media_path(CHECK_BOX_ART),
            tiled: false,
        },
        tree::Art::None => Art::None,
        tree::Art::Frame { prefix } => Art::Frame {
            prefix: media_path(prefix),
        },
        tree::Art::Image(path) => Art::Image {
            path: media_path(path),
            tiled: is_a(node, "CIFNormalTile"),
        },
    }
}

/// The UV corners as a sub-rect selector, or `None` for the whole image.
/// Only `UV_LT` and `UV_RB` are used: every corpus quad is axis-aligned.
pub fn uv_cut(props: &Properties) -> Option<(Vec2, Vec2)> {
    let (lt, rb) = (props.uv_lt, props.uv_rb);
    let whole = lt == Vec2::ZERO && rb == Vec2::ONE;
    // an all-zero quad is a control that never set its UVs: whole image too
    let unset = lt == Vec2::ZERO && rb == Vec2::ZERO;
    (!whole && !unset).then_some((lt, rb))
}

/// The pixel rect of a UV cut against an image of `size` pixels.
pub fn uv_pixel_rect(lt: Vec2, rb: Vec2, size: Vec2) -> Rect {
    Rect::from_corners(lt * size, rb * size)
}

/// Window-unit rects `(x, y, w, h)` of the 8 frame pieces inside a `w`×`h`
/// box, from the pieces' own art sizes (in [`FRAME_PIECES`] order).
///
/// Corners keep their art size; mids and sides span the gap between them and
/// overlap their neighbours by 1 unit, as `game_window`'s chrome does:
/// butt-joined rects can land on fractional pixels when scaled and open a
/// 1px seam, and the frame art is opaque and continuous at the joins.
pub fn frame_piece_rects(w: f32, h: f32, sizes: [Vec2; 8]) -> [(f32, f32, f32, f32); 8] {
    let [lu, mu, ru, ls, rs, ld, md, rd] = sizes;
    [
        (0.0, 0.0, lu.x, lu.y),
        (lu.x - 1.0, 0.0, w - lu.x - ru.x + 2.0, mu.y),
        (w - ru.x, 0.0, ru.x, ru.y),
        (0.0, lu.y - 1.0, ls.x, h - lu.y - ld.y + 2.0),
        (w - rs.x, ru.y - 1.0, rs.x, h - ru.y - rd.y + 2.0),
        (0.0, h - ld.y, ld.x, ld.y),
        (ld.x - 1.0, h - md.y, w - ld.x - rd.x + 2.0, md.y),
        (w - rd.x, h - rd.y, rd.x, rd.y),
    ]
}

/// A control's `Rect` as `(x, y, w, h)` window units — for a window that
/// only needs the data's placement of an area it fills itself (a scroll
/// region, a slot row).
pub fn control_rect(element: &Element) -> (f32, f32, f32, f32) {
    rect_of(&LayoutNode::from_element(element))
}

/// A control of a window that grows upward from its lower edge, as the original's chat and its
/// system messages do with their size button. The file draws the window `window_h` high, and the
/// control keeps its distance to the upper and the lower edge.
pub fn stretched_node((x, y, w, h): (f32, f32, f32, f32), window_h: f32, s: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(x * s),
        top: Val::Px(y * s),
        bottom: Val::Px((window_h - y - h) * s),
        width: Val::Px(w * s),
        ..default()
    }
}

/// A node that keeps its size and stays `bottom` units above the lower edge of its parent.
pub fn lower_edge_node(x: f32, bottom: f32, (w, h): (f32, f32), s: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(x * s),
        bottom: Val::Px(bottom * s),
        width: Val::Px(w * s),
        height: Val::Px(h * s),
        ..default()
    }
}

/// The rect of a control, as the node builders take it.
pub fn rect_of(node: &LayoutNode) -> (f32, f32, f32, f32) {
    let r = node.rect;
    (r.x as f32, r.y as f32, r.w as f32, r.h as f32)
}

/// Spawn `controls` (in file order) as children of `parent` at HUD scale `s`.
///
/// `font` is the face of every text; the size is the control's own.
pub fn spawn_controls<'a>(
    commands: &mut Commands,
    asset_server: &AssetServer,
    strings: &dyn UiStrings,
    font: &TextFont,
    controls: impl DoubleEndedIterator<Item = &'a Element>,
    parent: Entity,
    s: f32,
) -> LayoutEntities {
    let mut out = LayoutEntities::default();
    // first listed = topmost, and Bevy draws later siblings on top
    for element in controls.rev() {
        let node = LayoutNode::from_element(element);
        let (entity, text) = spawn_node(commands, asset_server, strings, font, &node, parent, s);
        out.by_name.insert(element.name.clone(), entity);
        out.by_key.insert(node.key, entity);
        if let Some(Value::Integer(id)) = element.entries.get("ID") {
            out.by_id.insert(*id, entity);
            if let Some(text) = text {
                out.text_by_id.insert(*id, text);
            }
        }
    }
    out
}

/// Spawn one control of a layout tree, without the controls in it, and its
/// `Text` child if it has one. The rect of a `.2dt` control counts from its
/// parent, so `parent` is the control it lies in.
pub fn spawn_node(
    commands: &mut Commands,
    asset_server: &AssetServer,
    strings: &dyn UiStrings,
    font: &TextFont,
    node: &LayoutNode,
    parent: Entity,
    s: f32,
) -> (Entity, Option<Entity>) {
    let rect = rect_of(node);
    let art_sized = rect.2 == 0.0 || rect.3 == 0.0;
    let art = node_art(node);
    // An art-less control is a label: it gets its text node even when the
    // data leaves `Text` empty, because that is the control a window fills
    // with a live value (a counter, a name).
    let is_label = art == Art::None;
    let is_bar = node.class == BAR_CLASS;
    let is_lattice = node.class == LATTICE_CLASS;
    let is_sub_frame = is_a(node, "CIFSubFrame");
    let is_frame = matches!(art, Art::Frame { .. }) && !is_bar && !is_lattice;
    // A frame and a tiled ground are what a window stands on: the pointer over
    // them is the window's and does not reach the world. Pictures and labels
    // on them let it through to them, and a button takes it for itself.
    let stands_on = is_frame || matches!(art, Art::Image { tiled: true, .. });
    let mut entity = commands.spawn((
        Name::new(node.name.clone()),
        abs_node(rect, s),
        if stands_on {
            Pickable::default()
        } else {
            Pickable::IGNORE
        },
        ChildOf(parent),
    ));
    let mut widget_art = None;
    // `Style` 1 (2 of the 63) stretches its art [U]: drawn as an image for now
    let is_gauge = kind_of(&node.class) == Some(Kind::Gauge) && node.style == 0;
    match art {
        Art::None => {}
        Art::Image { path, .. } if is_a(node, "CIFBarWnd") => {
            // The data names any one of the three.
            let stem = path
                .rsplit_once('_')
                .map_or(path.as_str(), |(stem, _)| stem);
            let pieces =
                ["left", "mid", "right"].map(|p| asset_server.load(format!("{stem}_{p}.ddj")));
            entity.with_children(|bar| spawn_bar(bar, pieces));
        }
        Art::Image { path, .. } if is_gauge => {
            insert_gauge(&mut entity, asset_server.load(&path), art_sized, s);
        }
        Art::Image { path, tiled } => {
            let image_mode = if tiled {
                NodeImageMode::Tiled {
                    tile_x: true,
                    tile_y: true,
                    stretch_value: s,
                }
            } else {
                NodeImageMode::Stretch
            };
            let image = asset_server.load(&path);
            entity.insert(ImageNode {
                image: image.clone(),
                image_mode,
                // the margins of its `ClientRect` move the text alone
                visual_box: VisualBox::BorderBox,
                ..default()
            });
            widget_art = Some((path.clone(), image.clone()));
            let cut = node.uv.map(|[lt, rb]| (Vec2::from(lt), Vec2::from(rb)));
            if cut.is_some() || art_sized {
                entity.insert(LayoutArt {
                    image,
                    cut,
                    art_sized,
                    scale: s,
                });
            }
            if let Some(pages) = LayoutFlipbook::of(node) {
                entity.insert(pages);
            }
        }
        Art::Frame { prefix } if is_bar => {
            let pieces = [
                ("left", NodeImageMode::Auto, 0.0),
                ("mid", NodeImageMode::Stretch, 1.0),
                ("right", NodeImageMode::Auto, 0.0),
            ];
            let plate = (abs_node((0.0, 0.0, rect.2, rect.3), s), Pickable::IGNORE);
            entity.with_children(|bar| {
                bar.spawn(plate).with_children(|plate| {
                    for (piece, image_mode, flex_grow) in pieces {
                        plate.spawn((
                            Node {
                                height: Val::Percent(100.0),
                                flex_grow,
                                ..default()
                            },
                            ImageNode {
                                image: asset_server.load(format!("{prefix}{piece}.ddj")),
                                image_mode,
                                ..default()
                            },
                            Pickable::IGNORE,
                        ));
                    }
                });
            });
        }
        Art::Frame { prefix } if is_lattice => {
            entity.insert(LayoutLattice {
                pieces: CELL_PIECES.map(|p| asset_server.load(format!("{prefix}{p}.ddj"))),
                size: IVec2::new(node.rect.w, node.rect.h),
                scale: s,
            });
        }
        Art::Frame { prefix } => {
            let turns_sides = is_a(node, "CIFStretchWnd");
            let pieces = if turns_sides {
                STRETCH_PIECES
            } else {
                FRAME_PIECES
            };
            let has_caption = node.text_key.is_some() || is_sub_frame;
            let unplaced = node.client_rect == IRect::default() && node.valign == 0;
            entity.insert(LayoutFrame {
                pieces: pieces.map(|p| asset_server.load(format!("{prefix}{p}.ddj"))),
                turns_sides,
                size: Vec2::new(rect.2, rect.3),
                scale: s,
                caption_in_band: has_caption && unplaced,
            });
        }
    }
    if let Some(kind) = kind_of(&node.class) {
        let art = widget_art
            .as_ref()
            .map(|(path, image)| (path.as_str(), image));
        insert_widget(&mut entity, asset_server, kind, art);
    }

    // A frame's `Text` (the party sub-frame's `UIIT_STT_PARTY_INFO`) is its
    // caption. A sub-frame has one even when the data leaves it empty: its
    // window writes it, as into a label (the exchange's two). Where it lies
    // the data says, as for every control; a frame's art places what the data
    // leaves unplaced (`LayoutFrame::caption_in_band`).
    let mut text_entity = None;
    let is_edit = kind_of(&node.class) == Some(Kind::Edit);
    // an edit with art of its own still needs its input
    if node.text_key.is_some() || is_label || is_edit || is_sub_frame {
        let key = node.text_key.as_deref().unwrap_or_default();
        let text = strings.get(key).unwrap_or(key).to_string();
        let font_index = usize::try_from(node.font_index).unwrap_or_default();
        let size = text_px(font_index_px(font_index), s);
        let font = TextFont {
            font_size: FontSize::Px(size),
            ..font.clone()
        };
        let (line, layout) = if has_lines(node) {
            // `justify_content` below places the block; within it the lines go the same way
            let justify = match node.halign {
                1 => Justify::Center,
                2 => Justify::Right,
                _ => Justify::Left,
            };
            (LineHeight::default(), TextLayout::justify(justify))
        } else {
            (LineHeight::Px(size), TextLayout::no_wrap())
        };
        let id = entity.id();
        let look = (
            font,
            line,
            layout,
            TextColor(argb(node.font_color)),
            ChildOf(id),
        );
        let mut child = entity.commands();
        let child = if is_edit {
            // the input is the text node itself: `TextInput` takes the keys
            // and the pointer, `EditableText` holds what is typed
            let mut typed = EditableText::new(text);
            typed.visible_lines = Some(1.0);
            typed.allow_newlines = false;
            let whole = Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            };
            child.spawn((TextInput, typed, whole, look))
        } else {
            let mut child = child.spawn((Text::new(text), look, Pickable::IGNORE));
            // the caption of a box stands beside it, not in it
            match kind_of(&node.class) {
                _ if has_lines(node) => {}
                Some(Kind::Check) => {}
                Some(Kind::Button) => {
                    child.insert(FitText::in_frame(BUTTON_FRAME * s));
                }
                _ => {
                    child.insert(FitText::default());
                }
            }
            child
        };
        text_entity = Some(child.id());
        let mut ui = abs_node(rect, s);
        let (margins, halign, valign) = if is_bar {
            let sides = IRect {
                x: BAR_MARGIN,
                w: BAR_MARGIN,
                ..default()
            };
            (sides, 1, 1)
        } else {
            (node.client_rect, node.halign, node.valign)
        };
        let [left, top, right, bottom] =
            [margins.x, margins.y, margins.w, margins.h].map(|margin| Val::Px(margin as f32 * s));
        ui.padding = UiRect::new(left, right, top, bottom);
        ui.justify_content = match align_arm("HAlign", halign) {
            1 => JustifyContent::Center,
            2 => JustifyContent::FlexEnd,
            _ => JustifyContent::FlexStart,
        };
        ui.align_items = match align_arm("VAlign", valign) {
            1 => AlignItems::Center,
            2 => AlignItems::FlexEnd,
            _ => AlignItems::FlexStart,
        };
        entity.insert(ui);
    }
    (entity.id(), text_entity)
}

/// A bar over its whole parent: the caps are as wide as their art asks for at that height, and the
/// middle takes the rest.
fn spawn_bar(parent: &mut ChildSpawnerCommands, [left, mid, right]: [Handle<Image>; 3]) {
    let whole = Node {
        position_type: PositionType::Absolute,
        width: Val::Percent(100.0),
        height: Val::Percent(100.0),
        ..default()
    };
    parent
        .spawn((whole, Pickable::IGNORE))
        .with_children(|bar| {
            for (image, image_mode, flex_grow) in [
                (left, NodeImageMode::Auto, 0.0),
                (mid, NodeImageMode::Stretch, 1.0),
                (right, NodeImageMode::Auto, 0.0),
            ] {
                let node = Node {
                    height: Val::Percent(100.0),
                    flex_grow,
                    ..default()
                };
                let art = ImageNode {
                    image,
                    image_mode,
                    ..default()
                };
                bar.spawn((node, art, Pickable::IGNORE));
            }
        });
}

/// Whether the control breaks its text into lines. All others write one
/// `[F OpenVSRO, e404152d5: CIFStatic]`, and [`FitText`] keeps it in its control.
fn has_lines(node: &LayoutNode) -> bool {
    is_a(node, "CIFTextBox") || is_a(node, "CIFPML")
}

/// `HAlign`/`VAlign`: 0 = start, 1 = centre, 2 = end. The data holds one
/// value outside (`ifnewitemmallmessagebox.txt:868`, `HAlign` 1900); it falls
/// back to the start and says so.
fn align_arm(key: &str, value: i32) -> i32 {
    if !(0..=2).contains(&value) {
        warn!("resinfo: {key}={value} is outside 0..=2; using 0");
        return 0;
    }
    value
}

fn argb(color: u32) -> Color {
    let [a, r, g, b] = color.to_be_bytes();
    Color::srgba_u8(r, g, b, a)
}

/// An image control waiting for its art's pixel size: to cut its UV
/// sub-rect out of it, to take its own size from it (a zero `Rect` extent),
/// or both.
#[derive(Component)]
pub struct LayoutArt {
    pub(crate) image: Handle<Image>,
    cut: Option<(Vec2, Vec2)>,
    art_sized: bool,
    scale: f32,
}

/// A frame control waiting for its 8 pieces' art sizes.
#[derive(Component)]
pub struct LayoutFrame {
    pub(crate) pieces: [Handle<Image>; 8],
    /// The top and the bottom are sides that a quarter turn lays down.
    turns_sides: bool,
    size: Vec2,
    scale: f32,
    /// The frame has a caption and the data says nothing of where: the art
    /// sets the band it lies in, once the pieces' sizes are known.
    caption_in_band: bool,
}

impl LayoutFrame {
    /// The 8-piece frame `prefix` (a media path) around a node of `size`.
    pub(crate) fn of(asset_server: &AssetServer, prefix: &str, size: Vec2, scale: f32) -> Self {
        Self {
            pieces: FRAME_PIECES.map(|p| asset_server.load(format!("{prefix}{p}.ddj"))),
            turns_sides: false,
            size,
            scale,
            caption_in_band: false,
        }
    }
}

/// The padding that puts a frame's caption in the band across the top of its
/// art: right of the left corner, left of the right one, over the height of
/// the top piece (`sizes` in [`FRAME_PIECES`] order, window units).
///
/// `[U]` In the original the program sets where a frame writes its caption, not
/// the data; we derive it from the art, so a frame with art of another size
/// takes its caption along.
fn caption_band(size: Vec2, sizes: [Vec2; 8], s: f32) -> UiRect {
    let [left_up, mid_up, right_up, ..] = sizes;
    UiRect {
        left: Val::Px(left_up.x * s),
        right: Val::Px(right_up.x * s),
        top: Val::ZERO,
        bottom: Val::Px((size.y - mid_up.y).max(0.0) * s),
    }
}

fn resolve_layout_art(
    mut commands: Commands,
    images: Res<Assets<Image>>,
    mut pending: Query<(Entity, &LayoutArt, &mut ImageNode, &mut Node)>,
) {
    for (entity, art, mut image_node, mut node) in &mut pending {
        let Some(image) = images.get(&art.image) else {
            continue;
        };
        let size = image.size_f32();
        let drawn = match art.cut {
            Some((lt, rb)) => {
                let cut = uv_pixel_rect(lt, rb, size);
                image_node.rect = Some(cut);
                cut.size()
            }
            None => size,
        };
        if art.art_sized {
            node.width = Val::Px(drawn.x * art.scale);
            node.height = Val::Px(drawn.y * art.scale);
        }
        commands.entity(entity).remove::<LayoutArt>();
    }
}

fn resolve_layout_frames(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    images: Res<Assets<Image>>,
    pending: Query<(Entity, &LayoutFrame)>,
    mut nodes: Query<&mut Node>,
) {
    for (entity, frame) in &pending {
        // A piece the data does not have is left out once its load has
        // failed or brought a stand-in: `com_lattice_` has only the corners.
        let mut sizes = [None; 8];
        let mut waiting = false;
        for (size, piece) in sizes.iter_mut().zip(&frame.pieces) {
            match images.get(piece) {
                Some(_) => *size = drawable(&images, piece).map(Image::size_f32),
                None => waiting |= !asset_server.load_state(piece).is_failed(),
            }
        }
        if waiting {
            continue;
        }
        if sizes.iter().all(Option::is_none) {
            warn!(
                "resinfo: frame {:?} has none of its 8 pieces",
                frame.pieces[0].path()
            );
        }
        let turned: [bool; 8] =
            std::array::from_fn(|nth| frame.turns_sides && LYING.contains(&nth));
        let mut takes = sizes.map(Option::unwrap_or_default);
        for (size, _) in takes.iter_mut().zip(turned).filter(|(_, turned)| *turned) {
            *size = Vec2::new(size.y, size.x);
        }
        let rects = frame_piece_rects(frame.size.x, frame.size.y, takes);
        if frame.caption_in_band && sizes[..3].iter().all(Option::is_some) {
            if let Ok(mut node) = nodes.get_mut(entity) {
                node.padding = caption_band(frame.size, takes, frame.scale);
                node.align_items = AlignItems::Center;
            }
        }
        let (images, scale) = (frame.pieces.clone(), frame.scale);
        // One command: a window built anew in the same frame has taken its frame
        // away by then, and pieces without a parent would stay on the screen.
        let draw = move |mut frame: EntityWorldMut| {
            frame.remove::<LayoutFrame>().with_children(|parent| {
                for (nth, image) in images.into_iter().enumerate() {
                    if sizes[nth].is_none() {
                        continue;
                    }
                    let (node, turn) = if turned[nth] {
                        quarter_turned(rects[nth], scale)
                    } else {
                        (abs_node(rects[nth], scale), UiTransform::IDENTITY)
                    };
                    parent.spawn((
                        node,
                        turn,
                        ImageNode {
                            image,
                            image_mode: NodeImageMode::Stretch,
                            ..default()
                        },
                        // under any child the window adds to the frame
                        ZIndex(-1),
                        Pickable::IGNORE,
                    ));
                }
            });
        };
        commands.entity(entity).queue_silenced(draw);
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// One section the way the corpus writes it: the bottom box of a window,
    /// two labels over it (listed first, so drawn on top), and a frame.
    fn fixture() -> InterfaceText {
        let body = r#"
            Section = Create,"0","0"
            {
                GDR_LABEL:CIFStatic
                {
                    ClientRect=RECT,"1,6,3,2"
                    Color=COLOR,"255,255,255,255"
                    DDJ=STRING,""
                    FontColor=COLOR,"255,255,217,83"
                    FontIndex=INTEGER,"0"
                    HAlign=INTEGER,"0"
                    ID=INTEGER,"21"
                    Rect=RECT,"14,311,70,12"
                    Style=INTEGER,"0"
                    SubSection=STRING,""
                    Text=STRING,"UIIT_STT_SKILLPOINT"
                    UV_LB=POINT,"0,1"
                    UV_LT=POINT,"0,0"
                    UV_RB=POINT,"1,1"
                    UV_RT=POINT,"1,0"
                    VAlign=INTEGER,"1"
                }
                GDR_BOX:CIFStatic
                {
                    ClientRect=RECT,"0,0,0,0"
                    Color=COLOR,"255,72,211,143"
                    DDJ=STRING,"interface\\skill\\skl_wnd_box.ddj"
                    FontColor=COLOR,"255,255,255,255"
                    FontIndex=INTEGER,"0"
                    HAlign=INTEGER,"0"
                    ID=INTEGER,"20"
                    Rect=RECT,"0,299,364,36"
                    Style=INTEGER,"0"
                    SubSection=STRING,""
                    Text=STRING,""
                    UV_LB=POINT,"0,0.5"
                    UV_LT=POINT,"0,0"
                    UV_RB=POINT,"0.5,0.5"
                    UV_RT=POINT,"0.5,0"
                    VAlign=INTEGER,"0"
                }
                GDR_BUTTON:CIFButton
                {
                    ClientRect=RECT,"0,6,0,0"
                    Color=COLOR,"255,255,255,255"
                    DDJ=STRING,"interface\\ifcommon\\com_button.ddj"
                    FontColor=COLOR,"255,255,255,255"
                    FontIndex=INTEGER,"0"
                    HAlign=INTEGER,"1"
                    ID=INTEGER,"22"
                    Rect=RECT,"20,320,76,24"
                    Style=INTEGER,"0"
                    SubSection=STRING,""
                    Text=STRING,"UIIT_CTL_NO"
                    UV_LB=POINT,"0,1"
                    UV_LT=POINT,"0,0"
                    UV_RB=POINT,"1,1"
                    UV_RT=POINT,"1,0"
                    VAlign=INTEGER,"0"
                }
                GDR_FRAME:CIFFrame
                {
                    ClientRect=RECT,"0,0,0,0"
                    Color=COLOR,"255,255,255,255"
                    DDJ=STRING,"interface\\inventory\\int_window_"
                    FontColor=COLOR,"255,255,255,255"
                    FontIndex=INTEGER,"0"
                    HAlign=INTEGER,"0"
                    ID=INTEGER,"3"
                    Rect=RECT,"6,29,351,270"
                    Style=INTEGER,"0"
                    SubSection=STRING,""
                    Text=STRING,""
                    UV_LB=POINT,"0,1"
                    UV_LT=POINT,"0,0"
                    UV_RB=POINT,"1,1"
                    UV_RT=POINT,"1,0"
                    VAlign=INTEGER,"0"
                }
                GDR_TILE:CIFNormalTile
                {
                    ClientRect=RECT,"0,0,0,0"
                    Color=COLOR,"255,255,255,255"
                    DDJ=STRING,"interface\\ifcommon\\bg_tile.ddj"
                    FontColor=COLOR,"255,255,255,255"
                    FontIndex=INTEGER,"0"
                    HAlign=INTEGER,"0"
                    ID=INTEGER,"4"
                    Rect=RECT,"0,0,10,10"
                    Style=INTEGER,"0"
                    SubSection=STRING,""
                    Text=STRING,""
                    UV_LB=POINT,"0,0"
                    UV_LT=POINT,"0,0"
                    UV_RB=POINT,"0,0"
                    UV_RT=POINT,"0,0"
                    VAlign=INTEGER,"0"
                }
            }
        "#;
        InterfaceText::from(
            body.lines()
                .map(|l| l.trim().to_string())
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn a_window_is_found_by_a_control_it_contains() {
        let text = fixture();
        let section = section_with(&text, "GDR_BOX").expect("declared");
        assert_eq!(section.name, "Create");
        assert!(section_with(&text, "GDR_NOT_THERE").is_none());
        assert_eq!(
            control_by_id(section, 21).map(|e| e.name.as_str()),
            Some("GDR_LABEL")
        );
        assert_eq!(
            control(section, "GDR_FRAME").map(|e| e.typ.as_str()),
            Some("CIFFrame")
        );
    }

    #[test]
    fn ddj_paths_become_media_asset_paths() {
        assert_eq!(
            media_path(r"interface\\skill\\skl_wnd_box.ddj"),
            "media://interface/skill/skl_wnd_box.ddj"
        );
        assert_eq!(
            media_path(r"interface\ifcommon\x.ddj"),
            "media://interface/ifcommon/x.ddj"
        );
    }

    #[test]
    fn art_is_classified_from_the_ddj_and_the_class() {
        let text = fixture();
        let section = &text.0[0];
        assert_eq!(art_of(control(section, "GDR_LABEL").unwrap()), Art::None);
        assert_eq!(
            art_of(control(section, "GDR_BOX").unwrap()),
            Art::Image {
                path: "media://interface/skill/skl_wnd_box.ddj".into(),
                tiled: false
            }
        );
        assert_eq!(
            art_of(control(section, "GDR_FRAME").unwrap()),
            Art::Frame {
                prefix: "media://interface/inventory/int_window_".into()
            }
        );
        assert!(matches!(
            art_of(control(section, "GDR_TILE").unwrap()),
            Art::Image { tiled: true, .. }
        ));
        // a tick box without art of its own has that of its class
        let mut tick = control(section, "GDR_LABEL").unwrap().clone();
        tick.typ = "CIFCheckBox".into();
        assert_eq!(
            art_of(&tick),
            Art::Image {
                path: "media://interface/ifcommon/com_checkbutton_off.ddj".into(),
                tiled: false
            }
        );
    }

    #[test]
    fn a_2dt_has_another_name_for_the_same_class() {
        let text = fixture();
        let mut tile = LayoutNode::from_element(control(&text.0[0], "GDR_TILE").unwrap());
        for (class, is_tile) in [
            ("CIFNormalTile", true),
            ("CNIFNormalTile", true),
            ("CNIFStatic", false),
        ] {
            tile.class = class.into();
            assert_eq!(is_a(&tile, "CIFNormalTile"), is_tile, "{class}");
        }
    }

    #[test]
    fn only_a_real_cut_selects_a_sub_rect() {
        let text = fixture();
        let section = &text.0[0];
        let props = |name| Properties::from(&control(section, name).unwrap().entries);
        // full 0,0-1,1 quad and the never-set all-zero quad: the whole image
        assert_eq!(uv_cut(&props("GDR_LABEL")), None);
        assert_eq!(uv_cut(&props("GDR_TILE")), None);
        let (lt, rb) = uv_cut(&props("GDR_BOX")).expect("a quarter of the atlas");
        assert_eq!(
            uv_pixel_rect(lt, rb, Vec2::new(1024.0, 512.0)),
            Rect::new(0.0, 0.0, 512.0, 256.0)
        );
    }

    /// With 16px pieces this is exactly the ring the skill board drew by hand
    /// before (`skill_window/ui.rs`, `BOARD_FRAME_PIECE`), so moving a frame
    /// onto the layout changes no pixel.
    #[test]
    fn frame_pieces_match_the_hand_built_ring() {
        let (fw, fh, fp) = (351.0, 270.0, 16.0);
        let rects = frame_piece_rects(fw, fh, [Vec2::splat(fp); 8]);
        assert_eq!(
            rects,
            [
                (0.0, 0.0, fp, fp),
                (fp - 1.0, 0.0, fw - 2.0 * fp + 2.0, fp),
                (fw - fp, 0.0, fp, fp),
                (0.0, fp - 1.0, fp, fh - 2.0 * fp + 2.0),
                (fw - fp, fp - 1.0, fp, fh - 2.0 * fp + 2.0),
                (0.0, fh - fp, fp, fp),
                (fp - 1.0, fh - fp, fw - 2.0 * fp + 2.0, fp),
                (fw - fp, fh - fp, fp, fp),
            ]
        );
    }

    /// A zero `Rect` extent takes the art's size (here: its UV cut's) once
    /// the image is in.
    #[test]
    fn zero_extent_controls_take_the_art_size() {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .add_systems(Update, resolve_layout_art);
        let image = app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .add(Image::new_fill(
                bevy::render::render_resource::Extent3d {
                    width: 64,
                    height: 32,
                    depth_or_array_layers: 1,
                },
                bevy::render::render_resource::TextureDimension::D2,
                &[0, 0, 0, 255],
                bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
                bevy::asset::RenderAssetUsages::default(),
            ));
        let control = app
            .world_mut()
            .spawn((
                abs_node((10.0, 20.0, 0.0, 0.0), 2.0),
                ImageNode::new(image.clone()),
                LayoutArt {
                    image,
                    cut: Some((Vec2::ZERO, Vec2::splat(0.5))),
                    art_sized: true,
                    scale: 2.0,
                },
            ))
            .id();
        app.update();
        let node = app.world().get::<Node>(control).unwrap();
        assert_eq!((node.width, node.height), (Val::Px(64.0), Val::Px(32.0)));
        assert_eq!(
            app.world().get::<ImageNode>(control).unwrap().rect,
            Some(Rect::new(0.0, 0.0, 32.0, 16.0))
        );
        assert!(app.world().get::<LayoutArt>(control).is_none());
    }

    #[test]
    fn a_frame_that_is_gone_leaves_no_pieces() {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>();
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        let piece = images.add(Image::default());
        let frame = LayoutFrame {
            pieces: std::array::from_fn(|_| piece.clone()),
            turns_sides: false,
            caption_in_band: false,
            size: Vec2::splat(64.0),
            scale: 1.0,
        };
        let frame = app.world_mut().spawn(frame).id();
        let build_anew = move |mut commands: Commands| commands.entity(frame).despawn();
        app.add_systems(
            Update,
            (build_anew, resolve_layout_frames).chain_ignore_deferred(),
        );
        app.update();
        let mut pieces = app.world_mut().query::<&ImageNode>();
        assert_eq!(pieces.iter(app.world()).count(), 0);
    }

    /// Spawning places every control from its own rect, keys it by name and
    /// A `CIFEdit` takes what the player types: its text node is the input.
    #[test]
    fn an_edit_is_a_text_input() {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>();
        let text = "Interface Text\nSection = Login,\"0,0,288,140\",\"0\"\n{\n\
                    GDR_EDIT_ID:CIFEdit\n{\nRect=RECT,\"110,32,135,20\"\n}\n}\n";
        let doc = sro_layout::tree::read_resinfo(
            "ifx.txt",
            text.as_bytes(),
            &sro_layout::preprocess::Defines::default(),
        )
        .unwrap();
        let world = app.world_mut();
        let server = world.resource::<AssetServer>().clone();
        let parent = world.spawn(Node::default()).id();
        let strings: HashMap<String, String> = HashMap::new();
        let (_, line) = spawn_node(
            &mut world.commands(),
            &server,
            &strings,
            &TextFont::default(),
            &doc.windows[0].root[0],
            parent,
            1.0,
        );
        world.flush();
        let line = line.expect("an edit has its text node");
        assert!(world.get::<TextInput>(line).is_some());
        assert_eq!(
            world.get::<EditableText>(line).unwrap().value().to_string(),
            ""
        );
        assert!(world.get::<Text>(line).is_none());
    }

    /// ID, resolves its text key, and keeps the file's draw order.
    #[test]
    fn controls_spawn_from_their_data() {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>();
        let text = fixture();
        let strings: HashMap<String, String> =
            HashMap::from([("UIIT_STT_SKILLPOINT".into(), "Skill point".into())]);
        let parent = app.world_mut().spawn(Node::default()).id();

        let world = app.world_mut();
        let server = world.resource::<AssetServer>().clone();
        let mut queue = bevy::ecs::world::CommandQueue::default();
        let spawned = {
            let mut commands = Commands::new(&mut queue, world);
            let section = &text.0[0];
            spawn_controls(
                &mut commands,
                &server,
                &strings,
                &TextFont::default(),
                [
                    control(section, "GDR_LABEL").unwrap(),
                    control(section, "GDR_BOX").unwrap(),
                    control(section, "GDR_BUTTON").unwrap(),
                ]
                .into_iter(),
                parent,
                2.0,
            )
        };
        queue.apply(world);

        let label = spawned.by_id[&21];
        let boxed = spawned.by_name["GDR_BOX"];
        let node = world.get::<Node>(boxed).unwrap();
        assert_eq!((node.left, node.top), (Val::Px(0.0), Val::Px(598.0)));
        assert_eq!((node.width, node.height), (Val::Px(728.0), Val::Px(72.0)));
        assert!(
            world.get::<LayoutArt>(boxed).is_some(),
            "the cut waits for the art"
        );
        assert_eq!(
            world.get::<ImageNode>(boxed).unwrap().color,
            Color::WHITE,
            "the editor Color is not a tint"
        );

        let button = spawned.by_id[&22];
        assert_eq!(
            world.get::<Node>(button).unwrap().padding.top,
            Val::Px(12.0)
        );
        assert_eq!(
            world.get::<ImageNode>(button).unwrap().visual_box,
            VisualBox::BorderBox,
            "the margins of a button move its text, not its art"
        );

        let label_node = world.get::<Node>(label).unwrap();
        assert_eq!(label_node.align_items, AlignItems::Center);
        let [left, top, right, bottom] = [2.0, 12.0, 6.0, 4.0].map(Val::Px);
        assert_eq!(label_node.padding, UiRect::new(left, right, top, bottom));
        let child = world.get::<Children>(label).unwrap()[0];
        assert_eq!(world.get::<Text>(child).unwrap().0, "Skill point");
        let font = world.get::<TextFont>(child).unwrap();
        let line = world.get::<LineHeight>(child).unwrap();
        let layout = world.get::<TextLayout>(child).unwrap();
        assert_eq!(
            (font.font_size, *line, layout.linebreak),
            (FontSize::Px(24.0), LineHeight::Px(24.0), LineBreak::NoWrap),
            "one line of the file's font 0, at the scale"
        );
        assert_eq!(
            spawned.text_by_id[&21], child,
            "the label's text is bindable by ID"
        );
        assert!(
            !spawned.text_by_id.contains_key(&20),
            "art without text gets no text node"
        );
        assert_eq!(
            world.get::<TextColor>(child).unwrap().0,
            Color::srgba_u8(255, 217, 83, 255)
        );

        // GDR_LABEL is listed first, so it is spawned last and draws on top
        let order = &world.get::<Children>(parent).unwrap()[..];
        assert_eq!(order, &[button, boxed, label]);
    }

    /// A frame and a tiled ground take the pointer, so a click on a window does
    /// not reach the world; a picture, a label, a strip and a grid of cells let
    /// it through. The caption of a frame lies where the data puts it, and a
    /// sub-frame has one though the data leaves it empty.
    #[test]
    fn a_frame_takes_the_pointer_and_carries_its_caption() {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>();
        let block = |name: &str, class: &str, ddj: &str, more: &str| {
            format!("{name}:{class}\n{{\nRect=RECT,\"0,0,40,20\"\nDDJ=STRING,\"{ddj}\"\n{more}}}\n")
        };
        let caption = "Text=STRING,\"UIIT_STT_CAPTION\"\nClientRect=RECT,\"2,3,4,5\"\n\
                       HAlign=INTEGER,\"1\"\nVAlign=INTEGER,\"2\"\n";
        let blocks = [
            block("FRAME", "CIFFrame", "interface\\\\x\\\\frame_", ""),
            block("CAPTION", "CIFSubFrame", "interface\\\\x\\\\sub_", caption),
            block("LIVE", "CIFSubFrame", "interface\\\\x\\\\sub_", ""),
            block("TILE", "CIFNormalTile", "interface\\\\x\\\\tile.ddj", ""),
            block("PICTURE", "CIFStatic", "interface\\\\x\\\\picture.ddj", ""),
            block("LABEL", "CIFStatic", "", "Text=STRING,\"UIIT_STT_LABEL\"\n"),
            block("STRIP", "CIFBarWnd", "interface\\\\x\\\\strip_", ""),
            block("CELLS", "CIFLattice", "interface\\\\x\\\\cell_", ""),
        ]
        .concat();
        let text =
            format!("Interface Text\nSection = Create,\"0,0,100,100\",\"0\"\n{{\n{blocks}}}\n");
        let doc = sro_layout::tree::read_resinfo(
            "ifx.txt",
            text.as_bytes(),
            &sro_layout::preprocess::Defines::default(),
        )
        .unwrap();
        let world = app.world_mut();
        let server = world.resource::<AssetServer>().clone();
        let parent = world.spawn(Node::default()).id();
        let strings: HashMap<String, String> = HashMap::new();
        let made: HashMap<String, (Entity, Option<Entity>)> = doc.windows[0]
            .root
            .iter()
            .map(|node| {
                let made = spawn_node(
                    &mut world.commands(),
                    &server,
                    &strings,
                    &TextFont::default(),
                    node,
                    parent,
                    1.0,
                );
                (node.name.clone(), made)
            })
            .collect();
        world.flush();

        let pointer = |name: &str| world.get::<Pickable>(made[name].0).copied();
        for name in ["FRAME", "CAPTION", "LIVE", "TILE"] {
            let takes = pointer(name) == Some(Pickable::default());
            assert!(takes, "{name} takes the pointer");
        }
        for name in ["PICTURE", "LABEL", "STRIP", "CELLS"] {
            let lets_through = pointer(name) == Some(Pickable::IGNORE);
            assert!(lets_through, "{name} lets the pointer through");
        }

        let line = made["CAPTION"]
            .1
            .expect("a frame with a `Text` has its caption");
        assert_eq!(world.get::<Text>(line).unwrap().0, "UIIT_STT_CAPTION");
        let frame = world.get::<Node>(made["CAPTION"].0).unwrap();
        let [left, top, right, bottom] = [2.0, 3.0, 4.0, 5.0].map(Val::Px);
        assert_eq!(frame.padding, UiRect::new(left, right, top, bottom));
        assert_eq!(
            (frame.justify_content, frame.align_items),
            (JustifyContent::Center, AlignItems::FlexEnd)
        );
        assert!(
            made["LIVE"].1.is_some(),
            "a sub-frame is written into like a label"
        );
        assert!(
            made["FRAME"].1.is_none(),
            "a frame without `Text` has no caption"
        );
    }

    /// A caption the data does not place lies in the band across the top of its
    /// frame's art, between the corners; one the data places stays where it is.
    #[test]
    fn a_caption_lies_in_the_top_band_of_its_frame() {
        use bevy::asset::RenderAssetUsages;
        use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

        let block = |name: &str, more: &str| {
            format!(
                "{name}:CIFSubFrame\n{{\nRect=RECT,\"0,0,100,60\"\n\
                 DDJ=STRING,\"interface\\\\x\\\\frame_\"\n\
                 Text=STRING,\"UIIT_STT_CAPTION\"\nHAlign=INTEGER,\"1\"\n{more}}}\n"
            )
        };
        let blocks = [
            block("UNPLACED", ""),
            block("PLACED", "ClientRect=RECT,\"7,8,0,0\"\n"),
        ]
        .concat();
        let text =
            format!("Interface Text\nSection = Create,\"0,0,100,100\",\"0\"\n{{\n{blocks}}}\n");
        let doc = sro_layout::tree::read_resinfo(
            "ifx.txt",
            text.as_bytes(),
            &sro_layout::preprocess::Defines::default(),
        )
        .unwrap();
        let mut app = crate::build::test::ui_app();
        let world = app.world_mut();
        let server = world.resource::<AssetServer>().clone();
        let parent = world.spawn(Node::default()).id();
        let strings: HashMap<String, String> = HashMap::new();
        let scale = 2.0;
        let made: HashMap<String, Entity> = doc.windows[0]
            .root
            .iter()
            .map(|node| {
                let (entity, _) = spawn_node(
                    &mut world.commands(),
                    &server,
                    &strings,
                    &TextFont::default(),
                    node,
                    parent,
                    scale,
                );
                (node.name.clone(), entity)
            })
            .collect();
        world.flush();

        // the corners differ in width, the top piece is as tall as the corners
        let art = [
            (20, 24),
            (8, 24),
            (22, 24),
            (20, 8),
            (22, 8),
            (20, 16),
            (8, 16),
            (22, 16),
        ];
        let pieces = world
            .get::<LayoutFrame>(made["UNPLACED"])
            .unwrap()
            .pieces
            .clone();
        let mut images = world.resource_mut::<Assets<Image>>();
        for (piece, (width, height)) in pieces.iter().zip(art) {
            let size = Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            };
            let fill = [255; 4];
            let format = TextureFormat::Rgba8UnormSrgb;
            let usage = RenderAssetUsages::MAIN_WORLD;
            let image = Image::new_fill(size, TextureDimension::D2, &fill, format, usage);
            images.insert(piece, image).unwrap();
        }
        app.update();
        app.update();

        let world = app.world();
        let node = |name: &str| world.get::<Node>(made[name]).unwrap();
        let [left, right, top, bottom] = [20.0, 22.0, 0.0, 36.0].map(|px| Val::Px(px * scale));
        let band = node("UNPLACED");
        assert_eq!(band.padding, UiRect::new(left, right, top, bottom));
        assert_eq!(
            (band.justify_content, band.align_items),
            (JustifyContent::Center, AlignItems::Center)
        );
        let [left, top] = [7.0, 8.0].map(|px| Val::Px(px * scale));
        let placed = node("PLACED");
        assert_eq!(placed.padding, UiRect::new(left, Val::ZERO, top, Val::ZERO));
        assert_eq!(placed.align_items, AlignItems::FlexStart);
    }
}
