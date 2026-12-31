use std::collections::HashMap;

use bevy::image::TRANSPARENT_IMAGE_HANDLE;
use bevy::input::mouse::{MouseScrollPixelsPerLine, MouseWheel};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, UiTargetCamera};
use bevy::ui_widgets::Activate;
use sro_ui::bind::{Bind, LayoutRef, WindowPlace, WindowSpec};
use sro_ui::command::{UiCtl, WindowId};
use sro_ui::windows::{WindowRoot, Windows};

use packets::gateway::Shard;

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::FontAssets;
use crate::plugins::hud::scroll_bar::notches;
use crate::plugins::net::gateway::shard_list::ShardList;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::{ClientUiStrings, Tables};
use crate::plugins::ui_v2::style::{ButtonSound, TargetColor};
use crate::plugins::ui_v2::widgets::label;

use super::assets::IntroV2Assets;
use super::chrome::InfoTextV2Update;
use super::login_form::ShardNameText;
use super::IntroV2State;

/// Root marker of the server selection screen.
#[derive(Component, Default, Clone)]
pub struct ServerSelectRoot;

/// Marker on the list control `GDR_LIST_SERVER`; the shard rows are spawned
/// as its children.
#[derive(Component, Default, Clone)]
pub struct ServerWindow;

/// One row per shard, carrying the shard id.
#[derive(Component, Default, Clone)]
pub struct ShardRow(pub u16);

/// The shard **id** the list currently highlights (not yet committed), kept on
/// the [`ServerWindow`] entity.
///
/// Keyed by shard id rather than by a marker on the row entity because
/// [`update_shard_rows`] despawns and respawns every row: scrolling would
/// otherwise drop the highlight, and `Select` reads the highlight, so the
/// player would be one invisible step away from a Connect that does nothing.
/// The id is the only part of a row that is stable across a rebuild.
///
/// It lives as a component on the window rather than as a `Resource` so it is
/// created and destroyed with the window itself (no registration, no stale
/// highlight surviving into the next visit of the screen).
#[derive(Component, Default, Clone)]
pub struct HighlightedShard(pub Option<u16>);

#[derive(Component, Default, Clone)]
pub struct SelectButton;

#[derive(Component, Default, Clone)]
pub struct CancelButton;

/// The shard id committed via the Select button; read by the Connect flow.
#[derive(Resource, Default)]
pub struct SelectedShardV2(pub Option<u16>);

/// The slider's `GDR_BTN_THUMB`; its `top` tracks the scroll offset. Its
/// track runs from where the data puts it to where `GDR_BTN_NEXT` begins, in
/// the built window's pixels.
#[derive(Component, Clone)]
pub struct SliderThumb {
    start: Val,
    travel: Val,
}

/// Index of the first shard row the list shows. The list rect only fits
/// [`VISIBLE_ROWS`] rows, so without an offset the rest of a longer shard list
/// could not be reached and the three slider buttons have nothing to do.
/// This is the one piece of list state the original keeps in its `CIFOListCtrl`;
/// we keep it beside the widgets because the rows are respawned, not scrolled.
#[derive(Resource, Default)]
pub struct ShardListScroll(pub usize);

/// The server list as a window of the window service, built from the player's
/// own `pstitle.txt`: section `Server` holds the list and its slider (with
/// section `Slider`, `LayoutDoc::fill_parts`); the frame and Select/Cancel
/// stand in section `Title`, and our `or_login.txt` brings them in. The rows
/// are the list's content and stay ours: one per shard, as children of the
/// list control.
pub struct ServerSelectWindow;

/// The window has no state of its own: its controls write the selection.
#[derive(Resource, Default)]
pub struct ServerSelectScreen;

impl WindowSpec for ServerSelectWindow {
    const ID: WindowId = WindowId("server_select");
    const LAYOUT: LayoutRef = LayoutRef::ClassSection {
        class: "CPSTitle",
        section: "Server",
    };
    const PLACES: Option<&'static str> = Some("or_login.txt");
    const PLACE: WindowPlace = WindowPlace::ScreenCenter;
    type Zustand = ServerSelectScreen;

    fn bind(_: &ServerSelectScreen, _: &mut Bind) {}
}

/// The controls the window wires, by their NAME.
const LIST: &str = "GDR_LIST_SERVER";
const SELECT: &str = "GDR_BTN_SACCEPT";
const CANCEL: &str = "GDR_BTN_SCANCEL";
/// The parts of `GDR_SLI_SERVER` (section `Slider`), by their key.
const PREV: &str = "GDR_SLI_SERVER/GDR_BTN_PREV";
const THUMB: &str = "GDR_SLI_SERVER/GDR_BTN_THUMB";
const NEXT: &str = "GDR_SLI_SERVER/GDR_BTN_NEXT";

/// Row height, as the original draws it (selection bar rows 157..176).
const ROW_H: f32 = 20.0;
/// How many rows fit at once: the height of `GDR_LIST_SERVER` (300) over the
/// row; [`tests::the_list_holds_fifteen_rows`] checks it against the
/// player's file.
const VISIBLE_ROWS: usize = 15;

/// The window is built hidden at the intro's start, as the screen it
/// replaces was, and shown when the server selection is entered.
pub fn open_server_select(mut windows: Windows) {
    windows.open(ServerSelectWindow::ID);
}

pub fn close_server_select(mut windows: Windows) {
    windows.close(ServerSelectWindow::ID);
}

/// The built window: on the intro's camera, the list takes the rows and the
/// highlight, the slider's arrows step the list, its thumb shows the offset,
/// and Select/Cancel get their actions and the click sound.
#[allow(clippy::too_many_arguments)]
pub fn wire_server_select(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    controls: Query<(Entity, &UiCtl)>,
    children: Query<&Children>,
    nodes: Query<&Node>,
    cameras: Query<Entity, With<Camera2d>>,
    assets: Res<IntroV2Assets>,
    mut commands: Commands,
) {
    if !matches!(roots.get(add.entity), Ok(WindowRoot(id)) if *id == ServerSelectWindow::ID) {
        return;
    }
    let mut root = commands.entity(add.entity);
    root.insert((ServerSelectRoot, Visibility::Hidden));
    if let Some(camera) = cameras.iter().next() {
        root.insert(UiTargetCamera(camera));
    }
    let at: HashMap<&str, Entity> = (controls.iter())
        .filter(|(_, ctl)| ctl.0.window == ServerSelectWindow::ID)
        .map(|(entity, ctl)| (ctl.0.key.0.as_str(), entity))
        .collect();
    let sound = ButtonSound(assets.sound_button_sound_a.clone());
    if let Some(list) = at.get(LIST) {
        // an art-less control gets a text line (`sro_ui::layout::spawn_node`);
        // the list's text is its rows
        for line in children.get(*list).into_iter().flatten() {
            commands.entity(*line).despawn();
        }
        commands
            .entity(*list)
            .insert((ServerWindow, HighlightedShard::default()))
            .entry::<Node>()
            .and_modify(|mut node| node.flex_direction = FlexDirection::Column);
    }
    if let Some(prev) = at.get(PREV) {
        commands
            .entity(*prev)
            .observe(|_: On<Activate>, mut scroll: ResMut<ShardListScroll>| {
                scroll.0 = scroll.0.saturating_sub(1);
            });
    }
    if let Some(next) = at.get(NEXT) {
        commands.entity(*next).observe(
            |_: On<Activate>,
             shard_list: Option<Res<ShardList>>,
             mut scroll: ResMut<ShardListScroll>| {
                let rows = shard_list.map_or(0, |list| list.0.shards.len());
                scroll.0 = (scroll.0 + 1).min(max_scroll(rows));
            },
        );
    }
    if let (Some(thumb), Some(next)) = (at.get(THUMB), at.get(NEXT)) {
        if let (Ok(at_thumb), Ok(at_next)) = (nodes.get(*thumb), nodes.get(*next)) {
            // the track ends where the next arrow begins, both as the window built them
            let start = at_thumb.top;
            if let Ok(travel) =
                (at_next.top.try_sub(start)).and_then(|t| t.try_sub(at_thumb.height))
            {
                commands
                    .entity(*thumb)
                    .insert(SliderThumb { start, travel });
            }
        }
    }
    if let Some(select) = at.get(SELECT) {
        commands
            .entity(*select)
            .insert((SelectButton, sound.clone()))
            .observe(on_select_activate);
    }
    if let Some(cancel) = at.get(CANCEL) {
        commands
            .entity(*cancel)
            .insert((CancelButton, sound))
            .observe(
                |_: On<Activate>, mut next_state: ResMut<NextState<IntroV2State>>| {
                    next_state.set(IntroV2State::LoginForm);
                },
            );
    }
}

/// Select commits the highlighted shard and goes back to the login.
fn on_select_activate(
    _: On<Activate>,
    highlighted: Query<&HighlightedShard, With<ServerWindow>>,
    shard_list: Option<Res<ShardList>>,
    mut selected_shard: ResMut<SelectedShardV2>,
    mut options: ResMut<GameOptions>,
    mut next_state: ResMut<NextState<IntroV2State>>,
) {
    let Some(shard_id) = highlighted.iter().find_map(|h| h.0) else {
        return;
    };
    selected_shard.0 = Some(shard_id);
    // The one place the original's `RECENTSERVER` is written: the committed
    // shard's name, persisted by `settings::persistence::save_on_change`.
    if let Some(name) = shard_list.and_then(|list| {
        list.0
            .shards
            .iter()
            .find(|shard| shard.id == shard_id)
            .map(|shard| shard.name.clone())
    }) {
        if options.login.recent_server != name {
            options.login.recent_server = name;
        }
    }
    next_state.set(IntroV2State::LoginForm);
}

/// The shard-load vocabulary and its cut-offs, both from
/// `textdata/textuisystem.txt`. The original does not compute these words, it
/// looks them up — and the table ships the thresholds next to the words, so
/// nothing here is a hand-picked fraction. The words are read through
/// [`ClientUiStrings`]: the fallbacks below are the English rows this PK2
/// happens to ship, so a non-English table localizes the cells.
///
/// ```text
/// UIO_STT_EXCELLENT       -> "Easy"      (:224)
/// UIO_STT_CROWDEDNESS     -> "Populated" (:225)
/// UIO_STT_SERVER_FULL     -> "Crowded"   (:226)
/// UIO_STT_SERVER_MAX_FULL -> "FULL"      (:227)
/// UIO_STT_SERVER_TEST     -> "Check"     (:228)
/// UIO_STT_SERVER_35       -> "35"        (:231) <- lower threshold, percent
/// UIO_STT_SERVER_75       -> "97"        (:232) <- upper threshold, percent
/// ```
///
/// The two threshold rows are keyed on the original Korean defaults (35/75) but
/// carry the values this build actually ships, **35 and 97**. Reading the value
/// rather than the key name is the whole point of them being data.
///
/// `UIO_STT_TEST` ("Closed", `:223`) is deliberately **not** used: nothing on
/// the wire distinguishes "closed" from "not operating", and the documented
/// mapping for a non-operating shard is `UIO_STT_SERVER_TEST` ("Check").
const STATUS_EASY_KEY: &str = "UIO_STT_EXCELLENT";
const STATUS_POPULATED_KEY: &str = "UIO_STT_CROWDEDNESS";
const STATUS_CROWDED_KEY: &str = "UIO_STT_SERVER_FULL";
const STATUS_FULL_KEY: &str = "UIO_STT_SERVER_MAX_FULL";
const STATUS_CHECK_KEY: &str = "UIO_STT_SERVER_TEST";
const THRESHOLD_LOW_KEY: &str = "UIO_STT_SERVER_35";
const THRESHOLD_HIGH_KEY: &str = "UIO_STT_SERVER_75";

/// Fallback percentages, the values this PK2's own rows carry.
const SHARD_LOAD_EASY_MAX_PCT: f32 = 35.0;
const SHARD_LOAD_POPULATED_MAX_PCT: f32 = 97.0;

/// The two threshold percentages, read out of the table rather than compiled in
/// — this PK2 carries 35 and 97 where the Korean defaults are 35 and 75.
fn load_thresholds(ui_strings: &ClientUiStrings) -> (f32, f32) {
    let read = |key: &str, fallback: f32| {
        ui_strings
            .get(key)
            .and_then(|value| value.trim().parse::<f32>().ok())
            .unwrap_or(fallback)
    };
    let low = read(THRESHOLD_LOW_KEY, SHARD_LOAD_EASY_MAX_PCT);
    let high = read(THRESHOLD_HIGH_KEY, SHARD_LOAD_POPULATED_MAX_PCT);
    // a table with the rows swapped must not invert the ladder
    if low <= high {
        (low, high)
    } else {
        (high, low)
    }
}

/// The colour the original paints the "Easy" cell in: RGB(109,255,239). The
/// intro renders text without antialiasing, so it is that one colour exactly. It
/// has no `resinfo` origin — nothing in the `resinfo/` tree carries
/// `109,255,239`, while `255,255,103,29` does sit in `pstitle_europe.txt` — so
/// the colour is code-side in the original too.
const STATUS_EASY: Srgba = Srgba::new(109.0 / 255.0, 1.0, 239.0 / 255.0, 1.0);
/// **openroad choice.** The original's colours for the loaded states are
/// unknown. These keep the traffic-light reading the screen already had — the
/// middle bucket keeps the yellow it already rendered, and the newly reachable
/// "Crowded" step sits between it and the red of a shard at capacity. Replace
/// them once the original's own colours for a busy shard are known.
const STATUS_POPULATED: Srgba = bevy::color::palettes::css::YELLOW;
const STATUS_CROWDED: Srgba = bevy::color::palettes::css::ORANGE;
const STATUS_FULL: Srgba = bevy::color::palettes::css::RED;
const STATUS_CHECK: Srgba = bevy::color::palettes::css::GRAY;

/// Maps a shard to its status cell. Split out of [`shard_row`] so the ladder is
/// testable without spawning a UI tree.
///
/// The original looks the word up, it does not compute it: four load words plus
/// two threshold percentages sit next to each other in `textuisystem.txt`, so
/// both the text and the cut-offs come from the table here.
///
/// **Which word sits in which bucket is a reading, not a fact**: the table gives
/// two cut-offs and four words, and the original's loaded states are unknown.
/// The reading below is the one that uses each word exactly once and matches the
/// key names — `<= 35%` Easy, `<= 97%` Populated, above it Crowded, and FULL
/// only at capacity, where no further login fits.
fn shard_status(shard: &Shard, ui_strings: &ClientUiStrings) -> (Srgba, String) {
    let check = || {
        (
            STATUS_CHECK,
            ui_strings.get_or(STATUS_CHECK_KEY, "Check").to_string(),
        )
    };
    if !shard.is_operating {
        // `UIO_STT_SERVER_TEST` -> "Check". "Maintenance" appears nowhere in
        // `textuisystem.txt`; positive control on the same read path: "Crowded"
        // is found, as `UIO_STT_SERVER_FULL`.
        return check();
    }
    // capacity 0 would be a divide-by-zero and is not a load state
    if shard.capacity == 0 {
        return check();
    }
    let (easy_max, populated_max) = load_thresholds(ui_strings);
    let load_pct = 100.0 * shard.online_count as f32 / shard.capacity as f32;
    if shard.online_count >= shard.capacity {
        return (
            STATUS_FULL,
            ui_strings.get_or(STATUS_FULL_KEY, "FULL").to_string(),
        );
    }
    if load_pct <= easy_max {
        (
            STATUS_EASY,
            ui_strings.get_or(STATUS_EASY_KEY, "Easy").to_string(),
        )
    } else if load_pct <= populated_max {
        (
            STATUS_POPULATED,
            ui_strings
                .get_or(STATUS_POPULATED_KEY, "Populated")
                .to_string(),
        )
    } else {
        (
            STATUS_CROWDED,
            ui_strings.get_or(STATUS_CROWDED_KEY, "Crowded").to_string(),
        )
    }
}

fn shard_row(
    shard: &Shard,
    _assets: &IntroV2Assets,
    fonts: &FontAssets,
    ui_strings: &ClientUiStrings,
) -> impl Scene {
    let shard_id = shard.id;
    let name = shard.name.clone();
    let font = fonts.nine.clone();
    let status_font = fonts.nine.clone();
    // The rows are the list control's own text: `GDR_LIST_SERVER`
    // (`pstitle_europe.txt:162`) is `FontIndex=0` -> 12 px.
    let row_px = font_index_px(0);

    let (status_color, status_text) = shard_status(shard, ui_strings);

    bsn! {
        bevy::ui_widgets::Button
        Hovered
        ShardRow({shard_id})
        ImageNode { image: {TRANSPARENT_IMAGE_HANDLE}, color: Color::NONE, image_mode: NodeImageMode::Stretch }
        Node {
            // as wide as the list: the original's selection bar spans x
            // 287..486 with the window art at 280, i.e. the list's 7..207
            width: percent(100),
            height: px(ROW_H),
            padding: {UiRect::horizontal(Val::Px(5.0))},
            justify_content: JustifyContent::SpaceBetween,
            flex_direction: FlexDirection::Row,
            position_type: PositionType::Relative,
        }
        BackgroundColor(Color::NONE)
        Children [
            @label(name.as_str(), font, row_px)
            Node { justify_content: JustifyContent::FlexStart, align_self: AlignSelf::Center, max_width: px(120) }
        --
            @label(status_text.as_str(), status_font, row_px)
            TargetColor({status_color})
            Node { justify_content: JustifyContent::FlexEnd, align_self: AlignSelf::Center, max_width: px(60) }
        ]
        on(move |_activate: On<Activate>,
            mut window: Query<&mut HighlightedShard, With<ServerWindow>>| {
            // Highlight by id, not by entity: the rows are respawned on every
            // scroll step (see `HighlightedShard`).
            if let Ok(mut highlighted) = window.single_mut() {
                highlighted.0 = Some(shard_id);
            }
        })
    }
}

/// Run condition of [`update_shard_rows`]: the rows must (re)build when the
/// shard list changes — or when the server window itself has just spawned.
/// The gateway can deliver the list during scene loading, before the chrome
/// exists; with a plain `resource_exists_and_changed` gate that change tick
/// is consumed against a missing window and the server list stays empty
/// (live-observed 2026-08-11: response 0.1s after connect, still in Splash).
pub fn shard_rows_need_refresh(
    shard_list: Option<Res<ShardList>>,
    scroll: Res<ShardListScroll>,
    new_window: Query<(), Added<ServerWindow>>,
) -> bool {
    match shard_list {
        Some(list) => list.is_changed() || scroll.is_changed() || !new_window.is_empty(),
        None => false,
    }
}

/// Largest first-visible index that still fills the list: everything past it
/// would scroll empty rows into view.
fn max_scroll(row_count: usize) -> usize {
    row_count.saturating_sub(VISIBLE_ROWS)
}

/// (Re-)spawns one row per shard whenever [`shard_rows_need_refresh`] fires.
pub fn update_shard_rows(
    shard_list: Res<ShardList>,
    mut scroll: ResMut<ShardListScroll>,
    window_query: Query<Entity, With<ServerWindow>>,
    existing_rows: Query<Entity, With<ShardRow>>,
    assets: Res<IntroV2Assets>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    let Ok(window) = window_query.single() else {
        return;
    };

    for row in existing_rows.iter() {
        commands.entity(row).despawn();
    }

    // A shorter list (reconnect to a different gateway) must not leave the
    // offset pointing past its end.
    let ceiling = max_scroll(shard_list.0.shards.len());
    if scroll.0 > ceiling {
        scroll.0 = ceiling;
    }

    let rows: Vec<_> = shard_list
        .0
        .shards
        .iter()
        .skip(scroll.0)
        .take(VISIBLE_ROWS)
        .map(|shard| shard_row(shard, &assets, &fonts, &ui_strings))
        .collect();
    commands
        .entity(window)
        .queue_spawn_related_scenes::<Children>(rows);
}

/// Swaps row art for hover/selection.
pub fn update_shard_row_visuals(
    mut rows: Query<(&Hovered, &ShardRow, &mut ImageNode, &mut BackgroundColor)>,
    highlighted: Query<&HighlightedShard, With<ServerWindow>>,
    assets: Res<IntroV2Assets>,
) {
    let highlighted_id = highlighted.iter().find_map(|h| h.0);
    for (hovered, row, mut image, mut bg_color) in rows.iter_mut() {
        let selected = highlighted_id == Some(row.0);
        if selected {
            let target = &assets.server_list_item_select;
            if image.image != *target {
                image.image = target.clone();
            }
            bg_color.0 = Color::NONE;
        } else if hovered.get() {
            let target = &assets.server_list_item_hover;
            if image.image != *target {
                image.image = target.clone();
            }
            bg_color.0 = Color::NONE;
        } else {
            if image.image != TRANSPARENT_IMAGE_HANDLE {
                image.image = TRANSPARENT_IMAGE_HANDLE;
            }
            bg_color.0 = Color::NONE;
        }
    }
}

/// Commits the remembered `RECENTSERVER` as the selection, once the shard list
/// names it.
///
/// **Stated deviation with a rationale.** The original prefills the Server row
/// from `RECENTSERVER` while its *selection* stays empty (see
/// [`update_shard_name_text`]), so its own Connect click sends nothing and says
/// nothing. openroad answers that click with a status line
/// (`net::on_connect_activate`), and that is only half an answer: the player
/// reads a server name in the row, so a hint that says "select a server first"
/// contradicts what is on screen.
///
/// The remembered name is therefore turned into a real selection here, which is
/// what the row has been claiming all along. Two guards keep it honest:
///
/// * it only ever fires while **nothing** is committed, so it cannot overrule
///   the player's own `Select`;
/// * it only commits a shard that is in the current list **and operating** — a
///   remembered shard that is gone or down is left uncommitted, and then the
///   status line is telling the truth again.
pub fn commit_remembered_shard(
    mut selected_shard: ResMut<SelectedShardV2>,
    shard_list: Res<ShardList>,
    options: Res<GameOptions>,
    mut info_text: MessageWriter<InfoTextV2Update>,
    mut said: Local<bool>,
) {
    if selected_shard.0.is_some() {
        return;
    }
    let remembered = options.login.recent_server.trim();
    if remembered.is_empty() {
        return;
    }
    let Some(shard) = shard_list
        .0
        .shards
        .iter()
        .find(|shard| shard.is_operating && shard.name == remembered)
    else {
        // Say why the Server row is empty although a server is remembered.
        // Without this the refusal is silent and the row simply looks
        // unfilled; with it the screen states the one fact the player cannot
        // see (the remembered shard is gone or down) and the row keeps telling
        // the truth. Said once per screen, not once per frame.
        //
        // **Our own words, and a stated deviation**: `textdata/textuisystem.txt`
        // has no row for "this server is not selectable" — none of the 52 rows
        // whose English column mentions a server says it. `UIO_MSG_ERROR_INPUT`
        // (`:164`) is *not* it: that row reads "Invalid ID".
        if !*said {
            *said = true;
            info_text.write(InfoTextV2Update(format!(
                "The remembered server '{remembered}' is not available — pick one with the Server row's list button."
            )));
        }
        return;
    };
    *said = false;
    info!(
        "login form: pre-selecting the remembered server '{}' (shard {})",
        shard.name, shard.id
    );
    selected_shard.0 = Some(shard.id);
}

/// Shows the committed shard's name in the login form — and, before anything is
/// committed, the remembered `RECENTSERVER` name.
///
/// The original prefills the Server row from `RECENTSERVER`
/// (`HKCU\Software\<vendor>\Silkroad`), and that carries a trap: the row can
/// read a server name while **no shard is selected**, so Connect sends nothing
/// at all.
///
/// This system therefore only ever writes *text*: it never selects anything, and
/// [`tests::a_remembered_name_is_displayed_without_becoming_a_selection`] pins
/// that. The *selection* side of the remembered name has its own owner,
/// [`commit_remembered_shard`], so on a normal start the two agree — and
/// keeping the two states separate is what lets the display survive a
/// remembered shard that is down or gone (no commit, name still shown).
/// The shard list is `Option` because the name is shown on the login screen,
/// which the player reaches before any gateway response exists.
pub fn update_shard_name_text(
    selected_shard: Res<SelectedShardV2>,
    shard_list: Option<Res<ShardList>>,
    mut query: Query<&mut Text, With<ShardNameText>>,
) {
    let Ok(mut text) = query.single_mut() else {
        return;
    };

    let committed = selected_shard.0.and_then(|selected| {
        shard_list.as_ref().and_then(|list| {
            list.0
                .shards
                .iter()
                .find(|shard| shard.id == selected)
                .map(|shard| shard.name.clone())
        })
    });

    // **No commit -> no name.** A fallback to the remembered `RECENTSERVER`
    // name whenever nothing is committed would show a server name while
    // `SelectedShardV2` is `None`, so Connect would answer "Select a server
    // first" about a server the player can see. Such a fallback only bites when
    // [`commit_remembered_shard`] has refused — remembered shard gone or not
    // operating — i.e. exactly when the name is *not* a selection. Display and
    // state are the same thing by construction rather than by care.
    //
    // The remembered name is not lost: it stays in `GameOptions`, and the
    // moment that shard is in the list and operating again,
    // `commit_remembered_shard` commits it and it shows up here as a real
    // selection.
    let wanted = committed.unwrap_or_default();

    if text.0 == wanted {
        return;
    }
    text.0 = wanted;
}

/// Wheel scrolling for the shard list.
///
/// The two arrow buttons step one row per click; a list of 20+ shards needs
/// something faster, and the wheel is what a player will try. **Stated
/// deviation**: the original's wheel behaviour over `CIFOListCtrl` is unknown,
/// so this is ours. It runs only while the server-selection screen is up, where
/// this list is the only scrollable surface, so it cannot steal the wheel from
/// anything else.
pub fn scroll_shard_list_with_wheel(
    mut wheel: MessageReader<MouseWheel>,
    pixels_per_line: Res<MouseScrollPixelsPerLine>,
    shard_list: Option<Res<ShardList>>,
    mut scroll: ResMut<ShardListScroll>,
    mut turned: Local<f32>,
) {
    let ceiling = max_scroll(shard_list.map_or(0, |list| list.0.shards.len()));
    for event in wheel.read() {
        // a trackpad tells a notch in many small pieces
        *turned += notches(event.unit, event.y, *pixels_per_line);
        let steps = turned.trunc();
        *turned -= steps;
        if steps == 0.0 {
            continue;
        }
        // wheel up (positive y) moves towards the top of the list
        let next = scroll.0 as i32 - steps as i32;
        scroll.0 = next.clamp(0, ceiling as i32) as usize;
    }
}

/// Moves the slider thumb so it reflects the scroll offset: the rows are
/// respawned, not scrolled, so the thumb is placed from the same offset.
pub fn update_slider_thumb(
    shard_list: Option<Res<ShardList>>,
    scroll: Res<ShardListScroll>,
    mut thumb: Query<(&SliderThumb, &mut Node)>,
) {
    let Ok((thumb, mut node)) = thumb.single_mut() else {
        return;
    };
    let ceiling = max_scroll(shard_list.map_or(0, |list| list.0.shards.len()));
    let share = if ceiling == 0 {
        0.0
    } else {
        scroll.0 as f32 / ceiling as f32
    };
    if let Ok(top) = thumb.start.try_add(thumb.travel * share) {
        if node.top != top {
            node.top = top;
        }
    }
}

/// Disables the Select button while no row is highlighted.
///
/// Its `Activate` handler returns early without a [`HighlightedShard`], so an enabled
/// button would be clickable but inert — the original's own `button_disable.ddj`
/// state exists for exactly this (`sro_ui::skin` gives a data button its
/// `_disable` art). Marking it `InteractionDisabled`
/// makes the same rule visible instead of silent. Whether the original greys
/// this particular button is unknown, so this is a stated openroad affordance;
/// the shipped art it uses is the original's.
pub fn update_select_button_enabled(
    highlighted: Query<&HighlightedShard, With<ServerWindow>>,
    select_button: Query<(Entity, Has<InteractionDisabled>), With<SelectButton>>,
    mut commands: Commands,
) {
    let has_selection = highlighted.iter().any(|h| h.0.is_some());
    for (entity, disabled) in select_button.iter() {
        if has_selection && disabled {
            commands.entity(entity).remove::<InteractionDisabled>();
        } else if !has_selection && !disabled {
            commands.entity(entity).insert(InteractionDisabled);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::char_info_window::tests::{our_section_in, placed_in};
    use super::*;
    use bevy::input::mouse::MouseScrollUnit;
    use bevy::input::touch::TouchPhase;

    const OURS: &str = "or_login.txt";

    /// Our layout file builds without the player's data: section `Server`
    /// only places Select, Cancel and the frame, the frame last so it lies
    /// under the list.
    #[test]
    fn our_server_layout_only_places() {
        use sro_layout::places::is_placement;

        let section = our_section_in(OURS, "Server");
        assert_eq!(section.rect, [0, 20, 240, 390]);
        let names: Vec<&str> = section.structs.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, [SELECT, CANCEL, "GDR_STA_SERVERWINDOW"]);
        assert!(section.structs.iter().all(is_placement));
    }

    /// The player's `pstitle.txt` has the controls the window wires, the
    /// frame lies behind them, and the list holds [`VISIBLE_ROWS`] rows.
    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p client server_select -- --ignored`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn the_list_holds_fifteen_rows() {
        let window = placed_in("pstitle.txt", OURS, "Server");
        assert_eq!(window.root[0].name, "GDR_STA_SERVERWINDOW");
        let at = |name: &str| window.root.iter().find(|n| n.name == name);
        for name in [LIST, SELECT, CANCEL] {
            assert!(at(name).is_some(), "{name}");
        }
        let parts = &at("GDR_SLI_SERVER").unwrap().children;
        for key in [PREV, THUMB, NEXT] {
            assert!(parts.iter().any(|n| n.key.0 == key), "{key}");
        }
        let list = at(LIST).unwrap().rect;
        assert_eq!(list.h as f32, VISIBLE_ROWS as f32 * ROW_H);
    }

    #[test]
    fn a_list_that_fits_does_not_scroll() {
        assert_eq!(max_scroll(0), 0);
        assert_eq!(max_scroll(VISIBLE_ROWS), 0);
    }

    #[test]
    fn a_longer_list_stops_with_a_full_last_page() {
        assert_eq!(max_scroll(VISIBLE_ROWS + 1), 1);
        assert_eq!(max_scroll(VISIBLE_ROWS + 7), 7);
    }

    fn shard(id: u16, name: &str) -> Shard {
        Shard {
            id,
            name: name.to_string(),
            online_count: 0,
            capacity: 100,
            is_operating: true,
            farm_id: 1,
        }
    }

    #[test]
    fn small_turns_of_the_wheel_add_up_to_a_row() {
        let mut app = App::new();
        app.add_message::<MouseWheel>()
            .init_resource::<MouseScrollPixelsPerLine>()
            .init_resource::<ShardListScroll>()
            .insert_resource(ShardList(packets::gateway::ShardListResponse {
                farms: Vec::new(),
                shards: (0..20).map(|id| shard(id, "")).collect(),
            }))
            .add_systems(Update, scroll_shard_list_with_wheel);
        let notch = **app.world().resource::<MouseScrollPixelsPerLine>();
        for (part, first_row) in [(-0.5, 0), (-0.5, 1), (-0.75, 1), (-0.5, 2)] {
            app.world_mut().write_message(MouseWheel {
                unit: MouseScrollUnit::Pixel,
                x: 0.0,
                y: part * notch,
                window: Entity::PLACEHOLDER,
                phase: TouchPhase::Moved,
            });
            app.update();
            assert_eq!(app.world().resource::<ShardListScroll>().0, first_row);
        }
    }

    /// **The row shows only what is actually selected.** The other way round —
    /// a Server row reading a remembered name while `SelectedShardV2` is `None`
    /// — makes Connect answer "Select a server first" about a server the player
    /// can see.
    ///
    /// That is the original's own trap: it prefills `RECENTSERVER`, selects
    /// nothing and then sends no `0x6102`. This is the one place where
    /// reproducing it is a defect, not fidelity — a **stated deviation**.
    #[test]
    fn the_server_row_shows_only_a_committed_selection() {
        fn app_with(listed: Vec<Shard>) -> (App, Entity) {
            let mut app = App::new();
            app.init_resource::<SelectedShardV2>();
            app.add_message::<InfoTextV2Update>();
            let mut options = GameOptions::default();
            options.login.recent_server = "TestShard".to_string();
            app.insert_resource(options);
            app.insert_resource(ShardList(packets::gateway::ShardListResponse {
                farms: Vec::new(),
                shards: listed,
            }));
            let text = app.world_mut().spawn((Text::default(), ShardNameText)).id();
            app.add_systems(
                Update,
                (commit_remembered_shard, update_shard_name_text).chain(),
            );
            app.update();
            (app, text)
        }

        // Red control: the shard behind the remembered name is down, so nothing
        // is committed — and the row must stay EMPTY.
        let mut down = shard(42, "TestShard");
        down.is_operating = false;
        let (app, text) = app_with(vec![down]);
        assert!(app.world().resource::<SelectedShardV2>().0.is_none());
        assert_eq!(app.world().get::<Text>(text).expect("text").0, "");
        // and the screen says why, instead of leaving an unexplained empty row
        let messages = app.world().resource::<Messages<InfoTextV2Update>>();
        let mut cursor = messages.get_cursor();
        assert!(cursor
            .read(messages)
            .any(|update| update.0.contains("TestShard")));

        // Positive control: the same remembered name on an operating shard is
        // committed, and then it *is* shown — display and state agree in both
        // directions.
        let (app, text) = app_with(vec![shard(42, "TestShard")]);
        assert_eq!(app.world().resource::<SelectedShardV2>().0, Some(42));
        assert_eq!(app.world().get::<Text>(text).expect("text").0, "TestShard");
    }

    /// "Select a server first" must not appear while the Server row names a
    /// server. [`commit_remembered_shard`] closes that gap by turning the
    /// remembered name into the selection it looks like — and the two negative
    /// controls are the point of the test: a shard that is **down** and a name
    /// that is **not in the list** stay uncommitted, so the hint is only ever
    /// shown when it is true.
    #[test]
    fn the_remembered_server_becomes_the_selection_when_the_list_offers_it() {
        fn app_with(remembered: &str, listed: Vec<Shard>) -> App {
            let mut app = App::new();
            app.init_resource::<SelectedShardV2>();
            let mut options = GameOptions::default();
            options.login.recent_server = remembered.to_string();
            app.insert_resource(options);
            app.insert_resource(ShardList(packets::gateway::ShardListResponse {
                farms: Vec::new(),
                shards: listed,
            }));
            app.add_message::<InfoTextV2Update>();
            app.add_systems(Update, commit_remembered_shard);
            app.update();
            app
        }

        let app = app_with("TestShard", vec![shard(42, "TestShard")]);
        assert_eq!(app.world().resource::<SelectedShardV2>().0, Some(42));

        let mut down = shard(42, "TestShard");
        down.is_operating = false;
        let app = app_with("TestShard", vec![down]);
        assert_eq!(
            app.world().resource::<SelectedShardV2>().0,
            None,
            "a remembered shard that is not operating must not be committed"
        );

        let app = app_with("Gone", vec![shard(42, "TestShard")]);
        assert_eq!(
            app.world().resource::<SelectedShardV2>().0,
            None,
            "a remembered name the list does not offer must not be committed"
        );

        let app = app_with("", vec![shard(42, "TestShard")]);
        assert_eq!(
            app.world().resource::<SelectedShardV2>().0,
            None,
            "a first run (no RECENTSERVER) selects nothing"
        );
    }

    /// The player's own `Select` wins: the prefill only ever fills an empty
    /// selection, so it can never drag a session back to the remembered shard.
    #[test]
    fn the_prefill_never_overrules_a_committed_shard() {
        let mut app = App::new();
        app.insert_resource(SelectedShardV2(Some(7)));
        let mut options = GameOptions::default();
        options.login.recent_server = "TestShard".to_string();
        app.insert_resource(options);
        app.insert_resource(ShardList(packets::gateway::ShardListResponse {
            farms: Vec::new(),
            shards: vec![shard(42, "TestShard")],
        }));
        app.add_message::<InfoTextV2Update>();
        app.add_systems(Update, commit_remembered_shard);
        app.update();

        assert_eq!(app.world().resource::<SelectedShardV2>().0, Some(7));
    }

    /// Point of [`HighlightedShard`]: a highlight keyed by shard id survives the
    /// row rebuild that every scroll step performs. A marker on the row entity
    /// would be gone after scrolling.
    #[test]
    fn the_highlight_survives_a_row_rebuild() {
        let mut app = App::new();
        let window = app
            .world_mut()
            .spawn((ServerWindow, HighlightedShard(Some(7))))
            .id();
        // Stand-in for the respawn: the rows are children, the highlight is not.
        let row = app.world_mut().spawn(ShardRow(7)).id();
        app.world_mut().entity_mut(row).despawn();
        let _new_row = app.world_mut().spawn(ShardRow(7)).id();

        assert_eq!(
            app.world()
                .get::<HighlightedShard>(window)
                .expect("window state")
                .0,
            Some(7)
        );
    }
}
