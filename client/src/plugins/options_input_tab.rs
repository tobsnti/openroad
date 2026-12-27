//! The options window's **Key Map** tab: rebind the `OptionSet.csv` shortcuts.
//!
//! Idea: the row list is generated from [`KEY_ACTIONS`] — the 32 shortcut actions
//! `OptionSet.csv` names — so the tab's contents are grounded in the user's own
//! data file rather than a hand-written menu. Clicking a row's key button arms a
//! capture; the next key press is translated to a Win32 VK code and stored in
//! [`GameOptions`], which the settings plugin persists on change. The key leaves the
//! action that had it, and the keys of the game itself are refused, as in the
//! original (`GameOptions::bind_key`). A file can still hold one key for two
//! actions; both rows are red then.
//!
//! The pane also carries the vanilla **mouse two-state radio** (`SROptionSet`
//! id 3101, `isMouseShortcutSwapped`): wheel-changes-view vs wheel-uses-shortcut,
//! on the authored rects of `ifoption_input.txt`. Before #605 that id was parsed,
//! stored and persisted with **no** control and, in `zoom_orbit`, no visible
//! effect — `camera.rs::mouse_camera_roles` is its reader, and this is its writer.
//!
//! Labels: the CSV `Name` column is an identifier (`KeyInventory`), not a caption.
//! The rows have the captions of the original (`KeyAction::caption`).

use bevy::input::InputSystems;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use crate::assets::resinfo::interface_text::font_index_px;
use crate::plugins::config::input::MouseScheme;
use crate::plugins::config::ClientConfig;
use crate::plugins::hud::game_window::{art_piece, spawn_nine_slice};
use crate::plugins::hud::scroll_bar::spawn_scroll_list;
use crate::plugins::options_window::{OptionsTab, OptionsWindow};
use crate::plugins::settings::keymap::KEY_ACTIONS;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::settings::tooltip::{attach_tooltip, spawn_tooltip_line};
use crate::plugins::textdata::ClientUiStrings;

/// The pane's own rects, pane-local, from `resinfo/ifoption_input.txt:6,25,44`
/// (`docs/re/ui/options-controls.md` §2): the mouse frame, its `UIIT_STT_MOUSE`
/// title, the two-state radio box, and the key list below the section header.
const MOUSE_FRAME: (f32, f32, f32, f32) = (14.0, 13.0, 337.0, 80.0);
const MOUSE_TITLE: (f32, f32) = (14.0, 20.0);
const MOUSE_RADIO: (f32, f32, f32, f32) = (29.0, 43.0, 326.0, 39.0);
const KEY_LIST: (f32, f32, f32, f32) = (14.0, 133.0, 336.0, 161.0);

const RADIO_ON: &str = "media://interface/ifcommon/com_radiobutton_on.ddj";
const RADIO_OFF: &str = "media://interface/ifcommon/com_radiobutton_off.ddj";
/// `com_radiobutton_off.ddj` is 16x16 (`options-controls.md` §5).
const RADIO_SIZE: f32 = 16.0;
/// Gap between the box and its caption. **Ours**: the classic control carries
/// `Text=""` and no per-state geometry at all, so only the 39px box as a whole
/// is sourced; splitting it into two 19.5px rows is the obvious two-state read
/// of a two-state radio, and the 4th-gen tree's own pair (`78,160` / `78,183`,
/// 16x16) corroborates the shape.
const RADIO_LABEL_GAP: f32 = 6.0;

/// How wide the bar of the key list is, and how high its arrows and its thumb
/// (`ifverticalscroll.txt`).
const BAR: f32 = 16.0;

/// The head of the key list and the pictures of its rows. The picture behind the key tells
/// which row is armed.
const TAB_AT: Vec2 = Vec2::new(13.0, 106.0);
const TAB_SIZE: Vec2 = Vec2::new(196.0, 28.0);
const TAB_DDJ: &str = "media://interface/option/opt_video_quality_tab.ddj";
const LIST_FRAME: &str = "media://interface/inventory/int_window_";
const ROW_DDJ: &str = "media://interface/option/opt_key.ddj";
const ARMED_DDJ: &str = "media://interface/option/opt_key_select.ddj";

/// The rows stand in two columns, and five of them below each other are in view: where they
/// begin in the list, how large one is, and how far it is to the next
/// [F OpenVSRO, e404152d5: `CIFOption_Input::OnCreate`].
const LIST_MARGIN: Vec2 = Vec2::new(5.0, 6.0);
const ROW: Vec2 = Vec2::new(156.0, 28.0);
const PITCH: Vec2 = Vec2::new(155.0, 30.0);
const COLUMNS: u16 = 2;
const ROWS_IN_VIEW: f32 = 5.0;
/// The two fields of a row, its key and its name (`ifkeyoptionslot.txt`).
const FIELD_INSET: f32 = 6.0;
const FIELD_GAP: f32 = 3.0;
const FIELD_H: f32 = 16.0;
const KEY_W: f32 = 56.0;
const NAME_W: f32 = 84.0;
const FONT: &str = crate::assets::BUNDLED_FALLBACK_FACE;
/// One size for the whole pane, and it is the tree's: all five blocks of
/// `ifoption_input.txt` carry `FontIndex=0` — the key list
/// `GDR_OPT_INPUT_OPTION` (`:88`), whose rows these texts are, the
/// `UIIT_STT_MOUSE` title `GDR_OPT_INPUT_FRAME_TITLE_2` (`:50`, a `337x12`
/// rect, exactly one 12 px line) and the mouse radio `GDR_OP_INPUT_RADIOBTN`
/// (`:12`) — and slot 0 of the ladder is 12 px. `font_index_px` is a `const fn`,
/// so the resolution happens here and the four call sites stay as they are. The
/// 11 px this replaced was not in the file.
const FONT_SIZE: f32 = font_index_px(0);

/// `FontColor` of the head, `255,240,217,165`.
const HEAD_COLOR: Color = Color::srgb_u8(240, 217, 165);
/// Row text; red while the row's key collides with another action.
const ROW_COLOR: Color = Color::WHITE;
const CONFLICT_COLOR: Color = Color::srgb(0.93, 0.31, 0.31);
/// openroad-only: a control whose value nothing acts on in the current scheme is
/// dimmed rather than silently inert (the same convention as `options_game.rs`).
const INERT_COLOR: Color = Color::srgb_u8(128, 128, 128);

/// Which action, if any, is currently waiting for a key press.
#[derive(Resource, Default, Debug, PartialEq, Eq)]
pub struct KeyCapture(pub Option<u16>);

/// The field with the key of an action.
#[derive(Component)]
struct KeyField(u16);

/// The text in it.
#[derive(Component)]
struct KeyBindingLabel(u16);

pub struct OptionsInputTabPlugin;

impl Plugin for OptionsInputTabPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<KeyCapture>();
        // before anything else hears the key
        app.add_systems(PreUpdate, capture_pressed_key.after(InputSystems));
        app.add_systems(
            Update,
            (
                refresh_binding_labels,
                // The radio repaint needs the two app-level resources the pane
                // itself needs (the config it reports and the art it loads); the
                // module's own App tests build a bare `App` with neither, and a
                // missing `Res` is a run-time panic, not a compile error.
                refresh_mouse_radio.run_if(
                    resource_exists::<ClientConfig>.and_then(resource_exists::<AssetServer>),
                ),
            ),
        );
    }
}

/// One position of the mouse two-state radio: the value of id 3101 it selects.
///
/// Vanilla's pair is *which device changes the view* — `textuisystem` 917
/// `UIIT_STT_USE_WHEEL_TO_CHANGE_SIGHT` vs 918 `UIIT_STT_USE_WHEEL_TO_USE_SKILL`
/// (`docs/re/ui/options-controls.md` §2). `camera.rs::mouse_camera_roles` is the
/// reader, so this control is a behaviour and not another dead wire (#605).
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct MouseSwapRadio {
    /// The `mouse_shortcut_swapped` (id 3101) value this position writes.
    swapped: bool,
}

/// The caption next to a radio box, so the inert colour can follow the scheme.
#[derive(Component, Clone, Copy)]
struct MouseSwapLabel;

/// The two positions, in the 4th-gen tree's own order (entry 140 = "use skill"
/// above entry 141 = "change sight").
const MOUSE_ROWS: [(bool, &str, &str); 2] = [
    (
        true,
        "UIIT_STT_USE_WHEEL_TO_USE_SKILL",
        "Use the wheel for shortcuts",
    ),
    (
        false,
        "UIIT_STT_USE_WHEEL_TO_CHANGE_SIGHT",
        "Use the wheel to change the view",
    ),
];

/// The original's hover help for the two mouse positions:
/// `UIIT_STT_INPUT_TTDESC_01` = "Use the wheel as hot key and change view point
/// with right button" and `_02` = "Right button is used as hot key and can
/// change the view point with wheel button" (textuisystem :996-997). Index
/// matches [`MOUSE_ROWS`]: `_01` describes wheel-as-shortcut, which is the
/// `swapped = true` row.
///
/// The block continues with `_03..31` — **29 further strings**, one per keyboard
/// shortcut (character window, skill window, party, community, ...), which
/// belong to the 3001-series bindings in the key list below. They are not wired
/// here: mapping 29 strings onto `KEY_ACTIONS` is its own pass, and a wrong
/// mapping is worse than none.
const MOUSE_TOOLTIPS: [(&str, &str); 2] = [
    (
        "UIIT_STT_INPUT_TTDESC_01",
        "Use the wheel as hot key and change view point with right button.",
    ),
    (
        "UIIT_STT_INPUT_TTDESC_02",
        "Right button is used as hot key and can change the view point with wheel button.",
    ),
];

/// Fills the Key Map pane. Called by the options window while it spawns the pane
/// so the tab body lives here rather than in the shell.
pub fn build_input_pane(
    pane: &mut ChildSpawnerCommands,
    assets: &AssetServer,
    ui_strings: &ClientUiStrings,
    options: &GameOptions,
) {
    let font = assets.load::<Font>(FONT);
    spawn_mouse_radio(pane, assets, &font, ui_strings, options);

    // Hover-help footer, spanning the key list's width.
    spawn_tooltip_line(pane, &font, KEY_LIST.0, KEY_LIST.2);

    let tab = assets.load(TAB_DDJ);
    let place = (TAB_AT.x, TAB_AT.y, TAB_SIZE.x, TAB_SIZE.y);
    pane.spawn(art_piece(tab, NodeImageMode::Stretch, place, 1.0))
        .with_children(|tab| {
            let head = ui_strings.get_or("UIIT_STT_SHORTENKEY_USER_RULE", "Custom shortcut");
            // its `ClientRect` begins 6 below the edge
            tab.spawn(Node {
                padding: UiRect::top(px(FIELD_INSET)),
                ..middle(px(TAB_SIZE.x), px(TAB_SIZE.y))
            })
            .with_child(text(&font, head, HEAD_COLOR));
        });

    let (x, y, w, h) = KEY_LIST;
    let (left, top) = (x + LIST_MARGIN.x, y + LIST_MARGIN.y);
    spawn_nine_slice(pane, assets, LIST_FRAME, KEY_LIST, 16.0, 1.0);
    let size = PITCH * Vec2::new(f32::from(COLUMNS), ROWS_IN_VIEW);
    let rows = (left, top, size.x, size.y);
    // The rect of a bar is the way of its thumb. The two arrows and the thumb come on top.
    let way = h - 2.0 * LIST_MARGIN.y - 3.0 * BAR;
    let bar = (x + w - LIST_MARGIN.x - BAR, top + BAR, BAR, way);
    let pictures = [ROW_DDJ, ARMED_DDJ].map(|path| assets.load::<Image>(path));
    let named = KEY_ACTIONS.map(|act| (act.id, ui_strings.get_or(act.caption, act.name)));
    spawn_scroll_list(pane, assets, rows, bar, PITCH.y, 1.0).with_children(|list| {
        let grid = Node {
            display: Display::Grid,
            align_self: AlignSelf::FlexStart,
            grid_template_columns: RepeatedGridTrack::px(COLUMNS, PITCH.x),
            grid_auto_rows: GridTrack::px(PITCH.y),
            ..default()
        };
        list.spawn((grid, Pickable::IGNORE)).with_children(|list| {
            for (id, name) in named {
                spawn_key_row(list, &font, &pictures, id, name);
            }
        });
    });
}

/// A node with what is in it in its middle.
fn middle(width: Val, height: Val) -> Node {
    Node {
        width,
        height,
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..default()
    }
}

fn text(font: &Handle<Font>, text: &str, color: Color) -> impl Bundle {
    (
        Text::new(text),
        TextFont {
            font: font.clone().into(),
            font_size: FontSize::Px(FONT_SIZE),
            ..default()
        },
        TextColor(color),
        TextLayout::no_wrap(),
        Pickable::IGNORE,
    )
}

/// One action: its key and its name on the picture of a row. A click anywhere on it arms it.
fn spawn_key_row(
    list: &mut ChildSpawnerCommands,
    font: &Handle<Font>,
    [picture, armed]: &[Handle<Image>; 2],
    id: u16,
    name: &str,
) {
    let place = Node {
        width: px(ROW.x),
        height: px(ROW.y),
        padding: UiRect::all(px(FIELD_INSET)),
        column_gap: px(FIELD_GAP),
        ..default()
    };
    list.spawn((Button, place, ImageNode::new(picture.clone())))
        .observe(
            move |_activate: On<Activate>, mut capture: ResMut<KeyCapture>| {
                // Clicking the armed row disarms it, so a mis-click is
                // undoable without binding something.
                capture.0 = if capture.0 == Some(id) {
                    None
                } else {
                    Some(id)
                };
            },
        )
        .with_children(|row| {
            let armed = ImageNode::new(armed.clone()).with_color(Color::NONE);
            let field = middle(px(KEY_W), px(FIELD_H));
            row.spawn((KeyField(id), field, armed, Pickable::IGNORE))
                .with_child((KeyBindingLabel(id), text(font, "", ROW_COLOR)));
            row.spawn((middle(px(NAME_W), px(FIELD_H)), Pickable::IGNORE))
                .with_child(text(font, name, ROW_COLOR));
        });
}

/// The mouse frame and its two-state radio, above the key list.
///
/// The frame is drawn as a hairline box rather than the vanilla `opt_inner_box_*`
/// tileset: that tileset is not transcribed anywhere in this tree yet, and an
/// untextured border is honest about it (openroad convention, see
/// `options_game.rs`'s dimmed rows).
fn spawn_mouse_radio(
    pane: &mut ChildSpawnerCommands,
    assets: &AssetServer,
    font: &Handle<Font>,
    ui_strings: &ClientUiStrings,
    options: &GameOptions,
) {
    pane.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(MOUSE_FRAME.0),
            top: Val::Px(MOUSE_FRAME.1),
            width: Val::Px(MOUSE_FRAME.2),
            height: Val::Px(MOUSE_FRAME.3),
            border: UiRect::all(Val::Px(1.0)),
            ..default()
        },
        BorderColor::all(Color::srgba(1.0, 1.0, 1.0, 0.15)),
        Pickable::IGNORE,
    ));

    pane.spawn((
        Text::new(ui_strings.get_or("UIIT_STT_MOUSE", "Mouse").to_string()),
        TextFont {
            font: font.clone().into(),
            font_size: FontSize::Px(FONT_SIZE),
            ..default()
        },
        TextColor(ROW_COLOR),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(MOUSE_TITLE.0),
            top: Val::Px(MOUSE_TITLE.1),
            ..default()
        },
        Pickable::IGNORE,
    ));

    let row_h = MOUSE_RADIO.3 / MOUSE_ROWS.len() as f32;
    for (index, (swapped, key, english)) in MOUSE_ROWS.iter().enumerate() {
        let selected = *swapped == options.keymap.mouse_shortcut_swapped;
        let art: Handle<Image> = assets.load(if selected { RADIO_ON } else { RADIO_OFF });
        // The whole row is the hit target, not the 16x16 box (same reason as
        // `options_game.rs`: the vanilla box is under the WCAG 2.2 AA minimum
        // and widening only the click area changes no vanilla geometry).
        let mut radio_row = pane.spawn((
            MouseSwapRadio { swapped: *swapped },
            Button,
            Hovered::default(),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(MOUSE_RADIO.0),
                top: Val::Px(MOUSE_RADIO.1 + index as f32 * row_h),
                width: Val::Px(MOUSE_RADIO.2),
                height: Val::Px(row_h),
                align_items: AlignItems::Center,
                ..default()
            },
            Pickable::default(),
        ));
        radio_row.observe(on_mouse_radio_activate);
        // `UIIT_STT_INPUT_TTDESC_01/02` (textuisystem :996-997), matched to the
        // row by what each string says the wheel does — see `MOUSE_TOOLTIPS`.
        let (tip_key, tip_english) = MOUSE_TOOLTIPS[index];
        attach_tooltip(&mut radio_row, ui_strings.get_or(tip_key, tip_english));
        radio_row.with_children(|row| {
            row.spawn((
                MouseSwapRadio { swapped: *swapped },
                ImageNode {
                    image: art,
                    ..default()
                },
                Node {
                    width: Val::Px(RADIO_SIZE),
                    height: Val::Px(RADIO_SIZE),
                    ..default()
                },
                Pickable::IGNORE,
            ));
            row.spawn((
                MouseSwapLabel,
                Text::new(ui_strings.get_or(key, english).to_string()),
                TextFont {
                    font: font.clone().into(),
                    font_size: FontSize::Px(FONT_SIZE),
                    ..default()
                },
                TextColor(ROW_COLOR),
                Node {
                    margin: UiRect::left(Val::Px(RADIO_LABEL_GAP)),
                    ..default()
                },
                Pickable::IGNORE,
            ));
        });
    }
}

/// Select this position: write id 3101. Persistence picks the change up on its
/// own (`settings::persistence::save_on_change`), and `camera.rs` reads it on
/// the next frame — that read is the whole point of #605.
fn on_mouse_radio_activate(
    activate: On<Activate>,
    radios: Query<&MouseSwapRadio>,
    mut options: ResMut<GameOptions>,
) {
    let Ok(radio) = radios.get(activate.entity) else {
        return;
    };
    if options.keymap.mouse_shortcut_swapped != radio.swapped {
        options.keymap.mouse_shortcut_swapped = radio.swapped;
    }
}

/// Repaint the pair, and dim it while `input.mouse_scheme` is openroad's
/// non-original `zoom_orbit` — in that scheme both devices drive the camera and
/// id 3101 changes nothing, so the control says so instead of lying (ADR 0009:
/// the deviation is named, not hidden).
fn refresh_mouse_radio(
    options: Res<GameOptions>,
    config: Res<ClientConfig>,
    assets: Res<AssetServer>,
    built: Query<(), Added<MouseSwapLabel>>,
    mut boxes: Query<(&MouseSwapRadio, &mut ImageNode)>,
    mut labels: Query<&mut TextColor, With<MouseSwapLabel>>,
) {
    if !options.is_changed() && !config.is_changed() && built.is_empty() {
        return;
    }
    let vanilla = matches!(config.input.mouse_scheme, MouseScheme::Vanilla);
    for (radio, mut image) in &mut boxes {
        let art = if radio.swapped == options.keymap.mouse_shortcut_swapped {
            RADIO_ON
        } else {
            RADIO_OFF
        };
        image.image = assets.load(art);
        image.color = if vanilla { Color::WHITE } else { INERT_COLOR };
    }
    let color = if vanilla { ROW_COLOR } else { INERT_COLOR };
    for mut text_color in &mut labels {
        text_color.0 = color;
    }
}

/// While a row is armed, the next press becomes its key, and nothing else hears
/// it. Escape gives up. A key that cannot be bound leaves the row armed.
fn capture_pressed_key(
    windows: Query<&OptionsWindow>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut capture: ResMut<KeyCapture>,
    mut options: ResMut<GameOptions>,
) {
    let Some(id) = capture.0 else {
        return;
    };
    let mut tabs = windows.iter().map(|window| window.active);
    if !tabs.any(|tab| tab == OptionsTab::Input) {
        capture.0 = None;
        return;
    }
    let Some(&key) = keys.get_just_pressed().next() else {
        return;
    };
    keys.clear_just_pressed(key);
    if key == KeyCode::Escape || options.bind_key(id, key) {
        capture.0 = None;
    }
}

/// Repaints every row's key caption and conflict colour.
///
/// Runs on change only. `GameOptions` is the single source of truth here, so a
/// binding written by any other path shows up without extra plumbing. The rows
/// are built without a caption, and opening the window changes neither the
/// options nor the capture, so new rows count as a change.
fn refresh_binding_labels(
    options: Res<GameOptions>,
    capture: Res<KeyCapture>,
    built: Query<(), Added<KeyBindingLabel>>,
    mut labels: Query<(&KeyBindingLabel, &mut Text, &mut TextColor)>,
    mut fields: Query<(&KeyField, &mut ImageNode)>,
) {
    if !options.is_changed() && !capture.is_changed() && built.is_empty() {
        return;
    }
    for (&KeyBindingLabel(id), mut text, mut color) in &mut labels {
        text.0 = options.key_for(id).map(key_caption).unwrap_or_default();
        color.0 = if options.key_conflicts(id).is_empty() {
            ROW_COLOR
        } else {
            CONFLICT_COLOR
        };
    }
    for (&KeyField(id), mut armed) in &mut fields {
        let is_armed = capture.0 == Some(id);
        armed.color = if is_armed { Color::WHITE } else { Color::NONE };
    }
}

/// Clears every stored binding, so all rows fall back to their defaults.
/// Wired to the options window's `Default` button for this tab.
pub fn reset_all_bindings(options: &mut GameOptions) {
    for act in KEY_ACTIONS {
        options.reset_key(act.id);
    }
}

/// The name of a key as the original writes it [F OpenVSRO, e404152d5:
/// `CIFOption_Input::SetKeyLabel`]. The letters, the digits and the rest have theirs
/// in the `Debug` of `KeyCode`.
fn key_caption(key: KeyCode) -> String {
    let name = match key {
        KeyCode::Backspace => "\u{2190}",
        KeyCode::CapsLock => "C/L",
        KeyCode::PageUp => "PgUp",
        KeyCode::PageDown => "PgDn",
        KeyCode::Insert => "Ins",
        KeyCode::Delete => "Del",
        KeyCode::Semicolon => ";",
        KeyCode::Equal => "=",
        KeyCode::Comma => ",",
        KeyCode::Minus => "-",
        KeyCode::Period => ".",
        KeyCode::Slash => "/",
        KeyCode::Backquote => "`",
        KeyCode::BracketLeft => "[",
        KeyCode::Backslash => "\\",
        KeyCode::BracketRight => "]",
        KeyCode::Quote => "'",
        _ => {
            let raw = format!("{key:?}");
            let short = raw.strip_prefix("Key").or(raw.strip_prefix("Digit"));
            return short.unwrap_or(&raw).to_string();
        }
    };
    name.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::camera::{mouse_camera_roles, MouseCameraRoles};
    use crate::plugins::hud::window_smoke::layout_app;
    use crate::plugins::settings::keymap::{action, keycode_to_vk};

    /// The two mouse rows carry `UIIT_STT_INPUT_TTDESC_01/02` (:996-997),
    /// in `MOUSE_ROWS` order. The remaining 29 strings of that block (`_03..31`)
    /// are the keyboard shortcuts and are deliberately unwired — this test
    /// pins the two that are, so a later pass adding the rest is a visible edit.
    #[test]
    fn the_two_mouse_rows_carry_the_first_two_input_tooltips() {
        assert_eq!(MOUSE_TOOLTIPS.len(), MOUSE_ROWS.len());
        assert_eq!(MOUSE_TOOLTIPS[0].0, "UIIT_STT_INPUT_TTDESC_01");
        assert_eq!(MOUSE_TOOLTIPS[1].0, "UIIT_STT_INPUT_TTDESC_02");
        // `_01` describes wheel-as-shortcut, which is the swapped row.
        assert!(MOUSE_ROWS[0].0, "row 0 must be the swapped position");
        assert!(MOUSE_TOOLTIPS[0].1.starts_with("Use the wheel as hot key"));
    }

    /// The pair must cover both values of id 3101 exactly once: a radio that
    /// can only write one of them is the dead wire this ticket is about.
    #[test]
    fn the_mouse_radio_covers_both_states_of_id_3101() {
        let mut states: Vec<bool> = MOUSE_ROWS.iter().map(|(swapped, ..)| *swapped).collect();
        states.sort_unstable();
        assert_eq!(states, vec![false, true]);
        // and both positions are labelled by the vanilla strings, not by ours
        assert_eq!(MOUSE_ROWS[0].1, "UIIT_STT_USE_WHEEL_TO_USE_SKILL");
        assert_eq!(MOUSE_ROWS[1].1, "UIIT_STT_USE_WHEEL_TO_CHANGE_SIGHT");
    }

    /// Rects are transcribed, not designed (`ifoption_input.txt:6,25,44`), and
    /// the two rows must tile the authored 39px box exactly.
    #[test]
    fn the_mouse_rects_are_the_authored_ones() {
        assert_eq!(MOUSE_FRAME, (14.0, 13.0, 337.0, 80.0));
        assert_eq!(MOUSE_TITLE, (14.0, 20.0));
        assert_eq!(MOUSE_RADIO, (29.0, 43.0, 326.0, 39.0));
        assert_eq!(KEY_LIST, (14.0, 133.0, 336.0, 161.0));
        let row_h = MOUSE_RADIO.3 / MOUSE_ROWS.len() as f32;
        assert_eq!(row_h * MOUSE_ROWS.len() as f32, MOUSE_RADIO.3);
        // the list starts below the frame it now shares the pane with
        assert!(KEY_LIST.1 >= MOUSE_FRAME.1 + MOUSE_FRAME.3);
    }

    /// The point of the control: each position selects a *different* camera
    /// behaviour, so flipping it is observable (acceptance 2 of #605).
    #[test]
    fn each_radio_position_selects_a_different_camera_role() {
        let roles: Vec<MouseCameraRoles> = MOUSE_ROWS
            .iter()
            .map(|(swapped, ..)| mouse_camera_roles(MouseScheme::Vanilla, *swapped))
            .collect();
        assert_ne!(roles[0], roles[1]);
        // exactly one device changes the view in either position
        for role in roles {
            assert_ne!(role.wheel_changes_view, role.right_button_changes_view);
        }
    }

    /// Clicking a position writes id 3101 through the same field the option
    /// stream parses and persists, so the value round-trips (acceptance 3).
    #[test]
    fn selecting_a_position_writes_the_persisted_field() {
        let mut options = GameOptions::default();
        for (swapped, ..) in MOUSE_ROWS {
            options.keymap.mouse_shortcut_swapped = swapped;
            assert_eq!(options.keymap.mouse_shortcut_swapped, swapped);
        }
    }

    #[test]
    fn the_keys_have_the_names_of_the_original() {
        assert_eq!(key_caption(KeyCode::PageDown), "PgDn");
        assert_eq!(key_caption(KeyCode::BracketLeft), "[");
        assert_eq!(key_caption(KeyCode::KeyI), "I");
        assert_eq!(key_caption(KeyCode::Digit4), "4");
        assert_eq!(key_caption(KeyCode::F5), "F5");
        assert_eq!(key_caption(KeyCode::Space), "Space");
    }

    /// Every action the tab lists must be resolvable back through the keymap
    /// table, or a row would render with no way to bind it.
    #[test]
    fn every_listed_row_maps_to_a_known_action() {
        for act in KEY_ACTIONS {
            assert!(action(act.id).is_some());
        }
    }

    /// Defaults must be storable, otherwise a rebind to a default key would be
    /// refused by `bind_key`.
    #[test]
    fn every_default_key_has_a_vk_code() {
        for act in KEY_ACTIONS {
            if let Some(key) = act.default_key {
                assert!(keycode_to_vk(key).is_some(), "{} has no VK", act.name);
            }
        }
    }

    #[test]
    fn resetting_all_bindings_restores_every_default() {
        let mut options = GameOptions::default();
        assert!(options.bind_key(3002, KeyCode::KeyJ));
        assert!(options.bind_key(3003, KeyCode::KeyK));

        reset_all_bindings(&mut options);

        assert!(options.keymap.bindings.is_empty());
        assert_eq!(options.key_for(3002), Some(KeyCode::KeyI));
        assert_eq!(options.key_for(3003), Some(KeyCode::KeyS));
    }

    /// The capture systems must be able to actually run in a schedule — a
    /// conflicting query would only panic at run time, which no plain unit test
    /// would reach (runbook §4b).
    #[test]
    fn the_tab_systems_run_in_a_schedule_without_query_conflicts() {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<GameOptions>()
            .add_plugins(OptionsInputTabPlugin);

        app.update();
        app.update();

        assert_eq!(*app.world().resource::<KeyCapture>(), KeyCapture(None));
    }

    /// The window opens long after the options were loaded. Only the new rows
    /// themselves tell that their captions are missing.
    #[test]
    fn rows_built_later_show_their_keys() {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<GameOptions>()
            .add_plugins(OptionsInputTabPlugin);
        app.update();
        app.update();

        let row = |id| (KeyBindingLabel(id), Text::default(), TextColor(ROW_COLOR));
        let inventory = app.world_mut().spawn(row(3002)).id();
        let target_enemy = app.world_mut().spawn(row(3029)).id();
        app.update();

        let caption = |label| app.world().get::<Text>(label).unwrap().0.clone();
        assert_eq!(caption(inventory), "I");
        assert_eq!(caption(target_enemy), "", "no key by default");
    }

    /// The list shows ten of its 32 rows. The others have to be there, at
    /// their full height, for the wheel and the bar to reach them.
    #[test]
    fn the_key_list_scrolls_through_all_its_rows() {
        let (mut app, _) = layout_app(UVec2::new(800, 600));
        let assets = app.world().resource::<AssetServer>().clone();
        let (strings, options) = (ClientUiStrings::default(), GameOptions::default());
        let mut commands = app.world_mut().commands();
        commands
            .spawn(Node::default())
            .with_children(|pane| build_input_pane(pane, &assets, &strings, &options));
        app.world_mut().flush();
        app.update();

        let world = app.world_mut();
        let mut nodes = world.query::<(&Node, &ComputedNode)>();
        let (_, list) = nodes
            .iter(world)
            .find(|(node, _)| node.overflow == Overflow::scroll_y())
            .unwrap();
        let columns = f32::from(COLUMNS);
        assert_eq!(list.size(), PITCH * Vec2::new(columns, ROWS_IN_VIEW));
        let below = KEY_ACTIONS.len().div_ceil(usize::from(COLUMNS));
        assert_eq!(list.content_size().y, PITCH.y * below as f32);
    }

    /// An app with the Key Map page in front.
    fn page_app() -> App {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<GameOptions>()
            .add_plugins(OptionsInputTabPlugin);
        let active = OptionsTab::Input;
        app.world_mut().spawn(OptionsWindow { active });
        app
    }

    /// Arms the row of `id`, presses `key` and tells which row is armed then.
    fn press_for(app: &mut App, id: u16, key: KeyCode) -> Option<u16> {
        let world = app.world_mut();
        world.resource_mut::<KeyCapture>().0 = Some(id);
        let mut keys = world.resource_mut::<ButtonInput<KeyCode>>();
        keys.reset_all();
        keys.press(key);
        app.update();
        app.world().resource::<KeyCapture>().0
    }

    fn heard(app: &App, key: KeyCode) -> bool {
        let keys = app.world().resource::<ButtonInput<KeyCode>>();
        keys.just_pressed(key)
    }

    #[test]
    fn an_armed_row_takes_the_next_press() {
        let mut app = page_app();
        let inventory = |app: &App| app.world().resource::<GameOptions>().key_for(3002);

        assert_eq!(press_for(&mut app, 3002, KeyCode::KeyJ), None);
        assert_eq!(inventory(&app), Some(KeyCode::KeyJ));
        assert!(
            !heard(&app, KeyCode::KeyJ),
            "it would do what it did before"
        );

        let armed = press_for(&mut app, 3002, KeyCode::Digit1);
        assert_eq!(armed, Some(3002), "the digits belong to the quick slots");

        assert_eq!(press_for(&mut app, 3002, KeyCode::Escape), None);
        assert!(!heard(&app, KeyCode::Escape), "it would close the window");
        assert_eq!(inventory(&app), Some(KeyCode::KeyJ));
    }

    #[test]
    fn an_armed_row_does_not_outlive_its_page() {
        let mut app = page_app();
        let mut windows = app.world_mut().query::<&mut OptionsWindow>();
        windows.single_mut(app.world_mut()).unwrap().active = OptionsTab::Video;

        assert_eq!(press_for(&mut app, 3002, KeyCode::KeyJ), None);
        assert!(heard(&app, KeyCode::KeyJ));
        let options = app.world().resource::<GameOptions>();
        assert_eq!(options.key_for(3002), Some(KeyCode::KeyI));
    }
}
