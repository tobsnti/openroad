//! The shared `msgbox2_window_` modal shell.
//!
//! Idea: every dialog-style popup in the original is **one art image with
//! absolutely-positioned children** — never the bordered `mframe_wnd_` chrome
//! that `hud/game_window.rs` builds. `docs/re/ui/message-box.md` §3 states it
//! after walking all 16 `ifmessagebox.txt` sections plus `ifconfirmbox.txt`,
//! `ifcheckconfirmwnd.txt` and `pscharacterselect.txt`'s `Warning`: every one
//! of them uses a dedicated static image or a tile composite, and none uses
//! `mframe_wnd_`. So this module owns a *shell*, not a frame ring — the
//! dimming scrim, the centred art plate, and the plate's interior arithmetic.
//!
//! Deliberately **not** a rows x cols layout model. The deleted
//! `plugins/ui/message_box.rs` (removed in `d5716e2`) modelled a dialog as a
//! grid; `message-box.md` §8-1 refutes that, because the data authors every
//! child at its own rect inside the plate.
//!
//! Interior arithmetic, from the art and confirmed by an authored rect:
//! `msgbox2_window_left_up.ddj` is **16x40** and `_left_down.ddj` **16x16**
//! (DDS headers, cited in PR #621), so the plate insets its interior by 16 at
//! the sides, 40 at the top and 16 at the bottom. `ifpartymatch.txt` closes it
//! independently: `GDR_PARTYMATCH_REGISTER` is `0,0,314,373` with `_MAIN_BG`
//! `16,40,282,317` — `314 - 32 == 282` and `373 - 40 - 16 == 317`
//! (`docs/re/ui/hud-party-matching.md` §3.10).

use bevy::ecs::observer::IntoEntityObserver;
use bevy::ecs::relationship::RelatedSpawnerCommands;
use bevy::ecs::system::SystemParam;
use bevy::input_focus::AutoFocus;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{EditableText, LineHeight, TextCursorStyle};
use bevy::ui::{InteractionDisabled, UiTargetCamera};
use bevy::ui_widgets::{Activate, Button, TextInput};

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::FontAssets;
use crate::plugins::hud::focus::{HudDialog, HudWindow};
use crate::plugins::hud::game_window::{
    abs_node, art_piece, edge_image_mode, spawn_box_grip, spawn_nine_slice, text_line,
};
use crate::plugins::hud::layer;
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// Left, top, width and height, in units of the plate.
pub type Area = (f32, f32, f32, f32);

/// The 8 pieces of the `msgbox2_window_` ring, measured from their DDS headers:
/// the corners are 16 wide with a 40-tall top row and a 16-tall bottom row, the
/// mid pieces are 64 wide, and the two side pieces are 16x64.
pub const MODAL_FRAME_DIR: &str = "media://interface/messagebox/msgbox2_window_";

/// Side inset of the `msgbox2_window_` plate (`_left_up.ddj` is 16 wide).
pub const MODAL_SIDE: f32 = 16.0;
/// Top inset — the plate's top strip (`_left_up.ddj` is 40 tall).
pub const MODAL_TOP: f32 = 40.0;
/// Bottom inset (`_left_down.ddj` is 16 tall).
pub const MODAL_BOTTOM: f32 = 16.0;

/// How large the original makes a box with a question before its type changes that
/// [F OpenVSRO, e404152d5]. The ground in `Section = Create` is larger than this box
/// has room for; the original cuts it to the insets ([`modal_interior`]).
pub const QUESTION_BOX: (f32, f32) = (308.0, 148.0);

/// Dimming scrim behind a modal.
///
/// **openroad convention, not the original's.** No dialog in the corpus
/// authors a backdrop, and the hosts that place these boxes carry degenerate
/// rects (`pstitle.txt:6` `GDR_CMB_CONFIRMBOX` is `0,0,1,1`), so both the
/// centring and the dimming are ours. It stays because it is also what makes
/// a modal modal: the scrim swallows clicks on the screen behind it.
pub const MODAL_SCRIM: Color = Color::srgba(0.0, 0.0, 0.0, 0.75);

/// Interior rect `(left, top, width, height)` of a plate of the given outer
/// size, in plate-local coordinates.
///
/// Dialogs whose resinfo tree authors child rects in *window* coordinates (the
/// usual case, and both current callers) do not need this — their rects are
/// already absolute inside the plate. It exists so the inset is stated once
/// rather than re-measured per dialog.
pub fn modal_interior(width: f32, height: f32) -> (f32, f32, f32, f32) {
    (
        MODAL_SIDE,
        MODAL_TOP,
        width - 2.0 * MODAL_SIDE,
        height - MODAL_TOP - MODAL_BOTTOM,
    )
}

/// The fullscreen scrim a modal sits on: click-blocking, dimming, and the
/// thing that centres the plate — by flex, for the reason spelled out on
/// [`modal_scrim_node`].
pub fn modal_scrim() -> impl Scene {
    bsn! {
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
        }
        BackgroundColor({MODAL_SCRIM})
    }
}

/// The centred art plate. The caller passes the art's **native** size, so the
/// plate is never rescaled — a scaled plate would move every child rect the
/// data authors.
pub fn modal_plate(art: Handle<Image>, width: f32, height: f32) -> impl Scene {
    bsn! {
        ImageNode { image: {art}, image_mode: NodeImageMode::Stretch }
        Node {
            width: px(width),
            height: px(height),
        }
    }
}

/// The scrim as a plain bundle, for the dialogs built with `commands.spawn`
/// rather than as a BSN scene. Same node, same colour as [`modal_scrim`] —
/// which stays because the scene-built callers compose it with `bsn!`.
/// The scrim also **centres** its plate, and that is the point rather than a
/// detail: a plate was centred by giving it `position_type: Absolute` plus
/// `margin: Auto`, which is not what auto margins do. CSS (and taffy with it)
/// centres an absolutely positioned box through its margins only when the
/// opposite insets are both definite; with `left`/`top` left at `Auto` the box
/// falls back to its static position, i.e. the parent's start corner. That is
/// what put `choice_confirm` in the top-left with its title bar off-screen
/// (`evidence/gallery-2026-10-23/choice_confirm.png`).
///
/// Flex centring has no such precondition, so the scrim does it and the plate
/// is an ordinary child ([`modal_plate_node`]). The plate's own children stay
/// absolute against the plate, which is unaffected either way.
pub fn modal_scrim_node() -> impl Bundle {
    (
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(MODAL_SCRIM),
    )
}

/// A centred plate of the given native size, as a plain bundle. The size is the
/// art's own: a rescaled plate would move every child rect the data authors.
///
/// `Pickable::IGNORE` because the plate is a **positioning container**, not a
/// surface: it carries no art of its own (the frame and the background are
/// separate children), so it has nothing to be clicked. Every other dialog in
/// this tree marks its plate the same way — `choice_confirm`, `petition`,
/// `quest_reward_confirm` and `appearance_change` — and this helper was the one
/// plate that did not. A click that misses a control then falls through to the
/// scrim, which is what swallows it.
pub fn modal_plate_node(width: f32, height: f32, s: f32) -> impl Bundle {
    (
        Node {
            // An ordinary flex child: [`modal_scrim_node`] centres it, which
            // the `Absolute` + `margin: Auto` pair it replaces did not.
            width: Val::Px(width * s),
            height: Val::Px(height * s),
            ..default()
        },
        Pickable::IGNORE,
    )
}

/// A child of a plate, from its rect inside the plate.
pub fn plate_node(rect: (f32, f32, f32, f32)) -> Node {
    abs_node(rect, hud_scale())
}

/// Spawn the 8-piece `msgbox2_window_` ring as children of a plate of
/// `width` x `height`, and the band that moves the plate by its title, leaving
/// the interior to the caller.
///
/// The two side pieces **tile** vertically rather than stretch, like those of
/// the windows (`edge_image_mode`). That is measured, not assumed:
/// `msgbox2_window_left_side.ddj` is 16x64 with exactly 16 distinct rows
/// repeating at a period of 16.
pub fn spawn_modal_frame(
    parent: &mut RelatedSpawnerCommands<ChildOf>,
    asset_server: &AssetServer,
    width: f32,
    height: f32,
    s: f32,
) {
    let ring = Ring {
        dir: MODAL_FRAME_DIR,
        side: MODAL_SIDE,
        top: MODAL_TOP,
        bottom: MODAL_BOTTOM,
        mid_up: MODAL_TOP,
        mid_down: MODAL_BOTTOM,
    };
    ring.spawn(parent, asset_server, (0.0, 0.0, width, height), s);
    spawn_box_grip(parent, width, s);
}

/// The `opt_inner_box_` ring over `rect`, which sets a part of a plate off. The
/// sizes are those of its art: the upper edge is taller than the corners beside
/// it, the lower one less tall.
pub fn spawn_inner_box(
    parent: &mut RelatedSpawnerCommands<ChildOf>,
    asset_server: &AssetServer,
    rect: Area,
    s: f32,
) {
    let ring = Ring {
        dir: "media://interface/option/opt_inner_box_",
        side: 20.0,
        top: 24.0,
        bottom: 24.0,
        mid_up: 28.0,
        mid_down: 12.0,
    };
    ring.spawn(parent, asset_server, rect, s);
}

/// The art of a frame and how its pieces measure.
struct Ring {
    dir: &'static str,
    /// The width of the corners and the sides.
    side: f32,
    /// The heights of the upper and the lower corners.
    top: f32,
    bottom: f32,
    /// The heights of the edges between them.
    mid_up: f32,
    mid_down: f32,
}

impl Ring {
    fn spawn(
        &self,
        parent: &mut RelatedSpawnerCommands<ChildOf>,
        asset_server: &AssetServer,
        (x, y, width, height): Area,
        s: f32,
    ) {
        let (side, top, bottom) = (self.side, self.top, self.bottom);
        let inner_w = (width - 2.0 * side).max(0.0);
        let inner_h = (height - top - bottom).max(0.0);
        let (right, end) = (x + width - side, y + height);
        let pieces = [
            ("left_up", (x, y, side, top)),
            ("mid_up", (x + side, y, inner_w, self.mid_up)),
            ("right_up", (right, y, side, top)),
            ("left_side", (x, y + top, side, inner_h)),
            ("right_side", (right, y + top, side, inner_h)),
            ("left_down", (x, end - bottom, side, bottom)),
            (
                "mid_down",
                (x + side, end - self.mid_down, inner_w, self.mid_down),
            ),
            ("right_down", (right, end - bottom, side, bottom)),
        ];
        for (piece, rect) in pieces {
            let image = asset_server.load(format!("{}{piece}.ddj", self.dir));
            parent.spawn(art_piece(image, edge_image_mode(piece, s), rect, s));
        }
    }
}

const GROUND_DDJ: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_b.ddj";
const BUTTON_DDJ: &str = "media://interface/ifcommon/com_button.ddj";
const GREY_BUTTON_DDJ: &str = "media://interface/ifcommon/com_button_disable.ddj";
const FIELD_GROUND_DDJ: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_e.ddj";
const FIELD_FRAME_DIR: &str = "media://interface/frame/frame_msg_";
const BUTTON_TEXT: Color = Color::srgb(1.0, 245.0 / 255.0, 218.0 / 255.0);
/// The `FontIndex` of all that the original writes in its boxes.
const FONT_INDEX: usize = 0;

/// The size of the words in a box on the screen.
pub(super) fn text_size() -> f32 {
    text_px(font_index_px(FONT_INDEX), hud_scale())
}

/// The places and the title of a box.
pub struct BoxPlan {
    pub size: (f32, f32),
    pub title: Area,
    /// The key of the title's text, and what to show without one.
    pub title_text: (&'static str, &'static str),
    pub confirm: Area,
    /// A box that only tells something has none: Escape presses its one button.
    pub cancel: Option<Area>,
}

/// On the buttons of the plan of a box, for the observer that answers them.
#[derive(Component, Clone, Copy, Debug)]
pub struct BoxButton {
    /// The box, for the answer to close it.
    pub root: Entity,
    pub confirms: bool,
}

/// The answer to a box that only tells something.
pub fn close_box(activate: On<Activate>, buttons: Query<&BoxButton>, mut commands: Commands) {
    if let Ok(button) = buttons.get(activate.entity) {
        commands.entity(button.root).despawn();
    }
}

/// Builds the boxes on this plate that have a title and a button or two.
#[derive(SystemParam)]
pub struct BoxBuilder<'w, 's> {
    pub asset_server: Res<'w, AssetServer>,
    tables: Res<'w, Tables>,
    pub fonts: Res<'w, FontAssets>,
    cameras: Query<'w, 's, Entity, With<Camera2d>>,
}

impl BoxBuilder<'_, '_> {
    /// Opens a box with `root` on its root. `answer` observes the press of its buttons, which
    /// Enter and Escape make too, and `fill` puts on the plate what is not in the plan.
    pub fn open<M>(
        &self,
        commands: &mut Commands,
        root: impl Bundle,
        plan: &BoxPlan,
        answer: impl IntoEntityObserver<M> + Copy,
        fill: impl FnOnce(&mut ChildSpawnerCommands),
    ) {
        let Some(camera) = self.cameras.iter().next() else {
            return;
        };
        let s = self.scale();
        let (width, height) = plan.size;
        let root = commands
            .spawn((
                root,
                DespawnOnExit(SceneState::GameWorld),
                UiTargetCamera(camera),
                layer::QUESTION,
                modal_scrim_node(),
            ))
            .id();
        let mut plate = commands.spawn((modal_plate_node(width, height, s), ChildOf(root)));
        plate.with_children(|plate| {
            spawn_modal_frame(plate, &self.asset_server, width, height, s);
            let tiled = NodeImageMode::Tiled {
                tile_x: true,
                tile_y: true,
                stretch_value: s,
            };
            let ground = self.asset_server.load(GROUND_DDJ);
            plate.spawn(art_piece(ground, tiled, modal_interior(width, height), s));
            let title = self.text(plan.title_text.0, plan.title_text.1);
            plate.spawn(self.label(plan.title, title, Color::WHITE, Justify::Center));
            fill(plate);
        });
        let plate = plate.id();

        let mut button = |confirms, area, key, english| {
            let button = self.button(area, key, english);
            let button = (BoxButton { root, confirms }, button, ChildOf(plate));
            commands.spawn(button).observe(answer).id()
        };
        let confirm_button = button(true, plan.confirm, "UIIT_CTL_CONFIRM", "Confirm");
        let close_button = plan.cancel.map_or(confirm_button, |area| {
            button(false, area, "UIIT_CTL_CANCEL", "Cancel")
        });
        commands
            .entity(root)
            .insert((HudDialog { confirm_button }, HudWindow { close_button }));
    }

    /// A button with the text of `key`.
    pub fn button(&self, area: Area, key: &str, english: &str) -> impl Bundle {
        let inside = (0.0, 0.0, area.2, area.3);
        let text = self.text(key, english);
        let label = self.label(inside, text, BUTTON_TEXT, Justify::Center);
        (
            Button,
            Hovered::default(),
            self.button_art(BUTTON_DDJ),
            plate_node(area),
            children![label],
        )
    }

    /// Lets the button take a press, or draws it grey, if its box is still open.
    pub fn enable(&self, button: &mut EntityCommands, on: bool) {
        if on {
            let art = self.button_art(BUTTON_DDJ);
            button.try_insert(art).try_remove::<InteractionDisabled>();
        } else {
            button.try_insert((self.button_art(GREY_BUTTON_DDJ), InteractionDisabled));
        }
    }

    fn button_art(&self, path: &'static str) -> ImageNode {
        ImageNode {
            image: self.asset_server.load(path),
            image_mode: NodeImageMode::Stretch,
            ..default()
        }
    }

    /// The text of `key` in the player's language, `english` without one.
    pub fn text(&self, key: &str, english: &str) -> String {
        self.tables.ui_strings.get_or(key, english).to_string()
    }

    /// One line of text in the middle of its area.
    pub fn label(&self, area: Area, text: String, color: Color, justify: Justify) -> impl Bundle {
        let line = text_line(&self.fonts, FONT_INDEX, justify, area);
        (Text::new(text), TextColor(color), line)
    }

    /// Text without its place, which wraps where it has to.
    pub fn words(&self, text: String, color: Color, justify: Justify) -> impl Bundle {
        (
            Text::new(text),
            self.font(),
            TextColor(color),
            TextLayout::justify(justify),
            Pickable::IGNORE,
        )
    }

    pub fn art(&self, area: Area, path: &'static str) -> impl Bundle {
        let image = self.asset_server.load(path);
        art_piece(image, NodeImageMode::Stretch, area, self.scale())
    }

    /// The scale of what stands on a plate.
    pub fn scale(&self) -> f32 {
        hud_scale()
    }

    /// Puts the frame of a field on the plate, and the ground inside it.
    pub fn frame_field(&self, plate: &mut ChildSpawnerCommands, area: Area) {
        let (x, y, width, height) = area;
        let ground = (x + 4.0, y + 4.0, width - 8.0, height - 8.0);
        plate.spawn(self.art(ground, FIELD_GROUND_DDJ));
        let (server, s) = (&self.asset_server, self.scale());
        spawn_nine_slice(plate, server, FIELD_FRAME_DIR, area, 8.0, s);
    }

    /// A field for one line of up to `longest` characters. It has the focus as the box opens.
    pub fn field(&self, area: Area, longest: usize, justify: Justify) -> impl Bundle {
        (
            TextInput,
            AutoFocus,
            EditableText {
                visible_lines: Some(1.0),
                allow_newlines: false,
                max_characters: Some(longest),
                ..default()
            },
            plate_node(area),
            (self.font(), LineHeight::Px(text_size())),
            TextColor(Color::WHITE),
            TextLayout::justify(justify),
            TextCursorStyle {
                color: Color::WHITE,
                ..default()
            },
        )
    }

    fn font(&self) -> TextFont {
        TextFont {
            font: self.fonts.nine.clone().into(),
            font_size: FontSize::Px(text_size()),
            ..default()
        }
    }
}

/// An app in which a box can open.
#[cfg(test)]
pub fn box_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        bevy::app::TaskPoolPlugin::default(),
        bevy::asset::AssetPlugin::default(),
    ))
    .init_asset::<Image>()
    .init_resource::<bevy::input_focus::InputFocus>()
    .init_resource::<crate::plugins::hud::petition::PendingPetition>()
    .init_resource::<Tables>()
    .insert_resource(FontAssets {
        one: Handle::default(),
        two: Handle::default(),
        three: Handle::default(),
        nine: Handle::default(),
    });
    app.world_mut().spawn(Camera2d);
    app
}

/// Presses a button of the box that is open.
#[cfg(test)]
pub fn press(world: &mut World, confirms: bool) {
    let mut buttons = world.query::<(Entity, &BoxButton)>();
    let (entity, _) = buttons
        .iter(world)
        .find(|(_, button)| button.confirms == confirms)
        .expect("a box is open");
    world.trigger(Activate { entity });
    world.flush();
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use bevy::camera::NormalizedRenderTarget;
    use bevy::picking::pointer::{Location, PointerId};
    use bevy::ui::{ComputedNode, UiGlobalTransform};

    use super::*;
    use crate::plugins::hud::window_smoke::layout_app;

    /// The insets are the art's, and one authored rect closes on them from the
    /// other side: `GDR_PARTYMATCH_REGISTER` `0,0,314,373` with `_MAIN_BG`
    /// `16,40,282,317` (`hud-party-matching.md` §3.10).
    #[test]
    fn the_plate_insets_match_the_msgbox2_art() {
        assert_eq!((MODAL_SIDE, MODAL_TOP, MODAL_BOTTOM), (16.0, 40.0, 16.0));
        assert_eq!(modal_interior(314.0, 373.0), (16.0, 40.0, 282.0, 317.0));
    }

    /// The two modals this shell now carries keep their own authored sizes —
    /// the shell owns the chrome, not the geometry (#664 acceptance 2).
    #[test]
    fn the_shell_does_not_own_dialog_sizes() {
        // captcha: 400x180 (`ifconfirmbox.txt` art), delete: 344x192
        // (`warning_delete.ddj`). Both are the caller's, and both are larger
        // than the insets they sit in.
        for (w, h) in [(400.0, 180.0), (344.0, 192.0)] {
            let (left, top, iw, ih) = modal_interior(w, h);
            assert_eq!((left, top), (MODAL_SIDE, MODAL_TOP));
            assert!(iw > 0.0 && ih > 0.0, "{w}x{h} has no interior");
        }
    }

    /// Centring is the scrim's job, not an auto margin's. A plate that asks
    /// for `position_type: Absolute` and `margin: Auto` lands in the top-left
    /// corner, because auto margins only centre against definite opposite
    /// insets -- `choice_confirm` showed exactly that
    /// (`evidence/gallery-2026-10-23/choice_confirm.png`).
    #[test]
    fn the_scrim_centres_and_the_plate_does_not_try_to() {
        let mut world = World::new();
        let scrim = world.spawn(modal_scrim_node()).id();
        let node = world.get::<Node>(scrim).unwrap();
        assert_eq!(node.justify_content, JustifyContent::Center);
        assert_eq!(node.align_items, AlignItems::Center);

        let plate = world.spawn(modal_plate_node(100.0, 50.0, 2.0)).id();
        let node = world.get::<Node>(plate).unwrap();
        assert_eq!(node.position_type, PositionType::Relative);
        assert_eq!(node.margin, UiRect::default());
        assert_eq!((node.width, node.height), (Val::Px(200.0), Val::Px(100.0)));
    }

    /// The size of the screen puts a plate anywhere, also between two pixels. A gap
    /// or an overlap in its three rows of three would be a fifth edge.
    #[test]
    fn the_frame_and_the_interior_touch_wherever_the_plate_lies() {
        let (mut app, _) = layout_app(UVec2::new(1440, 900));
        let server = app.world().resource::<AssetServer>().clone();
        let mut commands = app.world_mut().commands();
        let plates = [0.0, 0.25, 0.5, 0.75].map(|at| {
            let mut plate = commands.spawn(Node {
                position_type: PositionType::Absolute,
                left: Val::Px(at),
                top: Val::Px(at),
                ..default()
            });
            plate.with_children(|plate| {
                spawn_modal_frame(plate, &server, 439.0, 271.0, 1.5);
                let interior = abs_node(modal_interior(439.0, 271.0), 1.5);
                plate.spawn((interior, ImageNode::default()));
            });
            plate.id()
        });
        app.world_mut().flush();
        app.update();

        for plate in plates {
            let world = app.world();
            let (mut across, mut down) = (BTreeSet::new(), BTreeSet::new());
            for piece in world.get::<Children>(plate).unwrap().iter() {
                if !world.entity(piece).contains::<ImageNode>() {
                    continue; // the grip
                }
                let middle = world.get::<UiGlobalTransform>(piece).unwrap().translation;
                let half = world.get::<ComputedNode>(piece).unwrap().size() / 2.0;
                for corner in [middle - half, middle + half] {
                    across.insert(corner.x.round() as i32);
                    down.insert(corner.y.round() as i32);
                }
            }
            assert_eq!((across.len(), down.len()), (4, 4), "{across:?} {down:?}");
        }
    }

    /// The left button takes a box along by its title, by as much as the pointer moves.
    #[test]
    fn a_box_is_moved_by_its_title() {
        let (mut app, _) = layout_app(UVec2::new(1440, 900));
        let server = app.world().resource::<AssetServer>().clone();
        let mut commands = app.world_mut().commands();
        let scrim = commands.spawn(modal_scrim_node()).id();
        let mut plate = commands.spawn((modal_plate_node(400.0, 200.0, 1.0), ChildOf(scrim)));
        plate.with_children(|plate| spawn_modal_frame(plate, &server, 400.0, 200.0, 1.0));
        let plate = plate.id();
        app.world_mut().flush();
        app.update();
        let middle = |app: &App| {
            let place = app.world().get::<UiGlobalTransform>(plate);
            place.expect("the plate is laid out").translation
        };
        assert_eq!(middle(&app), Vec2::new(720.0, 450.0));

        let world = app.world();
        let mut children = world.get::<Children>(plate).unwrap().iter();
        let grip = children.find(|child| !world.entity(*child).contains::<ImageNode>());
        let grip = grip.expect("a grip on the frame");
        let somewhere = Location {
            target: NormalizedRenderTarget::None {
                width: 1,
                height: 1,
            },
            position: Vec2::ZERO,
        };
        let pointer = Pointer::new(PointerId::Mouse, somewhere);
        for (button, delta) in [
            (PointerButton::Primary, Vec2::new(30.0, -12.0)),
            (PointerButton::Secondary, Vec2::new(100.0, 100.0)),
            (PointerButton::Primary, Vec2::new(5.0, 2.0)),
        ] {
            app.world_mut().trigger(PointerDrag {
                entity: grip,
                pointer: pointer.clone(),
                button,
                distance: delta,
                delta,
            });
        }
        app.update();
        assert_eq!(middle(&app), Vec2::new(755.0, 440.0));
    }
}
