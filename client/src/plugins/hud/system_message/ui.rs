//! The system-message window (`CIFSystemMessage`, id 68): what the character gained, lost and
//! shared, line by line at the lower right of the screen.
//!
//! Idea: `resinfo/ifsystemmessage.txt` of the user's client draws the window at its full height.
//! The original keeps the lower edge in place, and its size button moves only the upper one. So
//! every piece of the file is pinned to the edges it stays with, and the height of the root is the
//! only thing that changes.
//!
//! Where the window stands is not in the data. `ginterface.txt` still has it over the chat; the
//! original's code moves it to the right on opening [F OpenVSRO, e404152d5].

use bevy::input::mouse::MouseWheel;
use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui::{Overflow, RelativeCursorPosition, ScrollPosition, UiTargetCamera};
use bevy::ui_widgets::Activate;
use sro_ui::tooltip::{Tooltip, TooltipSource};

use super::filter::{self, FilterBoard};
use super::model::{SystemMessageLog, SYSTEM_MESSAGE_HISTORY_CAP};
use crate::assets::resinfo::interface_text::{font_index_px, InterfaceTextAsset, Value};
use crate::assets::FontAssets;
use crate::plugins::hud::layer;
use crate::plugins::hud::layout::{
    control_by_id, control_rect, lower_edge_node, section_with, spawn_controls, stretched_node,
    HudLayouts,
};
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::scroll_bar::wheel_way;
use crate::plugins::options_game::toggle_on;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::Tables;

const LAYOUT_FILE: &str = "ifsystemmessage.txt";

// The controls of the file, by the ids the original finds them with. Its scroll bar (24) is not
// drawn: the wheel scrolls.
const TOP_ID: i32 = 5;
const MIDDLE_ID: i32 = 6;
const BOTTOM_ID: i32 = 7;
const FILTER_BUTTON_ID: i32 = 13;
const SIZE_BUTTON_ID: i32 = 15;
const TEXT_ID: i32 = 19;
const BOARD_ID: i32 = 50;

// The place on the screen [F OpenVSRO, e404152d5].
const WIDTH: f32 = 357.0;
/// The lower edge, above the bottom of the screen.
const BOTTOM: f32 = 90.0;
/// The height the file is drawn at, which is the highest step.
const FULL_H: f32 = 285.0;
const LINE_H: f32 = 14.0;
/// One step of the size button: three lines.
const STEP_H: f32 = 3.0 * LINE_H;
const LAST_STEP: u8 = 6;
/// Six lines.
const FIRST_STEP: u8 = 2;

/// The colour of every line but the hints [F OpenVSRO, e404152d5].
const LINE_COLOR: Color = Color::srgb_u8(0xDB, 0xC9, 0x9B);

/// "System UI Autohide" in the options.
const AUTOHIDE_OPTION: u16 = 2008;

/// The window.
#[derive(Component)]
pub struct SystemMessageWindow {
    step: u8,
}

/// On the window until its file has loaded.
#[derive(Component)]
pub struct LayoutPending;

/// The frame and the buttons. The lines stay when these hide.
#[derive(Component)]
pub struct Chrome;

/// The text box, which shows the part of [`Lines`] that fits.
#[derive(Component)]
pub struct TextBox;

/// Every kept line, one row each.
#[derive(Component, Default)]
pub struct Lines {
    /// How many lines of the log have got their row.
    shown: usize,
}

fn window_height(step: u8) -> f32 {
    FULL_H - STEP_H * f32::from(LAST_STEP - step)
}

fn window_node(step: u8) -> Node {
    Node {
        left: Val::Auto,
        right: Val::ZERO,
        ..lower_edge_node(0.0, BOTTOM, (WIDTH, window_height(step)), hud_scale())
    }
}

pub fn spawn_window(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut layouts: ResMut<HudLayouts>,
    cameras: Query<Entity, With<Camera2d>>,
) {
    let Some(camera) = cameras.iter().next() else {
        warn!("no 2d camera found for the system messages");
        return;
    };
    layouts.request(&asset_server, LAYOUT_FILE);
    layouts.request(&asset_server, filter::LAYOUT_FILE);
    commands.spawn((
        Name::new("SystemMessageWindow"),
        SystemMessageWindow { step: FIRST_STEP },
        LayoutPending,
        window_node(FIRST_STEP),
        layer::MESSAGE,
        UiTargetCamera(camera),
        // A click goes through to the world, so the pointer is only measured, not caught.
        Pickable::IGNORE,
        RelativeCursorPosition::default(),
    ));
}

pub fn cleanup_window(
    mut commands: Commands,
    mut log: ResMut<SystemMessageLog>,
    windows: Query<Entity, With<SystemMessageWindow>>,
) {
    log.clear();
    for window in &windows {
        commands.entity(window).despawn();
    }
}

/// Fill the window once its file has loaded.
pub fn build_window(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    tables: Res<Tables>,
    layouts: Res<HudLayouts>,
    files: Res<Assets<InterfaceTextAsset>>,
    pending: Query<Entity, With<LayoutPending>>,
) {
    let ui_strings = &tables.ui_strings;
    let Ok(window) = pending.single() else {
        return;
    };
    let Some(file) = layouts.get(LAYOUT_FILE, &files) else {
        if layouts.failed(LAYOUT_FILE, &asset_server) {
            warn!("system messages: resinfo/{LAYOUT_FILE} did not load; no line will show");
            commands.entity(window).remove::<LayoutPending>();
        }
        return;
    };
    commands.entity(window).remove::<LayoutPending>();
    // the data's own spelling
    let Some(section) = section_with(file, "GDR_SYETEM_MESSAGE_TEXTBOX") else {
        warn!("system messages: resinfo/{LAYOUT_FILE} has no text box; no line will show");
        return;
    };
    let rect_of = |id: i32| control_by_id(section, id).map(control_rect);
    let s = hud_scale();
    let tip =
        |key: &str, english: &str| TooltipSource(Tooltip::plain(ui_strings.get_or(key, english)));

    let chrome = spawn_controls(
        &mut commands,
        &asset_server,
        ui_strings,
        &TextFont::default(),
        section.structs.iter().filter(|control| {
            matches!(
                control.entries.get("ID"),
                Some(Value::Integer(
                    TOP_ID | MIDDLE_ID | BOTTOM_ID | SIZE_BUTTON_ID | FILTER_BUTTON_ID | BOARD_ID
                ))
            )
        }),
        window,
        s,
    );
    for (&id, &piece) in &chrome.by_id {
        let mut piece = commands.entity(piece);
        if id == BOARD_ID {
            piece.insert(filter::closed_board(s));
            continue;
        }
        piece.insert(Chrome);
        match (id, rect_of(id)) {
            (MIDDLE_ID, Some(rect)) => {
                piece.insert(stretched_node(rect, FULL_H, s));
            }
            (BOTTOM_ID | SIZE_BUTTON_ID, Some((x, _, w, h))) => {
                piece.insert(lower_edge_node(x, 0.0, (w, h), s));
            }
            _ => {}
        }
    }
    if let Some(&button) = chrome.by_id.get(&SIZE_BUTTON_ID) {
        let tip = tip(
            "UIIT_STT_TOGGLE_CHATING_WINDOW_SETING",
            "Extend/lessen chatting window",
        );
        commands.entity(button).insert(tip).observe(grow);
    }
    if let Some(&button) = chrome.by_id.get(&FILTER_BUTTON_ID) {
        let tip = tip("UIIT_STT_MESSAGE_FILTERING", "Message filtering");
        commands
            .entity(button)
            .insert(tip)
            .observe(filter::toggle_board);
    }

    if let Some(rect) = rect_of(TEXT_ID) {
        commands.spawn((
            TextBox,
            Node {
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                ..stretched_node(rect, FULL_H, s)
            },
            ScrollPosition::default(),
            Pickable::IGNORE,
            ChildOf(window),
            children![(
                Lines::default(),
                Node {
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.0,
                    // The first lines stand at the lower edge.
                    margin: UiRect::top(Val::Auto),
                    ..default()
                },
                Pickable::IGNORE,
            )],
        ));
    }
}

/// Give every new line of the log its row and drop the rows of the oldest. A line that the filter
/// hides when it comes never gets one, and a row that is there stays, as in the original
/// [F OpenVSRO, e404152d5].
pub fn show_new_lines(
    mut commands: Commands,
    options: Res<GameOptions>,
    log: Res<SystemMessageLog>,
    fonts: Res<FontAssets>,
    mut columns: Query<(Entity, &mut Lines, Option<&Children>)>,
    mut boxes: Query<(&mut ScrollPosition, &ComputedNode), With<TextBox>>,
) {
    let (Ok((column, mut lines, rows)), Ok((mut position, text_box))) =
        (columns.single_mut(), boxes.single_mut())
    else {
        return;
    };
    if log.pushed() == lines.shown {
        return;
    }
    let new: Vec<_> = log
        .after(lines.shown)
        .filter(|line| line.passes(&options.message_filter))
        .collect();
    lines.shown = log.pushed();
    let kept = rows.map_or(0, |rows| rows.len()) + new.len();
    for &row in rows
        .into_iter()
        .flatten()
        .take(kept.saturating_sub(SYSTEM_MESSAGE_HISTORY_CAP))
    {
        commands.entity(row).despawn();
    }
    let s = hud_scale();
    for line in new {
        commands.spawn((
            Text::new(line.text.clone()),
            TextFont {
                font: fonts.three.clone().into(),
                font_size: FontSize::Px(text_px(font_index_px(0), s)),
                ..default()
            },
            LineHeight::Px(text_px(LINE_H, s)),
            // the path of a picture may be wider than the window
            TextLayout::linebreak(LineBreak::WordOrCharacter),
            TextColor(LINE_COLOR),
            Node {
                flex_shrink: 0.0,
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(column),
        ));
    }
    // A player who scrolled up to read keeps the place. The layout pass clamps the value.
    let end = text_box.content_size.y - text_box.size.y;
    if text_box.scroll_position.y >= end - 1.0 {
        position.0.y = f32::MAX;
    }
}

/// The frame and the buttons show while the pointer is over the window or its open filter board,
/// or always without the autohide. The board closes with them [F OpenVSRO, e404152d5].
pub fn show_chrome(
    options: Res<GameOptions>,
    windows: Query<&RelativeCursorPosition, With<SystemMessageWindow>>,
    mut chrome: Query<&mut Visibility, (With<Chrome>, Without<FilterBoard>)>,
    mut boards: Query<(&RelativeCursorPosition, &mut Visibility), With<FilterBoard>>,
) {
    let over_board = boards
        .iter()
        .any(|(cursor, board)| *board != Visibility::Hidden && cursor.cursor_over());
    let shown = !toggle_on(&options, AUTOHIDE_OPTION)
        || over_board
        || windows.iter().any(|cursor| cursor.cursor_over());
    let wanted = if shown {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut visibility in &mut chrome {
        visibility.set_if_neq(wanted);
    }
    if !shown {
        for (_, mut board) in &mut boards {
            board.set_if_neq(Visibility::Hidden);
        }
    }
}

/// The wheel over the window moves the lines, one per notch.
pub fn scroll_lines(
    mut wheel: MessageReader<MouseWheel>,
    windows: Query<&RelativeCursorPosition, With<SystemMessageWindow>>,
    mut boxes: Query<(&mut ScrollPosition, &ComputedNode), With<TextBox>>,
) {
    let Ok((mut position, text_box)) = boxes.single_mut() else {
        return;
    };
    let step = LINE_H * hud_scale();
    let way: f32 = wheel
        .read()
        .map(|turn| wheel_way(turn.unit, turn.y, step, text_box))
        .sum();
    if way == 0.0 || !windows.iter().any(|cursor| cursor.cursor_over()) {
        return;
    }
    let here = text_box.scroll_position.y * text_box.inverse_scale_factor;
    position.0.y = (here + way).max(0.0);
}

/// The size button: one step higher, and from the highest back to the lowest.
fn grow(
    _: On<Activate>,
    mut windows: Query<(&mut SystemMessageWindow, &mut Node)>,
    mut boxes: Query<&mut ScrollPosition, With<TextBox>>,
) {
    let Ok((mut window, mut node)) = windows.single_mut() else {
        return;
    };
    window.step = window.step % LAST_STEP + 1;
    *node = window_node(window.step);
    for mut position in &mut boxes {
        position.0.y = f32::MAX;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn after_the_highest_step_comes_the_lowest() {
        let mut app = App::new();
        let window = app
            .world_mut()
            .spawn((SystemMessageWindow { step: FIRST_STEP }, Node::default()))
            .id();
        let button = app.world_mut().spawn_empty().observe(grow).id();
        let steps: Vec<u8> = (0..6)
            .map(|_| {
                app.world_mut().trigger(Activate { entity: button });
                app.world()
                    .get::<SystemMessageWindow>(window)
                    .expect("the window stays")
                    .step
            })
            .collect();
        assert_eq!(steps, [3, 4, 5, 6, 1, 2]);
    }
}
