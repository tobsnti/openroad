//! The chat window (bottom left): the tabs, the message list with its scroll
//! bar on the left, and the input line, which is always there (Enter only
//! moves the keyboard to it). The window can fade out after a while without
//! chat ([`fade_chat_window`]) behind the `chat.idle_fade` flag; the original
//! does not, so it is off by default.
//!
//! Idea: the window service builds the window from section `Create` of the
//! player's `ifchatviewer.txt` (frame, lamps, buttons, input line, penalty
//! line, whisper list), placed by `GDR_CHAT_BOARD` of `ginterface.txt`.
//! [`wire_chat`] adds what the data has no building block for: the rows of the
//! list and its scroll bar (into `GDR_LIST_CHATTING` and `GDR_CHAT_VSCROLL`),
//! the tab strip under the lamps, and the mode dropdown. The data describes
//! the large window; its bottom stays on the underbar and what lies beside the
//! list grows with it ([`follows`]), so zoom and fold change only the root's
//! height. The list is an `Overflow::scroll_y` node: bevy clamps
//! `ScrollPosition` and gives content and viewport sizes on `ComputedNode`,
//! which place the thumb and keep the list on its newest line. Its rows are
//! built anew from the [`ChatHistory`] ring when it or the tab changes (at most
//! [`MAX_RENDERED_LINES`] rows).

use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::InputFocus;
use bevy::picking::events::{PointerDrag, PointerDragStart, PointerScroll};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::{InteractionDisabled, Overflow, ScrollPosition, VisualBox};
use bevy::ui_widgets::{Activate, Button};
use sro_ui::bind::{Bind, LayoutRef, WindowSpec};
use sro_ui::command::{UiCtl, WindowId};
use sro_ui::fit::FitText;
use sro_ui::screen::UiScreen;
use sro_ui::windows::{WindowLook, WindowRoot, Windows};

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::FontAssets;
use crate::plugins::config::chat::ChatColors;
use crate::plugins::config::ClientConfig;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::scroll_bar::wheel_way;
use crate::plugins::textdata::Tables;
use crate::plugins::ui_v2::style::ImageButtonStyle;
use crate::plugins::ui_v2::widgets::label;

use super::links;
use super::model::{
    format_restriction, ChatHistory, ChatState, ChatTab, CANT_CHATTING_FALLBACK, CANT_CHATTING_KEY,
    MAX_RENDERED_LINES,
};
use crate::plugins::hud::scale::{hud_scale, text_px};

// --- Data (resinfo/ifchatviewer.txt, section Create) -------------------------

/// The controls the window wires, by their NAME.
const LIST: &str = "GDR_LIST_CHATTING";
const FRAME_TOP: &str = "GDR_CHAT_BG_UP";
const SCROLL: &str = "GDR_CHAT_VSCROLL";
const WHISPER_LIST: &str = "GDR_WHISPERLIST";
const WHISPER_BUTTON: &str = "GDR_BUTTON_WHISPERLIST";
const HIDE_BUTTON: &str = "GDR_BUTTON_CHATTABHIDE";
const SIZE_BUTTON: &str = "GDR_BTN_CHAT_SIZE";
const MODE_BUTTON: &str = "GDR_CHAT_MODE_BTN";
const INPUT: &str = "GDR_CHAT_INPUTBOX";
const PENALTY: &str = "GDR_CHAT_STA_PENALTY";
/// The lamp of each tab.
const LAMPS: [(&str, ChatTab); 5] = [
    ("GDR_STATIC_ALLLAMP", ChatTab::All),
    ("GDR_STATIC_PARTYLAMP", ChatTab::Party),
    ("GDR_STATIC_GUILDLAMP", ChatTab::Guild),
    ("GDR_STATIC_ALLYLAMP", ChatTab::Alliance),
    ("GDR_STATIC_APPRENTICE", ChatTab::Academy),
];
const TABS: [ChatTab; 5] = [
    ChatTab::All,
    ChatTab::Party,
    ChatTab::Guild,
    ChatTab::Alliance,
    ChatTab::Academy,
];

/// The top of `GDR_UNDERBAR`, `ginterface.txt:788` (`112,684,800,52`).
/// `GDR_CHAT_BOARD` (`:769`, `0,546,399,398`) is the large window, which would
/// reach to 944 in the 768 high design space: the window keeps its bottom on
/// the underbar, and the small one fills the room from the board's place down
/// to it, 684 - 546 = 138 high, with a list of 83 (138 minus the 55 the large
/// window has around its 343 list). Derived from the two places of the
/// register, not measured in the original [U].
const UNDERBAR_TOP: f32 = 684.0;
/// The height of the original's design space (`sro_ui::windows`).
const DESIGN_H: f32 = 768.0;

/// Tab strip: five fixed cells, not a stretch-to-the-right-edge flex row.
/// There is no tab control in the resinfo (the strip is code-drawn in the
/// original too), but its geometry is pinned by the five lamp rects, which are
/// data: `50,6` `101,6` `152,6` `203,6` `254,6`, each `4,8`
/// (ifchatviewer.txt:131/:112/:93/:74/:54). The lamp x-run has pitch **51** =
/// the cell pitch, and each lamp sits [`LAMP_OFFSET`] into its own cell, which
/// puts the strip origin at 50-5 = **45** and its right edge at 45+5*51 = 300
/// — well short of the 399-wide window.
const TAB_X0: f32 = 45.0;
const TAB_W: f32 = 51.0;
const TAB_H: f32 = 20.0;
/// chat_tab.ddj is a 52x20 canvas; the rightmost column and bottom 2 rows are
/// fully transparent, so the visible tab is 51x18 — exactly [`TAB_W`] wide.
const TAB_ART: (f32, f32) = (51.0, 18.0);
/// Lamp position inside its cell: the resinfo lamp x-run minus [`TAB_X0`]
/// (50-45) and the shared lamp y (6). The window draws the lamps; the cell
/// keeps their room free of its name.
const LAMP_OFFSET: (f32, f32) = (5.0, 6.0);
const LAMP_SIZE: (f32, f32) = (4.0, 8.0);

/// The controls of `Section = CreateChatMode` (ifchatviewer.txt:436-533), the
/// window the mode button opens: a row box `0,6,136,20`, two caps `0,0,136,4`
/// and `0,24,136,4`, and two middles that both say `0,0,136,20`.
const MODE_LIST: &str = "GDR_LIST_CHAT_MODE";
const MODE_UP: &str = "GDR_CHAT_MODE_BG_UP";
const MODE_MID: &str = "GDR_CHAT_MODE_BG_MID";
const MODE_MID_2: &str = "GDR_CHAT_MODE_BG_MID_2";
const MODE_DOWN: &str = "GDR_CHAT_MODE_BG_DOWN";
/// Gap between the dropdown's lower cap and the button that opens it.
/// **openroad choice**: the section's rects are body-local and the data does
/// not say where the body is anchored — we hang it directly above its
/// button, which is where a dropdown that opens upward has to go in a window
/// sitting on the screen bottom.
const MODE_POPUP_GAP: f32 = 2.0;

const TAB_BG: &str = "media://interface/chattingwnd/chat_tab.ddj";

/// The message list is one control repeated per tab, and all five carry
/// `FontIndex=0` at the same `27,28,365,343` rect: `GDR_LIST_CHATTING`
/// (`ifchatviewer.txt:219`, index on `:225`) with its `_CHATPARTY`,
/// `_CHATGUILD`, `_CHATALLIACNE` and 2009-only `_APPRENTICE` twins. Slot 0 is
/// 12 px ([`font_index_px`]) — the number that was already here, now with its
/// origin rather than by agreement with `super::super::chat_bubble`.
const MESSAGE_FONT_SIZE: f32 = font_index_px(0);
const TAB_FONT_SIZE: f32 = 11.0;
/// The names on the tabs: our face is wider than the original's, and the
/// longest, "&Academy", has 38 px beside its lamp ([`FitText`] does the rest). Ours.
const TAB_NAME_SIZE: f32 = 8.5;
/// Room between a name and its lamp, and the edge of its tab. Ours.
const TAB_NAME_GAP: f32 = 2.0;

/// The arrows and the thumb of a `CIFVerticalScroll` are square, 16x16 drawn
/// 1:1, with no track between them (`resinfo/ifverticalscroll.txt`).
const GUTTER_W: f32 = 16.0;

/// Logical-px scroll steps: mouse wheel notch and scrollbar arrow click.
const WHEEL_STEP: f32 = 36.0;
const ARROW_STEP: f32 = 54.0;

/// Idle fade (`chat.idle_fade`): after so long without activity the window fades.
const FADE_AFTER_SECS: f32 = 10.0;
const FADE_DURATION_SECS: f32 = 1.5;

const INACTIVE_TINT: Color = Color::srgb(0.55, 0.55, 0.55);
const INACTIVE_LABEL: Color = Color::srgb_u8(150, 150, 150);

// --- Window -----------------------------------------------------------------

pub struct ChatWindow;

impl WindowSpec for ChatWindow {
    const ID: WindowId = WindowId("chat");
    const LAYOUT: LayoutRef = LayoutRef::Class("CIFChatViewer");
    type Zustand = ChatState;

    fn bind(z: &ChatState, b: &mut Bind) {
        b.visible(WHISPER_LIST, z.whisper_panel_open && !z.collapsed);
    }
}

/// The chat-mode dropdown (`CIFChatModeViewer`), a window of its own above the
/// chat window's mode button, open while [`open_chat_mode`] says so.
pub struct ChatModeWindow;

impl WindowSpec for ChatModeWindow {
    const ID: WindowId = WindowId("chat_mode");
    const LAYOUT: LayoutRef = LayoutRef::Class("CIFChatModeViewer");
    type Zustand = ChatState;

    fn bind(_: &ChatState, _: &mut Bind) {}
}

// --- Markers ----------------------------------------------------------------

/// The window's three heights, in pixels: large (the data's), small, and
/// folded to the strip above the frame.
#[derive(Component)]
pub struct ChatRoot {
    large: f32,
    small: f32,
    folded: f32,
}
/// A control below the strip, hidden while the window is folded.
#[derive(Component)]
pub struct Folds;
/// Marker on the `EditableText` entity itself.
#[derive(Component, Default, Clone)]
pub struct ChatInputBox;
/// The scrollable message list node.
#[derive(Component, Default, Clone)]
pub struct ChatMessageList;
/// Region between the scrollbar arrows the thumb moves in.
#[derive(Component, Default, Clone)]
pub struct ChatScrollTrack;
#[derive(Component, Default, Clone)]
pub struct ChatScrollThumb;
/// A scrollbar arrow button; `up` distinguishes direction (for the
/// at-top/at-bottom disable logic).
#[derive(Component, Default, Clone)]
pub struct ChatScrollArrow {
    pub up: bool,
}
/// Scroll position (logical px) captured when a thumb drag started.
#[derive(Component)]
pub struct ChatThumbDrag(f32);
/// A clickable tab-bar cell.
#[derive(Component, Default, Clone)]
pub struct ChatTabCell {
    pub tab: ChatTab,
}
/// The lamp of a tab, a control of the data.
#[derive(Component, Default, Clone)]
pub struct ChatTabLamp {
    pub tab: ChatTab,
}
#[derive(Component, Default, Clone)]
pub struct ChatTabLabel {
    pub tab: ChatTab,
}
/// Container the whisper-partner rows are rebuilt into.
#[derive(Component, Default, Clone)]
pub struct ChatWhisperEntries;
/// `GDR_CHAT_STA_PENALTY`: the chat-restriction readout, shown only while the
/// server's 0x302D restriction is still running.
#[derive(Component, Default, Clone)]
pub struct ChatPenaltyLabel;
/// `GDR_CHAT_MODE_BTN`: opens/closes the chat-mode dropdown.
#[derive(Component, Default, Clone)]
pub struct ChatModeButton;
/// One selectable entry of the dropdown.
#[derive(Component, Default, Clone)]
pub struct ChatModeRow {
    pub tab: ChatTab,
}
/// The label inside a [`ChatModeRow`] (tinted like the tab labels).
#[derive(Component, Default, Clone)]
pub struct ChatModeRowLabel {
    pub tab: ChatTab,
}

/// A message line in the list; its text survives the idle fade (vanilla shows
/// bare chat text when the window art has faded out).
#[derive(Component, Default, Clone)]
pub struct ChatMessageRow;
// --- Spawn / cleanup --------------------------------------------------------

pub fn spawn_chat_window(
    mut state: ResMut<ChatState>,
    mut history: ResMut<ChatHistory>,
    mut windows: Windows,
) {
    // fresh session state
    *state = ChatState::default();
    history.clear();
    windows.open(ChatWindow::ID);
}

pub fn cleanup_chat_window(mut windows: Windows) {
    windows.close(ChatWindow::ID);
    windows.close(ChatModeWindow::ID);
}

/// Where a control of the large window stays when the window is smaller:
/// above the list at the top, beside it growing with it, below it on the
/// bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Follows {
    Top,
    Both,
    Bottom,
}

fn follows(top: f32, bottom: f32, list: (f32, f32)) -> Follows {
    if top >= list.1 {
        Follows::Bottom
    } else if bottom > list.0 {
        Follows::Both
    } else {
        Follows::Top
    }
}

/// The pixels of a length the window service or [`wire_chat`] set.
fn px_of(val: Val) -> Option<f32> {
    match val {
        Val::Px(px) => Some(px),
        _ => None,
    }
}

/// Top and bottom edge of a node the window service placed.
fn edges(node: &Node) -> Option<(f32, f32)> {
    let (top, height) = (px_of(node.top)?, px_of(node.height)?);
    Some((top, top + height))
}

/// The window was built: its bottom goes onto the underbar, its controls
/// follow the list ([`follows`]), and what the data has no building block for
/// is added into the controls that hold its place.
#[allow(clippy::too_many_arguments)]
pub fn wire_chat(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    controls: Query<(Entity, &UiCtl)>,
    children: Query<&Children>,
    mut nodes: Query<&mut Node>,
    look: Res<WindowLook>,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    mut commands: Commands,
) {
    let root = add.entity;
    if !matches!(roots.get(root), Ok(WindowRoot(id)) if *id == ChatWindow::ID) {
        return;
    }
    let s = look.scale;
    let ours: Vec<(Entity, &str)> = controls
        .iter()
        .filter(|(_, ctl)| ctl.0.window == ChatWindow::ID)
        .map(|(entity, ctl)| (entity, ctl.0.key.0.as_str()))
        .collect();
    let edges_of = |key: &str| {
        let entity = ours.iter().find(|(_, k)| *k == key)?.0;
        edges(nodes.get(entity).ok()?)
    };
    let (Some(list), Some((folded, _)), Some((top, bottom))) = (
        edges_of(LIST),
        edges_of(FRAME_TOP),
        nodes.get(root).ok().and_then(edges),
    ) else {
        warn!("chat: the window has no {LIST} or {FRAME_TOP}");
        return;
    };
    let large = bottom - top;
    if let Ok(mut node) = nodes.get_mut(root) {
        node.top = Val::Auto;
        node.bottom = px((DESIGN_H * s).round() - (UNDERBAR_TOP * s).round());
    }
    commands.entity(root).insert((
        ChatRoot {
            large,
            small: (UNDERBAR_TOP * s).round() - top,
            folded,
        },
        // hoverable (the idle fade un-fades on hover) but never blocking the
        // world behind the window
        Pickable {
            should_block_lower: false,
            is_hoverable: true,
        },
        Hovered::default(),
    ));

    for &(entity, key) in &ours {
        let Ok(mut node) = nodes.get_mut(entity) else {
            continue;
        };
        let Some((top, bottom)) = edges(&node) else {
            continue;
        };
        match follows(top, bottom, list) {
            Follows::Top => {}
            Follows::Both => {
                node.bottom = px(large - bottom);
                node.height = Val::Auto;
            }
            Follows::Bottom => {
                node.bottom = px(large - bottom);
                node.top = Val::Auto;
            }
        }
        if top >= folded {
            commands.entity(entity).insert(Folds);
        }
        // a control's text node is its first child (`sro_ui::layout::spawn_node`)
        let text = children.get(entity).ok().and_then(|kids| kids.first());
        match key {
            LIST => spawn_list(&mut commands, entity),
            SCROLL => spawn_scroll_bar(&mut commands, entity, &asset_server, s),
            WHISPER_LIST => spawn_whisper_list(&mut commands, entity, &fonts, &tables, s),
            WHISPER_BUTTON => {
                commands.entity(entity).observe(toggle_whisper_list);
            }
            HIDE_BUTTON => {
                commands.entity(entity).observe(toggle_fold);
            }
            SIZE_BUTTON => {
                commands.entity(entity).observe(toggle_zoom);
            }
            MODE_BUTTON => {
                commands
                    .entity(entity)
                    .insert(ChatModeButton)
                    .observe(toggle_mode);
            }
            INPUT => {
                if let Some(&line) = text {
                    commands.entity(line).insert((ChatInputBox, TabIndex(0)));
                }
            }
            PENALTY => {
                if let Some(&line) = text {
                    commands.entity(line).insert(ChatPenaltyLabel);
                }
            }
            _ => {
                if let Some(&(_, tab)) = LAMPS.iter().find(|(name, _)| *name == key) {
                    commands.entity(entity).insert(ChatTabLamp { tab });
                }
            }
        }
    }

    // the tab strip lies under the data's lamps
    let strip = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(TAB_X0 * s),
                top: px(0.0),
                width: px(TAB_W * 5.0 * s),
                height: px(TAB_H * s),
                flex_direction: FlexDirection::Row,
                ..default()
            },
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(root).insert_children(0, &[strip]);
    for tab in TABS {
        commands
            .spawn_scene(tab_cell(&asset_server, &fonts, tab))
            .insert(ChildOf(strip));
    }
}

fn toggle_whisper_list(_: On<Activate>, mut state: ResMut<ChatState>) {
    state.whisper_panel_open = !state.whisper_panel_open;
}

fn toggle_fold(_: On<Activate>, mut state: ResMut<ChatState>) {
    state.collapsed = !state.collapsed;
}

fn toggle_zoom(_: On<Activate>, mut state: ResMut<ChatState>) {
    state.expanded = !state.expanded;
}

fn toggle_mode(_: On<Activate>, mut state: ResMut<ChatState>) {
    state.mode_open = !state.mode_open;
}

/// The dropdown is open while the state says so and the chat window is not
/// folded.
pub fn open_chat_mode(state: Res<ChatState>, mut windows: Windows) {
    if !state.is_changed() {
        return;
    }
    if state.mode_open && !state.collapsed {
        windows.open(ChatModeWindow::ID);
    } else {
        windows.close(ChatModeWindow::ID);
    }
}

/// The dropdown's row box holds one row in the data; `rows` rows push the
/// lower cap down by the rows past the first. Returns the box's height, the
/// cap's top and the window's height.
fn stack_rows(rows: usize, list: (f32, f32), down: (f32, f32)) -> (f32, f32, f32) {
    let row = list.1 - list.0;
    let more = row * rows.saturating_sub(1) as f32;
    (row * rows as f32, down.0 + more, down.1 + more)
}

/// The dropdown was built: one row per channel in its row box, the middle
/// and the lower cap stretched and moved for them ([`stack_rows`]), and the
/// whole hung [`MODE_POPUP_GAP`] above the chat window's mode button.
#[allow(clippy::too_many_arguments)]
pub fn wire_chat_mode(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    controls: Query<(Entity, &UiCtl)>,
    chat: Query<Entity, With<ChatRoot>>,
    buttons: Query<Entity, With<ChatModeButton>>,
    mut nodes: Query<&mut Node>,
    look: Res<WindowLook>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    mut commands: Commands,
) {
    let root = add.entity;
    if !matches!(roots.get(root), Ok(WindowRoot(id)) if *id == ChatModeWindow::ID) {
        return;
    }
    let s = look.scale;
    let find = |key: &str| {
        controls
            .iter()
            .find(|(_, ctl)| ctl.0.window == ChatModeWindow::ID && ctl.0.key.0 == key)
            .map(|(entity, _)| entity)
    };
    let (Some(list), Some(up), Some(mid), Some(mid_2), Some(down)) = (
        find(MODE_LIST),
        find(MODE_UP),
        find(MODE_MID),
        find(MODE_MID_2),
        find(MODE_DOWN),
    ) else {
        warn!("chat: the mode window lacks a control of CreateChatMode");
        return;
    };
    let edges_of = |entity: Entity| nodes.get(entity).ok().and_then(edges);
    let (Some(row), Some((_, up_bottom)), Some(down_edges)) =
        (edges_of(list), edges_of(up), edges_of(down))
    else {
        return;
    };
    let width = nodes.get(up).map_or(Val::Auto, |node| node.width);
    let (rows_h, down_top, height) = stack_rows(TABS.len(), row, down_edges);
    // the button's corner, from the chat window's left and bottom edge
    let corner = chat
        .single()
        .ok()
        .zip(buttons.single().ok())
        .and_then(|(chat, button)| {
            let (chat, button) = (nodes.get(chat).ok()?, nodes.get(button).ok()?);
            let left = px_of(chat.left)? + px_of(button.left)?;
            let above = px_of(chat.bottom)? + px_of(button.bottom)? + px_of(button.height)?;
            Some((left, above))
        });

    if let Ok(mut node) = nodes.get_mut(list) {
        node.height = px(rows_h);
    }
    // Both middles say `0,0,136,20`, and the data does not say how the
    // original lays them: one stretches over the rows, the other stays
    // hidden [U].
    if let Ok(mut node) = nodes.get_mut(mid) {
        node.top = px(up_bottom);
        node.height = px(down_top - up_bottom);
    }
    if let Ok(mut node) = nodes.get_mut(mid_2) {
        node.display = Display::None;
    }
    if let Ok(mut node) = nodes.get_mut(down) {
        node.top = px(down_top);
    }
    if let Ok(mut node) = nodes.get_mut(root) {
        node.width = width;
        node.height = px(height);
        if let Some((left, above)) = corner {
            node.left = px(left);
            node.top = Val::Auto;
            node.bottom = px(above + MODE_POPUP_GAP * s);
        }
    }

    let rows = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.0),
                height: percent(100.0),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(list),
        ))
        .id();
    for tab in TABS {
        let text = tables
            .ui_strings
            .get_or(mode_label_key(tab), tab.label())
            .to_string();
        mode_row(&mut commands, rows, &fonts, tab, text, (row.1 - row.0, s));
    }
}

/// One dropdown entry: a clickable row as high as the row box, with the
/// mode's name (the table's captions carry the channel sigils, same as the
/// tab strip).
fn mode_row(
    commands: &mut Commands,
    rows: Entity,
    fonts: &FontAssets,
    tab: ChatTab,
    text: String,
    (height, s): (f32, f32),
) {
    let row = commands
        .spawn((
            ChatModeRow { tab },
            Button,
            Hovered::default(),
            Node {
                width: percent(100.0),
                height: px(height),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            ChildOf(rows),
        ))
        .observe(pick_mode)
        .id();
    commands.spawn((
        ChatModeRowLabel { tab },
        Text(text),
        TextFont {
            font: fonts.nine.clone().into(),
            font_size: FontSize::Px(text_px(TAB_FONT_SIZE, s)),
            ..default()
        },
        TextColor(INACTIVE_LABEL),
        Pickable::IGNORE,
        ChildOf(row),
    ));
}

fn pick_mode(activate: On<Activate>, rows: Query<&ChatModeRow>, mut state: ResMut<ChatState>) {
    let Ok(row) = rows.get(activate.entity) else {
        return;
    };
    state.mode = row.tab;
    state.mode_open = false;
}

/// Fills `GDR_LIST_CHATTING`; the rows come from [`refresh_chat_list`].
fn spawn_list(commands: &mut Commands, place: Entity) {
    commands
        .spawn((
            ChatMessageList,
            Hovered::default(),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.0),
                height: percent(100.0),
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                ..default()
            },
            ScrollPosition(Vec2::ZERO),
            ChildOf(place),
        ))
        .observe(scroll_by_wheel);
}

/// Fills `GDR_CHAT_VSCROLL`: up arrow, the track with its thumb, down arrow.
/// No track art: a `CIFVerticalScroll` is only a thumb and two arrows
/// (`ifverticalscroll.txt`), so the chat backdrop shows behind the thumb.
fn spawn_scroll_bar(commands: &mut Commands, place: Entity, asset_server: &AssetServer, s: f32) {
    let side = px(GUTTER_W * s);
    let bar = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.0),
                height: percent(100.0),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(place),
        ))
        .id();
    let art = |style: &ImageButtonStyle| ImageNode {
        image: style.normal.clone(),
        image_mode: NodeImageMode::Stretch,
        ..default()
    };
    let arrow = |up: bool, stem: &str| {
        let style = chat_arrow_style(asset_server, stem);
        let square = Node {
            width: side,
            height: side,
            ..default()
        };
        (
            ChatScrollArrow { up },
            Button,
            Hovered::default(),
            art(&style),
            style,
            square,
            ChildOf(bar),
        )
    };
    commands
        .spawn(arrow(true, "chat_arrow_up"))
        .observe(scroll_by_arrow);
    let track = commands
        .spawn((
            ChatScrollTrack,
            Node {
                width: side,
                flex_grow: 1.0,
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(bar),
        ))
        .id();
    // Button + Hovered + ImageButtonStyle give the thumb its hover and press
    // art; its Activate goes unused
    let thumb = common_button_style(asset_server, "com_scroll_button");
    commands
        .spawn((
            ChatScrollThumb,
            Button,
            Hovered::default(),
            art(&thumb),
            thumb,
            Node {
                position_type: PositionType::Absolute,
                width: side,
                height: side,
                ..default()
            },
            ChildOf(track),
        ))
        .observe(start_thumb_drag)
        .observe(drag_thumb);
    commands
        .spawn(arrow(false, "chat_arrow_down"))
        .observe(scroll_by_arrow);
}

/// Fills `GDR_WHISPERLIST`: its title and the rows of `input::refresh_whisper_panel`.
fn spawn_whisper_list(
    commands: &mut Commands,
    place: Entity,
    fonts: &FontAssets,
    tables: &Tables,
    s: f32,
) {
    // `UIIT_CTL_WHISPER_LIST` (textuisystem L470) is "Whisper list"
    let title = tables
        .ui_strings
        .get_or("UIIT_CTL_WHISPER_LIST", "Whisper list")
        .to_string();
    let inside = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.0),
                height: percent(100.0),
                flex_direction: FlexDirection::Column,
                padding: UiRect::axes(px(10.0 * s), px(8.0 * s)),
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(place),
        ))
        .id();
    commands.spawn((
        Text(title),
        TextFont {
            font: fonts.nine.clone().into(),
            font_size: FontSize::Px(text_px(TAB_FONT_SIZE, s)),
            ..default()
        },
        TextColor(Color::WHITE),
        Node {
            height: px(14.0 * s),
            align_self: AlignSelf::Center,
            ..default()
        },
        Pickable::IGNORE,
        ChildOf(inside),
    ));
    commands.spawn((
        ChatWhisperEntries,
        Node {
            width: percent(100.0),
            flex_grow: 1.0,
            flex_direction: FlexDirection::Column,
            overflow: Overflow::clip(),
            ..default()
        },
        Pickable::IGNORE,
        ChildOf(inside),
    ));
}

/// One fixed-width tab cell: `chat_tab` background (with its baked lamp
/// recess, where the window's lamp lies) and the name centered beside it.
fn tab_cell(asset_server: &AssetServer, fonts: &FontAssets, tab: ChatTab) -> impl Scene {
    let cell_bg: Handle<Image> = asset_server.load(TAB_BG);
    let font = fonts.nine.clone();
    let text = tab.label();

    let art_crop = Rect::new(0.0, 0.0, TAB_ART.0, TAB_ART.1);
    let s = hud_scale();

    bsn! {
        ChatTabCell { tab: {tab} }
        Button
        Hovered
        ImageNode {
            image: {cell_bg},
            image_mode: NodeImageMode::Stretch,
            rect: {Some(art_crop)},
            visual_box: {VisualBox::BorderBox},
        }
        Node {
            width: px(TAB_W * s),
            height: percent(100),
            padding: {UiRect {
                left: px((LAMP_OFFSET.0 + LAMP_SIZE.0 + TAB_NAME_GAP) * s),
                right: px(TAB_NAME_GAP * s),
                ..default()
            }},
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
        }
        on(|activate: On<Activate>, cells: Query<&ChatTabCell>, mut state: ResMut<ChatState>| {
            let Ok(cell) = cells.get(activate.entity) else { return };
            if state.active_tab != cell.tab {
                state.active_tab = cell.tab;
                state.stick_to_bottom = true;
                // The tab strip and the mode dropdown are separate controls in
                // the data, but reading a channel and then typing into it is
                // one gesture: moving the tab moves the send mode with it,
                // which is exactly what this window did before the dropdown
                // existed. The dropdown is how you type into a channel you are
                // not currently reading.
                state.mode = cell.tab;
            }
        })
        Children [
            ChatTabLabel { tab: {tab} }
            FitText
            @label(text, font, TAB_NAME_SIZE * s)
    ]
    }
}

/// Text key of one chat-mode entry. The dropdown's own file carries no
/// string keys (`Text=""` on every control), but the vocabulary is in the
/// text table: `UIIT_CTL_CHAT_ALL` = "All" plus the four-key
/// `UIIT_CTL_CHATMENU_*` run — "#Party", "@Guild", "%Union", "&Academy",
/// which are the sigil captions this dropdown selects with (textuisystem.txt;
/// the whole run is exactly four entries, so the mode list is these five and
/// no more).
fn mode_label_key(tab: ChatTab) -> &'static str {
    match tab {
        ChatTab::All => "UIIT_CTL_CHAT_ALL",
        ChatTab::Party => "UIIT_CTL_CHATMENU_PARTY",
        ChatTab::Guild => "UIIT_CTL_CHATMENU_GUILD",
        ChatTab::Alliance => "UIIT_CTL_CHATMENU_ALLY",
        ChatTab::Academy => "UIIT_CTL_CHATMENU_TRAININGCAMP",
    }
}

/// Active-tab label colors: the RGB of each lamp's resinfo `FontColor`, which
/// is stored **ARGB** — take components 2-4, not 1-3. All/Party/Guild happen to
/// be identical under either reading (their alpha and red are both 255), which
/// is why only the last two ever looked wrong.
fn tab_label_color(tab: ChatTab) -> Color {
    match tab {
        // ifchatviewer.txt:127  255,255,255,255
        ChatTab::All => Color::WHITE,
        // :108  255,255,245,122
        ChatTab::Party => Color::srgb_u8(255, 245, 122),
        // :89   255,255,186,77
        ChatTab::Guild => Color::srgb_u8(255, 186, 77),
        // :70   255,239,153,255
        ChatTab::Alliance => Color::srgb_u8(239, 153, 255),
        // :50   255,239,153,255 (GDR_STATIC_APPRENTICE)
        ChatTab::Academy => Color::srgb_u8(239, 153, 255),
    }
}

fn chat_button_style(asset_server: &AssetServer, stem: &str) -> ImageButtonStyle {
    ImageButtonStyle {
        normal: asset_server.load(format!("media://interface/chattingwnd/{stem}.ddj")),
        hover: asset_server.load(format!("media://interface/chattingwnd/{stem}_focus.ddj")),
        press: asset_server.load(format!("media://interface/chattingwnd/{stem}_press.ddj")),
        ..Default::default()
    }
}

/// Scroll-arrow style: like [`chat_button_style`] but with the `_disable`
/// frame the arrows ship (`chat_arrow_{up,down}_disable.ddj`).
fn chat_arrow_style(asset_server: &AssetServer, stem: &str) -> ImageButtonStyle {
    ImageButtonStyle {
        disable: asset_server.load(format!("media://interface/chattingwnd/{stem}_disable.ddj")),
        ..chat_button_style(asset_server, stem)
    }
}

fn common_button_style(asset_server: &AssetServer, stem: &str) -> ImageButtonStyle {
    ImageButtonStyle {
        normal: asset_server.load(format!("media://interface/ifcommon/{stem}.ddj")),
        hover: asset_server.load(format!("media://interface/ifcommon/{stem}_focus.ddj")),
        press: asset_server.load(format!("media://interface/ifcommon/{stem}_press.ddj")),
        ..Default::default()
    }
}

// --- Scrolling helpers ------------------------------------------------------

/// Clamp-and-set the list scroll (logical px) and refresh stick-to-bottom.
fn scroll_list_to(
    pos: &mut ScrollPosition,
    computed: &ComputedNode,
    state: &mut ChatState,
    new_y: f32,
) {
    let max = (computed.content_size.y - computed.size.y).max(0.0) * computed.inverse_scale_factor;
    let y = new_y.clamp(0.0, max);
    pos.0.y = y;
    state.stick_to_bottom = y >= max - 1.0;
}

fn scroll_list_by(
    list: &mut Query<(&mut ScrollPosition, &ComputedNode), With<ChatMessageList>>,
    state: &mut ChatState,
    delta: f32,
) {
    let Ok((mut pos, computed)) = list.single_mut() else {
        return;
    };
    let current = computed.scroll_position.y * computed.inverse_scale_factor;
    scroll_list_to(&mut pos, computed, state, current + delta);
}

fn scroll_by_wheel(
    scroll: On<PointerScroll>,
    mut list: Query<(&mut ScrollPosition, &ComputedNode), With<ChatMessageList>>,
    mut state: ResMut<ChatState>,
) {
    let Ok((mut pos, computed)) = list.single_mut() else {
        return;
    };
    let current = computed.scroll_position.y * computed.inverse_scale_factor;
    let way = wheel_way(scroll.unit, scroll.y, WHEEL_STEP, computed);
    scroll_list_to(&mut pos, computed, &mut state, current + way);
}

fn scroll_by_arrow(
    activate: On<Activate>,
    arrows: Query<&ChatScrollArrow>,
    mut list: Query<(&mut ScrollPosition, &ComputedNode), With<ChatMessageList>>,
    mut state: ResMut<ChatState>,
) {
    let Ok(arrow) = arrows.get(activate.entity) else {
        return;
    };
    let way = if arrow.up { -ARROW_STEP } else { ARROW_STEP };
    scroll_list_by(&mut list, &mut state, way);
}

fn start_thumb_drag(
    drag: On<PointerDragStart>,
    list: Query<&ComputedNode, With<ChatMessageList>>,
    mut commands: Commands,
) {
    let Ok(computed) = list.single() else {
        return;
    };
    let current = computed.scroll_position.y * computed.inverse_scale_factor;
    commands.entity(drag.entity).insert(ChatThumbDrag(current));
}

fn drag_thumb(
    drag: On<PointerDrag>,
    starts: Query<&ChatThumbDrag>,
    track: Query<&ComputedNode, With<ChatScrollTrack>>,
    mut list: Query<(&mut ScrollPosition, &ComputedNode), With<ChatMessageList>>,
    mut state: ResMut<ChatState>,
    screen: UiScreen,
) {
    let Ok(ChatThumbDrag(start)) = starts.get(drag.entity) else {
        return;
    };
    let (Ok(track), Ok((mut pos, computed))) = (track.single(), list.single_mut()) else {
        return;
    };
    let track_h = track.size.y * track.inverse_scale_factor;
    if track_h <= 0.0 {
        return;
    }
    let content_h = computed.content_size.y * computed.inverse_scale_factor;
    // thumb px -> scroll px: linear with ratio content/track
    let delta = screen.ui(drag.distance).y * content_h / track_h;
    scroll_list_to(&mut pos, computed, &mut state, start + delta);
}

/// Run condition (cheap pre-gate): the history or some state changed, or the
/// list was just (re)spawned. [`refresh_chat_list`] narrows it further — state
/// changes every wheel tick (`stick_to_bottom`), which must not rebuild rows.
pub fn chat_needs_refresh(
    history: Res<ChatHistory>,
    state: Res<ChatState>,
    fresh: Query<(), Added<ChatMessageList>>,
) -> bool {
    history.is_changed() || state.is_changed() || !fresh.is_empty()
}

/// Rebuild the message rows for the active tab (newest at the bottom).
pub fn refresh_chat_list(
    mut commands: Commands,
    history: Res<ChatHistory>,
    state: Res<ChatState>,
    fonts: Res<FontAssets>,
    colors: Res<ChatColors>,
    tables: Res<Tables>,
    vitals: Res<PlayerVitals>,
    config: Res<ClientConfig>,
    list: Query<Entity, With<ChatMessageList>>,
    fresh: Query<(), Added<ChatMessageList>>,
    mut last_tab: Local<Option<ChatTab>>,
    mut item_names: Local<links::ItemNames>,
) {
    let ui_strings = &tables.ui_strings;
    if config.hud.item_links && (tables.is_changed() || config.is_changed()) {
        *item_names = links::ItemNames::of(&tables);
    }
    let tab_changed = *last_tab != Some(state.active_tab);
    if !history.is_changed() && !tab_changed && fresh.is_empty() {
        return;
    }
    *last_tab = Some(state.active_tab);
    let Ok(list) = list.single() else {
        return;
    };
    let s = hud_scale();
    let font = fonts.three.clone();

    let visible: Vec<_> = history
        .iter()
        .filter(|line| state.active_tab.shows(line.kind))
        .collect();
    let skip = visible.len().saturating_sub(MAX_RENDERED_LINES);

    commands.entity(list).despawn_related::<Children>();
    commands.entity(list).with_children(|parent| {
        for line in visible.into_iter().skip(skip) {
            let text = line.display_with(ui_strings);
            let items = config.hud.item_links.then_some(&*item_names);
            let mut parts = links::split(&text, config.hud.own_mark, items);
            if parts.iter().all(|(_, link)| link.is_none()) {
                parts.clear();
            }
            let whole = if parts.is_empty() { text.as_str() } else { "" };
            let font = TextFont {
                font: font.clone().into(),
                font_size: FontSize::Px(text_px(MESSAGE_FONT_SIZE, s)),
                ..default()
            };
            let color = line.kind.color(&colors);
            let row = (
                ChatMessageRow,
                Text::new(whole),
                font.clone(),
                TextColor(color),
                TextLayout::new(Justify::Left, LineBreak::WordBoundary),
                Node {
                    width: percent(100.0),
                    flex_shrink: 0.0,
                    ..default()
                },
            );
            // clicking a line with a player sender starts a whisper to them
            // (except your own lines — you can't whisper yourself)
            match &line.sender {
                Some(name)
                    if line.kind.sender_is_whisper_target()
                        && !name.eq_ignore_ascii_case(&vitals.name) =>
                {
                    let name = name.clone();
                    let mut row = parent.spawn((row, Button, Hovered::default()));
                    row.observe(
                        move |_: On<Activate>,
                              mut focus: ResMut<InputFocus>,
                              mut state: ResMut<ChatState>,
                              mut input: Query<
                            (Entity, &mut EditableText),
                            With<ChatInputBox>,
                        >| {
                            super::input::prefill_whisper_input(
                                &name, &mut focus, &mut state, &mut input,
                            );
                        },
                    );
                    links::spawn_parts(&mut row, &parts, (&font, color, Pickable::default()));
                }
                _ => {
                    let mut row = parent.spawn((row, Pickable::IGNORE));
                    links::spawn_parts(&mut row, &parts, (&font, color, Pickable::IGNORE));
                }
            }
        }
    });
}

/// Keep the list glued to the newest line while `stick_to_bottom` holds.
/// `f32::MAX` is fine — the layout pass clamps and writes the real value back.
pub fn apply_chat_scroll(
    history: Res<ChatHistory>,
    state: Res<ChatState>,
    mut list: Query<&mut ScrollPosition, With<ChatMessageList>>,
) {
    if !state.stick_to_bottom {
        return;
    }
    if !(history.is_changed() || state.is_changed()) {
        return;
    }
    for mut pos in list.iter_mut() {
        pos.0.y = f32::MAX;
    }
}

/// Mark a scroll arrow `InteractionDisabled` when it can't scroll any further
/// (or there is nothing to scroll), so the widget button stops emitting
/// `Activate`. The art swap follows from that: the arrows carry an
/// `ImageButtonStyle` whose `disable` slot is the `chat_arrow_*_disable.ddj`
/// frame, and the shared `sro_ui::skin::update_image_button_visuals` paints it.
pub fn update_chat_scroll_arrows(
    mut commands: Commands,
    list: Query<&ComputedNode, With<ChatMessageList>>,
    arrows: Query<(Entity, &ChatScrollArrow, Has<InteractionDisabled>)>,
) {
    let Ok(list) = list.single() else {
        return;
    };
    let max_scroll = (list.content_size.y - list.size.y).max(0.0);
    let at_top = list.scroll_position.y <= 0.5;
    let at_bottom = list.scroll_position.y >= max_scroll - 0.5;
    let nothing_to_scroll = max_scroll <= 0.5;

    for (entity, arrow, was_disabled) in arrows.iter() {
        let disabled = nothing_to_scroll || if arrow.up { at_top } else { at_bottom };
        if disabled == was_disabled {
            continue;
        }
        if disabled {
            commands.entity(entity).insert(InteractionDisabled);
        } else {
            commands.entity(entity).remove::<InteractionDisabled>();
        }
    }
}

/// Place the fixed-size square thumb (vanilla style) from the list's scroll
/// geometry; docked at the top while the content still fits the viewport.
pub fn update_chat_scroll_thumb(
    list: Query<&ComputedNode, With<ChatMessageList>>,
    track: Query<&ComputedNode, With<ChatScrollTrack>>,
    mut thumb: Query<&mut Node, With<ChatScrollThumb>>,
) {
    let (Ok(list), Ok(track)) = (list.single(), track.single()) else {
        return;
    };
    let Ok(mut node) = thumb.single_mut() else {
        return;
    };

    let content = list.content_size.y;
    let viewport = list.size.y;
    let track_h = track.size.y * track.inverse_scale_factor;
    let thumb_h = GUTTER_W * hud_scale();
    let progress = if content > viewport {
        (list.scroll_position.y / (content - viewport)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let top = progress * (track_h - thumb_h).max(0.0);
    // compare-before-write so an idle scrollbar doesn't dirty the layout
    let new_top = px(top);
    if node.top != new_top {
        node.top = new_top;
    }
}

/// Mark the selected entry of the dropdown. The rows are tinted like the tab
/// strip (the selected one in its channel colour, the rest in the shared
/// inactive grey) — the data gives the dropdown no per-entry colours, so it
/// borrows the tab's, which are the same five channels.
pub fn tint_chat_mode_rows(
    state: Res<ChatState>,
    mut labels: Query<(&ChatModeRowLabel, &mut TextColor)>,
    fresh: Query<(), Added<ChatModeRowLabel>>,
) {
    if !state.is_changed() && fresh.is_empty() {
        return;
    }
    for (row, mut color) in labels.iter_mut() {
        color.0 = if row.tab == state.mode {
            tab_label_color(row.tab)
        } else {
            INACTIVE_LABEL
        };
    }
}

/// Tint tab cells/lamps/labels by the active tab.
pub fn update_chat_tab_visuals(
    state: Res<ChatState>,
    mut cells: Query<(&ChatTabCell, &mut ImageNode), (Without<ChatTabLamp>, Without<ChatTabLabel>)>,
    mut lamps: Query<(&ChatTabLamp, &mut ImageNode), Without<ChatTabCell>>,
    mut labels: Query<(&ChatTabLabel, &mut TextColor)>,
    fresh: Query<(), Added<ChatTabCell>>,
    mut last_tab: Local<Option<ChatTab>>,
) {
    if *last_tab == Some(state.active_tab) && fresh.is_empty() {
        return;
    }
    *last_tab = Some(state.active_tab);
    for (cell, mut image) in cells.iter_mut() {
        image.color = if cell.tab == state.active_tab {
            Color::WHITE
        } else {
            INACTIVE_TINT
        };
    }
    for (lamp, mut image) in lamps.iter_mut() {
        image.color = if lamp.tab == state.active_tab {
            Color::WHITE
        } else {
            INACTIVE_TINT
        };
    }
    for (label, mut color) in labels.iter_mut() {
        color.0 = if label.tab == state.active_tab {
            tab_label_color(label.tab)
        } else {
            INACTIVE_LABEL
        };
    }
}

/// Fold, zoom: the window's height. Its bottom stays on the underbar, and
/// what lies beside the list grows with it (`wire_chat`).
pub fn apply_chat_window_mode(
    state: Res<ChatState>,
    mut roots: Query<(&ChatRoot, &mut Node)>,
    mut folds: Query<&mut Visibility, With<Folds>>,
    fresh: Query<(), Added<ChatRoot>>,
    mut last_modes: Local<Option<(bool, bool)>>,
) {
    let modes = (state.collapsed, state.expanded);
    if *last_modes == Some(modes) && fresh.is_empty() {
        return;
    }
    *last_modes = Some(modes);
    for (root, mut node) in &mut roots {
        node.height = px(match modes {
            (true, _) => root.folded,
            (false, true) => root.large,
            (false, false) => root.small,
        });
    }
    for mut visibility in &mut folds {
        *visibility = if state.collapsed {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
    }
}

/// Idle fade: without chat activity the window chrome fades out over
/// [`FADE_DURATION_SECS`] after [`FADE_AFTER_SECS`] — leaving only the bare
/// message text visible — and snaps back on any activity: a new line, Enter,
/// tab/button clicks (all of which touch the history or the state) or hovering
/// the window area. Applied by walking the subtree and scaling the alpha of
/// every `ImageNode`/`TextColor` (all chat art uses alpha-1 tints, so setting
/// the alpha directly is lossless); [`ChatMessageRow`] texts are exempt.
///
/// What is not seen takes no click: once faded, everything but the lines is
/// hidden, which takes it out of picking, and the ground is not hovered. So gold
/// that lies behind the input row is picked up, and the pointer brings the chat
/// back only over its lines. Folded there are no lines to point at, so the strip
/// that is left stays hoverable.
///
/// The original fades nothing on idle and has a transparency slider instead, so
/// this is behind `chat.idle_fade`.
#[allow(clippy::too_many_arguments)]
pub fn fade_chat_window(
    config: Res<ClientConfig>,
    time: Res<Time>,
    history: Res<ChatHistory>,
    state: Res<ChatState>,
    mut roots: Query<(Entity, &Hovered, &mut Pickable), With<ChatRoot>>,
    children: Query<&Children>,
    lines: Query<(), With<ChatMessageRow>>,
    mut images: Query<&mut ImageNode>,
    mut texts: Query<&mut TextColor, Without<ChatMessageRow>>,
    mut shown: Query<&mut Visibility>,
    (mut last_activity, mut applied): (Local<f64>, Local<Option<f32>>),
    mut hidden: Local<Vec<Entity>>,
) {
    let now = time.elapsed_secs_f64();
    let hovered = roots.iter().any(|(_, hovered, _)| hovered.get());
    if hovered || history.is_changed() || state.is_changed() || *last_activity == 0.0 {
        *last_activity = now;
    }
    let idle = (now - *last_activity) as f32;
    let alpha = if !config.chat.idle_fade || state.input_open || idle <= FADE_AFTER_SECS {
        1.0
    } else {
        (1.0 - (idle - FADE_AFTER_SECS) / FADE_DURATION_SECS).clamp(0.0, 1.0)
    };
    // a new window is fully there
    if applied.unwrap_or(1.0) == alpha {
        return;
    }
    *applied = Some(alpha);

    for part in hidden.drain(..) {
        if let Ok(mut visibility) = shown.get_mut(part) {
            *visibility = Visibility::Inherited;
        }
    }
    let gone = alpha == 0.0 && !state.collapsed;
    for (root, _, mut ground) in &mut roots {
        ground.is_hoverable = !gone;
        for &part in children.get(root).into_iter().flatten() {
            let has_lines = children.iter_descendants(part).any(|e| lines.contains(e));
            if !gone || has_lines || lines.contains(part) {
                continue;
            }
            if let Ok(mut visibility) = shown.get_mut(part) {
                if *visibility != Visibility::Hidden {
                    *visibility = Visibility::Hidden;
                    hidden.push(part);
                }
            }
        }
        let mut stack = vec![root];
        while let Some(entity) = stack.pop() {
            if let Ok(mut image) = images.get_mut(entity) {
                image.color.set_alpha(alpha);
            }
            if let Ok(mut text) = texts.get_mut(entity) {
                text.0.set_alpha(alpha);
            }
            if let Ok(kids) = children.get(entity) {
                stack.extend(kids.iter());
            }
        }
    }
}

/// Drive `GDR_CHAT_STA_PENALTY`: the remaining restriction seconds while the
/// server's 0x302D mute runs, hidden otherwise.
pub fn update_chat_penalty(
    time: Res<Time>,
    state: Res<ChatState>,
    tables: Res<Tables>,
    mut labels: Query<(&mut Text, &mut Node), With<ChatPenaltyLabel>>,
) {
    let ui_strings = &tables.ui_strings;
    let remaining = state
        .restricted_until
        .map(|until| until - time.elapsed_secs_f64());
    let text = match remaining {
        Some(secs) if secs > 0.0 => Some(format_restriction(
            ui_strings.get_or(CANT_CHATTING_KEY, CANT_CHATTING_FALLBACK),
            secs.ceil() as u32,
        )),
        _ => None,
    };
    for (mut label, mut node) in labels.iter_mut() {
        match &text {
            Some(text) => {
                if label.0 != *text {
                    label.0.clone_from(text);
                }
                if node.display != Display::Flex {
                    node.display = Display::Flex;
                }
            }
            None => {
                if node.display != Display::None {
                    node.display = Display::None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `CreateChatMode` holds one row (`0,6,136,20`) above its lower cap
    /// (`0,24,136,4`); five rows push the cap down by four.
    #[test]
    fn five_modes_push_the_lower_cap_down() {
        let (list, down) = ((6.0, 26.0), (24.0, 28.0));
        assert_eq!(stack_rows(1, list, down), (20.0, 24.0, 28.0));
        assert_eq!(stack_rows(5, list, down), (100.0, 104.0, 108.0));
    }

    /// The dropdown file carries no strings (`Text=""` everywhere); its five
    /// entries are the text table's `UIIT_CTL_CHAT_ALL` plus the complete
    /// four-key `UIIT_CTL_CHATMENU_*` run.
    #[test]
    fn chat_mode_entries_come_from_the_chatmenu_key_run() {
        assert_eq!(mode_label_key(ChatTab::All), "UIIT_CTL_CHAT_ALL");
        assert_eq!(mode_label_key(ChatTab::Party), "UIIT_CTL_CHATMENU_PARTY");
        assert_eq!(mode_label_key(ChatTab::Guild), "UIIT_CTL_CHATMENU_GUILD");
        assert_eq!(mode_label_key(ChatTab::Alliance), "UIIT_CTL_CHATMENU_ALLY");
        assert_eq!(
            mode_label_key(ChatTab::Academy),
            "UIIT_CTL_CHATMENU_TRAININGCAMP"
        );
    }

    /// The five lamp rects are the only data anchor for the code-drawn tab
    /// strip: x-run 50/101/152/203/254 (pitch 51), each 4x8, all at y=6.
    #[test]
    fn tab_strip_geometry_follows_the_lamp_run() {
        let lamp_x = [50.0, 101.0, 152.0, 203.0, 254.0];
        for (i, x) in lamp_x.iter().enumerate() {
            let cell_x = TAB_X0 + TAB_W * i as f32;
            assert_eq!(x - cell_x, LAMP_OFFSET.0, "lamp {i} offset in its cell");
        }
        // pitch equals the cell width, and the strip ends well short of 399
        assert_eq!(lamp_x[1] - lamp_x[0], TAB_W);
        assert_eq!(TAB_X0 + TAB_W * 5.0, 300.0);
        assert_eq!(LAMP_SIZE, (4.0, 8.0));
        // chat_tab.ddj is 52x20 with a transparent right column and 2 bottom
        // rows -> the visible art is exactly one cell wide
        assert_eq!(TAB_ART, (TAB_W, 18.0));
    }

    /// The lamp `FontColor`s are ARGB; reading components 1-3 instead of 2-4
    /// silently worked for All/Party/Guild (alpha and red are both 255) and
    /// broke Alliance, while Academy was invented outright.
    #[test]
    fn tab_label_colors_are_the_argb_rgb_components() {
        assert_eq!(tab_label_color(ChatTab::All), Color::WHITE);
        assert_eq!(
            tab_label_color(ChatTab::Party),
            Color::srgb_u8(255, 245, 122)
        );
        assert_eq!(
            tab_label_color(ChatTab::Guild),
            Color::srgb_u8(255, 186, 77)
        );
        // both carry FontColor 255,239,153,255
        assert_eq!(
            tab_label_color(ChatTab::Alliance),
            Color::srgb_u8(239, 153, 255)
        );
        assert_eq!(
            tab_label_color(ChatTab::Academy),
            Color::srgb_u8(239, 153, 255)
        );
    }

    /// Each control of section `Create` by its rect: above the list
    /// (`27,28,365,343`) it stays at the top, beside it it grows with it,
    /// below it it stays on the bottom.
    #[test]
    fn what_lies_beside_the_list_grows_with_it() {
        let at = |y: f32, h: f32| follows(y, y + h, (28.0, 371.0));
        assert_eq!(at(-152.0, 153.0), Follows::Top); // GDR_WHISPERLIST
        assert_eq!(at(6.0, 8.0), Follows::Top); // the lamps
        assert_eq!(at(21.0, 4.0), Follows::Top); // GDR_CHAT_BG_UP
        assert_eq!(at(25.0, 348.0), Follows::Both); // GDR_CHAT_BG_MID
        assert_eq!(at(28.0, 343.0), Follows::Both); // the lists
        assert_eq!(at(36.0, 308.0), Follows::Both); // GDR_CHAT_VSCROLL
        assert_eq!(at(373.0, 4.0), Follows::Bottom); // GDR_CHAT_BG_DOWN
        assert_eq!(at(378.0, 20.0), Follows::Bottom); // input, size and mode button
        assert_eq!(at(380.0, 20.0), Follows::Bottom); // GDR_CHAT_STA_PENALTY
    }

    /// The small window fills the room from the board's place (`546`) down
    /// to the underbar; of it the list keeps 83, the scroll bar 48.
    #[test]
    fn the_small_window_ends_on_the_underbar() {
        let (board_top, large) = (546.0, 398.0);
        let small = UNDERBAR_TOP - board_top;
        assert_eq!(small, 138.0);
        assert_eq!(small - 28.0 - (large - 371.0), 83.0);
        assert_eq!(small - 36.0 - (large - 344.0), 3.0 * GUTTER_W);
        assert_eq!(DESIGN_H - UNDERBAR_TOP, 84.0);
    }

    /// A quiet chat fades but for its lines. The pointer, the open input, a new line and the key
    /// switched off each bring it back in one frame.
    #[test]
    fn a_quiet_chat_fades_and_comes_back_at_once() {
        use crate::plugins::hud::window_smoke::hud_app;

        let config = hud_app().world_mut().remove_resource::<ClientConfig>();
        let config = config.expect("the HUD has the config");
        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<ChatHistory>()
            .init_resource::<ChatState>()
            .insert_resource(config)
            .add_systems(Update, fade_chat_window);
        app.world_mut()
            .resource_mut::<ClientConfig>()
            .chat
            .idle_fade = true;
        let root = ChatRoot {
            large: 1.0,
            small: 1.0,
            folded: 1.0,
        };
        let root = (root, Hovered(false), Pickable::default());
        let root = app.world_mut().spawn(root).id();
        let frame = (ImageNode::default(), Visibility::default(), ChildOf(root));
        let frame = app.world_mut().spawn(frame).id();
        let line = (
            ChatMessageRow,
            TextColor::WHITE,
            Visibility::default(),
            ChildOf(root),
        );
        let line = app.world_mut().spawn(line).id();
        let mut after = |secs: f32, change: &dyn Fn(&mut World)| {
            let world = app.world_mut();
            change(world);
            let step = std::time::Duration::from_secs_f32(secs);
            world.resource_mut::<Time>().advance_by(step);
            app.update();
            let world = app.world();
            let text = world.get::<TextColor>(line).unwrap().0.alpha();
            assert_eq!(text, 1.0, "the lines stay");
            let alpha = world.get::<ImageNode>(frame).unwrap().color.alpha();
            // unseen, it takes no click, and neither does the ground
            let hidden = *world.get::<Visibility>(frame).unwrap() == Visibility::Hidden;
            assert_eq!(hidden, alpha == 0.0);
            assert_eq!(world.get::<Pickable>(root).unwrap().is_hoverable, !hidden);
            assert_ne!(*world.get::<Visibility>(line).unwrap(), Visibility::Hidden);
            alpha
        };
        let hover = |on| {
            move |world: &mut World| {
                world.entity_mut(root).insert(Hovered(on));
            }
        };
        let input = |on| {
            move |world: &mut World| {
                world.resource_mut::<ChatState>().input_open = on;
            }
        };
        let quiet = FADE_AFTER_SECS + FADE_DURATION_SECS + 1.0;
        let nothing = |_: &mut World| {};

        assert_eq!(after(1.0, &nothing), 1.0);
        assert_eq!(after(FADE_AFTER_SECS - 1.0, &nothing), 1.0);
        assert_eq!(after(quiet, &nothing), 0.0);
        assert_eq!(after(0.1, &hover(true)), 1.0);
        assert_eq!(after(quiet, &hover(false)), 0.0);
        assert_eq!(after(0.1, &input(true)), 1.0);
        assert_eq!(after(quiet, &nothing), 1.0, "while somebody types");
        assert_eq!(after(0.1, &input(false)), 1.0);
        assert_eq!(after(quiet, &nothing), 0.0);
        let told = |world: &mut World| world.resource_mut::<ChatHistory>().set_changed();
        assert_eq!(after(0.1, &told), 1.0);
        assert_eq!(after(quiet, &nothing), 0.0);
        let off = |world: &mut World| {
            world.resource_mut::<ClientConfig>().chat.idle_fade = false;
        };
        assert_eq!(after(0.1, &off), 1.0);
    }
}
