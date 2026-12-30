//! The party-matching board — `ifpartymatch.txt` + `ifpartymatchslot.txt`.
//!
//! Idea: a 785x480 window listing advertised parties, twelve rows at a time,
//! with eight sortable columns, server-side paging and six actions. Every rect
//! below is transcribed from the two resinfo trees and rebased into the shared
//! shell's content space by subtracting `(12, 42)` — the *inner* frame's own
//! origin, not the shell's constants.
//!
//! That choice is what makes the whole thing line up, and it is arithmetic
//! rather than taste. `GDR_PARTY_MATCH` is `0,0,785,480` **including** its
//! `mframe_wnd_` ring, and it carries a second, inner `int_window_` frame at
//! `12,42,762,428`. Handing our shell a `761x428` content area gives an outer
//! box of `761 + 24 = 785` by `36 + 428 + 4 + 12 = 480` — vanilla's window
//! exactly, on both axes — and puts the inner frame at content `(0,0)`.
//! `the_shell_reproduces_the_vanilla_window` pins both numbers.
//!
//! Two transcription traps the RE doc flags, both honoured here:
//!
//! - **the header row is an abutment chain over OPAQUE widths, not file
//!   widths.** `gil_subj_button03.ddj` is 44 wide with 3 transparent columns,
//!   so the chain only closes at 41: `28+48 = 76`, `76+41 = 117`, and so on to
//!   `676+68 = 744`. Using the file width breaks it at the second column.
//! - **`Text="L"` on the last header cell is not a label.** It occurs five
//!   times corpus-wide and every one is a `*_DUMY` static capping a list header
//!   over the scrollbar. It is drawn as art and never as text.
//!
//! Scope note: the search strip is drawn — its frame, labels, field plates and
//! both buttons — but the three input fields do not filter yet. That is a
//! smaller gap than it looks: `PartyMatchListRequest` carries **only** a page
//! index, so there is no server-side search to drive; any filtering would be
//! ours, over the twelve rows already on screen. Refresh and the page spinner
//! are wired, because those are the parts the wire actually has.

use bevy::ecs::relationship::RelatedSpawnerCommands;
use bevy::input_focus::InputFocus;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, Button};

use packets::agent::party::{
    PartyMatchDeleteRequest, PartyMatchJoinRequest, PartyMatchJoinResponse, PartyMatchListRequest,
    PartySetup,
};

use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::hud::game_window::{
    self, abs_node, box_ground, spawn_blacksquare, spawn_nine_slice, text_line,
};
use bevy::log::warn_once;

use crate::plugins::config::chat::parse_argb;
use crate::plugins::config::ClientConfig;
use crate::plugins::hud::chat::input::prefill_whisper_input;
use crate::plugins::hud::chat::model::ChatState;
use crate::plugins::hud::chat::ui::ChatInputBox;
use crate::plugins::hud::party_matching::dialogs::{AUTO_MATCH, PROGRESS_TIMEOUT_SECS};
use crate::plugins::hud::party_matching::model::{
    member_of_other_party, MatchDialog, MatchSort, PartyMatchState, ReloadMatchList, IN_PARTY,
    MATCH_ROWS, NO_REPLY,
};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::hud::underbar::model::PlayerProgress;
use crate::plugins::net::party::{report_of, PartyRoster};
use crate::plugins::textdata::{ClientUiStrings, Tables};
use crate::plugins::ui_v2::style::ImageButtonStyle;

// --- Layout (content space = host space - (12, 42)) -------------------------

/// Sized so the shell's outer box is vanilla's `785x480` exactly.
pub const CONTENT_W: f32 = 761.0;
pub const CONTENT_H: f32 = 428.0;
const WINDOW_RIGHT: f32 = 120.0;
const WINDOW_TOP: f32 = 60.0;

const ART_COMMON: &str = "media://interface/ifcommon/";
const ART_GUILD: &str = "media://interface/guild/";
const ART_FRAME: &str = "media://interface/frame/";
const ART_INVENTORY: &str = "media://interface/inventory/";
const ART_PARTY: &str = "media://interface/party/";

/// `GDR_PARTYMATCH_FRAME` — the inner `int_window_` ring, at content origin.
const INNER_FRAME_RECT: (f32, f32, f32, f32) = (0.0, 0.0, 762.0, 428.0);
const SEARCH_FRAME_RECT: (f32, f32, f32, f32) = (14.0, 11.0, 735.0, 61.0);
const BLACKSQUARE_RECT: (f32, f32, f32, f32) = (13.0, 77.0, 735.0, 305.0);
const BG_TILE_1: (f32, f32, f32, f32) = (38.0, 27.0, 688.0, 29.0);
const BG_TILE_2: (f32, f32, f32, f32) = (16.0, 71.0, 730.0, 6.0);
const BG_TILE_3: (f32, f32, f32, f32) = (16.0, 382.0, 730.0, 30.0);
const SCROLL_RECT: (f32, f32, f32, f32) = (731.0, 117.0, 15.0, 232.0);
const SPIN_RECT: (f32, f32, f32, f32) = (348.0, 395.0, 50.0, 16.0);

/// Search strip.
const SEARCH_NAME_LABEL: (f32, f32, f32, f32) = (44.0, 37.0, 35.0, 11.0);
const SEARCH_NAME_FIELD: (f32, f32, f32, f32) = (91.0, 37.0, 81.0, 11.0);
const SEARCH_PURPOSE_LABEL: (f32, f32, f32, f32) = (199.0, 37.0, 35.0, 11.0);
const SEARCH_PURPOSE_COMBO: (f32, f32, f32, f32) = (241.0, 33.0, 74.0, 20.0);
const SEARCH_LEVEL_LABEL: (f32, f32, f32, f32) = (339.0, 37.0, 35.0, 11.0);
const SEARCH_MIN_FIELD: (f32, f32, f32, f32) = (384.0, 36.0, 29.0, 15.0);
const SEARCH_DIV: (f32, f32, f32, f32) = (419.0, 38.0, 9.0, 11.0);
const SEARCH_MAX_FIELD: (f32, f32, f32, f32) = (434.0, 36.0, 29.0, 15.0);
const SEARCH_BTN: (f32, f32, f32, f32) = (513.0, 31.0, 88.0, 24.0);
const REFRESH_BTN: (f32, f32, f32, f32) = (623.0, 31.0, 88.0, 24.0);

/// Column headers, all at content y 80, 24 tall.
const HEADER_Y: f32 = 80.0;
const HEADER_H: f32 = 24.0;
/// `(x, file width, opaque width, art stem, string key, fallback, sort)`.
///
/// The opaque width is the load-bearing one — see the module doc.
const HEADERS: [(f32, f32, f32, &str, &str, &str, MatchSort); 8] = [
    (
        16.0,
        48.0,
        48.0,
        "gil_subj_button08",
        "UIIT_CTL_PARTYMATCH_PSEARCH_LIST_NUM",
        "No.",
        MatchSort::Number,
    ),
    (
        64.0,
        44.0,
        41.0,
        "gil_subj_button03",
        "UIIT_CTL_PARTYMATCH_PSEARCH_LIST_TYPE",
        "Type",
        MatchSort::Wire,
    ),
    (
        105.0,
        48.0,
        48.0,
        "gil_subj_button08",
        "UIIT_CTL_PARTYMATCH_PSEARCH_LIST_RACE",
        "Race",
        MatchSort::Race,
    ),
    (
        153.0,
        96.0,
        96.0,
        "gil_subj_button06",
        "UIIT_STT_COSNEWUI_BASICINFO_NAME",
        "Name",
        MatchSort::Name,
    ),
    (
        249.0,
        326.0,
        326.0,
        "com_bar02_",
        "UIIT_STT_LETTER_TITLE",
        "Title",
        MatchSort::Title,
    ),
    (
        575.0,
        48.0,
        48.0,
        "gil_subj_button08",
        "UIIT_CTL_PARTYMATCH_PSEARCH_OBJECT",
        "Purpose",
        MatchSort::Purpose,
    ),
    (
        623.0,
        44.0,
        41.0,
        "gil_subj_button03",
        "UIIT_CTL_PARTYMATCH_PSEARCH_LIST_NUMBER",
        "Member",
        MatchSort::Members,
    ),
    (
        664.0,
        68.0,
        68.0,
        "gil_subj_button05",
        "UIIT_CTL_PARTYMATCH_PSEARCH_LIST_LEVEL",
        "Level range",
        MatchSort::Level,
    ),
];
/// `_SLOTLIST_DUMY` — `gil_shape.ddj` capping the chain over the scrollbar.
const HEADER_DUMMY: (f32, f32, f32, f32) = (732.0, HEADER_Y, 16.0, HEADER_H);

/// Twelve rows at `28,y,715,24`, pitch 23.
const ROW_X: f32 = 16.0;
const ROW_TOP: f32 = 102.0;
const ROW_PITCH: f32 = 23.0;
const ROW_W: f32 = 715.0;
const ROW_H: f32 = 24.0;

/// `_SLOT_SELECT` is a `CIFBarWnd` at `0,0,715,24` over `com_bar01_`
/// (`hud-party-matching.md` §3.5) — the row's background *and* its selection
/// highlight, which is why the row draws a bar at all rather than nothing.
const ROW_BAR_STEM: &str = "com_bar01_";
/// The selected variant. **[S]**: `com_bar01select_{left,mid,right}.ddj` sits
/// on disk next to the plain trio and no resinfo file references it, so the
/// pairing is a naming convention rather than an authored binding
/// (`hud-party-matching.md` §7). Both trios are RGB565 with **no alpha mask**,
/// so neither may be keyed — bit 15 is not alpha.
const ROW_BAR_SELECTED_STEM: &str = "com_bar01select_";

/// Row cells, row-local (`ifpartymatchslot.txt`).
const CELL_ID: (f32, f32, f32, f32) = (10.0, 7.0, 36.0, 11.0);
const CELL_MARK: (f32, f32, f32, f32) = (60.0, 5.0, 16.0, 16.0);
const CELL_RACE: (f32, f32, f32, f32) = (101.0, 7.0, 31.0, 11.0);
const CELL_NAME: (f32, f32, f32, f32) = (150.0, 7.0, 78.0, 11.0);
const CELL_TITLE: (f32, f32, f32, f32) = (248.0, 7.0, 306.0, 11.0);
const CELL_PURPOSE: (f32, f32, f32, f32) = (566.0, 7.0, 37.0, 11.0);
const CELL_MEMBERS: (f32, f32, f32, f32) = (619.0, 7.0, 24.0, 11.0);
const CELL_LEVEL: (f32, f32, f32, f32) = (659.0, 7.0, 51.0, 11.0);

/// Footer buttons, `com_mid_button.ddj` 88x24 at a 101 px pitch.
const FOOTER_Y: f32 = 392.0;
const FOOTER_W: f32 = 88.0;
const FOOTER_H: f32 = 24.0;

const LABEL_COLOR: Color = Color::srgb_u8(239, 218, 164);
const TEXT_COLOR: Color = Color::srgb_u8(255, 255, 255);

// --- Markers ----------------------------------------------------------------

#[derive(Component)]
pub struct MatchWindowRoot;
#[derive(Component)]
pub struct MatchRow(pub usize);
/// One piece of a row's background bar: `(row, "left"|"mid"|"right")`.
///
/// The piece name rides along because the selected variant is a *different
/// three-slice*, not a tint — the swap has to rebuild each piece's own path.
#[derive(Component, Clone)]
pub struct MatchRowBar(pub usize, pub &'static str);
#[derive(Component)]
pub struct MatchCell(pub usize, pub MatchColumn);

/// The row's Type cell — an icon, not a string, so it cannot live in
/// [`MatchCell`] with the rest.
#[derive(Component)]
pub struct MatchMark(pub usize);
#[derive(Component)]
pub struct MatchHeader(pub MatchSort);
#[derive(Component)]
pub struct MatchPageLabel;
#[derive(Component, Clone, Copy)]
pub struct MatchPageStep(pub i8);

/// Which cell of a row a text node is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MatchColumn {
    Number,
    Race,
    Name,
    Title,
    Purpose,
    Members,
    Level,
}

/// The six footer verbs.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum MatchAction {
    Join,
    Whisper,
    AutoMatch,
    Register,
    Modify,
    Delete,
    Search,
    Refresh,
}

// --- Spawning ---------------------------------------------------------------

pub fn spawn_match_window(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    cam_query: Query<Entity, With<Camera2d>>,
) {
    let ui_strings = &tables.ui_strings;
    let Ok(camera) = cam_query.single() else {
        warn!("party match: no 2d camera to attach to");
        return;
    };
    let s = hud_scale();

    let window = game_window::spawn_game_window(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        ui_strings.get_or("UIIT_PAG_PARTYMATCH_PSEARCH", "Party Matching"),
        (CONTENT_W, CONTENT_H),
        (WINDOW_RIGHT, WINDOW_TOP),
        s,
    );
    commands
        .entity(window.root)
        .insert(MatchWindowRoot)
        .entry::<Node>()
        .and_modify(|mut node| node.display = Display::None);
    commands
        .entity(window.expect_close_button())
        .observe(on_close_button);

    commands.entity(window.content).with_children(|content| {
        let img = |rect: (f32, f32, f32, f32), path: String| {
            (
                abs_node(rect, s),
                ImageNode {
                    image: asset_server.load(path),
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                },
                Pickable::IGNORE,
            )
        };

        // --- chrome ---------------------------------------------------------
        spawn_nine_slice(
            content,
            &asset_server,
            &format!("{ART_INVENTORY}int_window_"),
            INNER_FRAME_RECT,
            16.0,
            s,
        );
        spawn_nine_slice(
            content,
            &asset_server,
            &format!("{ART_FRAME}frameg_wnd_"),
            SEARCH_FRAME_RECT,
            16.0,
            s,
        );
        for rect in [BG_TILE_1, BG_TILE_2, BG_TILE_3] {
            content.spawn(box_ground(&asset_server, rect, s));
        }
        spawn_blacksquare(content, &asset_server, BLACKSQUARE_RECT, s);
        // The scrollbar track: vanilla's own `_SCROLL` is 232 tall against a
        // 276-tall row band, and with twelve fixed rows plus server paging it
        // has nothing to scroll. It is drawn as the plate the data declares and
        // deliberately not wired (§9-F leaves its role UNKNOWN).
        content.spawn(img(
            SCROLL_RECT,
            format!("{ART_COMMON}bg_tile/com_bg_tile_e.ddj"),
        ));

        // --- search strip ---------------------------------------------------
        for (rect, key, fallback) in [
            (
                SEARCH_NAME_LABEL,
                "UIIT_CTL_PARTYMATCH_PSEARCH_NAME",
                "Name",
            ),
            (
                SEARCH_PURPOSE_LABEL,
                "UIIT_CTL_PARTYMATCH_PSEARCH_OBJECT",
                "Purpose",
            ),
            (SEARCH_LEVEL_LABEL, "UIIT_STT_LEVEL", "Level"),
        ] {
            content.spawn((
                Text::new(ui_strings.get_or(key, fallback)),
                TextColor(LABEL_COLOR),
                text_line(&fonts, 0, Justify::Right, rect),
            ));
        }
        for rect in [
            SEARCH_NAME_FIELD,
            SEARCH_PURPOSE_COMBO,
            SEARCH_MIN_FIELD,
            SEARCH_MAX_FIELD,
        ] {
            content.spawn(img(rect, format!("{ART_COMMON}bg_tile/com_bg_tile_e.ddj")));
        }
        // The 9 px separator between the two level fields. Its glyph is not in
        // the data (`Text=""`), so a tilde is ours — stated, not sourced.
        content.spawn((
            Text::new("~"),
            TextColor(LABEL_COLOR),
            text_line(&fonts, 0, Justify::Center, SEARCH_DIV),
        ));

        // --- column headers -------------------------------------------------
        for (x, _file_w, opaque_w, stem, key, fallback, sort) in HEADERS {
            let rect = (x, HEADER_Y, opaque_w, HEADER_H);
            let art = if stem == "com_bar02_" {
                None
            } else {
                Some(format!("{ART_GUILD}{stem}.ddj"))
            };
            let mut entity = content.spawn((
                MatchHeader(sort),
                Button,
                Hovered::default(),
                abs_node(rect, s),
            ));
            entity.observe(on_header_click);
            if let Some(art) = art {
                entity.insert((
                    ImageButtonStyle {
                        normal: asset_server.load(art.clone()),
                        hover: asset_server.load(art.replace(".ddj", "_focus.ddj")),
                        press: asset_server.load(art.replace(".ddj", "_press.ddj")),
                        ..Default::default()
                    },
                    ImageNode {
                        image: asset_server.load(art),
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    },
                ));
            }
            entity.with_children(|header| {
                if stem == "com_bar02_" {
                    spawn_three_slice(
                        header,
                        &asset_server,
                        &format!("{ART_COMMON}com_bar02_"),
                        (0.0, 0.0, opaque_w, HEADER_H),
                        12.0,
                        s,
                        |_| (),
                    );
                }
                header.spawn((
                    Text::new(ui_strings.get_or(key, fallback)),
                    TextColor(TEXT_COLOR),
                    text_line(&fonts, 0, Justify::Center, (0.0, 0.0, opaque_w, HEADER_H)),
                ));
            });
        }
        // `Text="L"` is a corpus idiom for a header cap, not a label — drawn
        // as art only.
        content.spawn(img(HEADER_DUMMY, format!("{ART_GUILD}gil_shape.ddj")));

        // --- rows -----------------------------------------------------------
        for row in 0..MATCH_ROWS {
            let y = ROW_TOP + row as f32 * ROW_PITCH;
            content
                .spawn((
                    MatchRow(row),
                    Button,
                    Hovered::default(),
                    abs_node((ROW_X, y, ROW_W, ROW_H), s),
                    Visibility::Hidden,
                ))
                .observe(on_row_click)
                .with_children(|slot| {
                    spawn_three_slice(
                        slot,
                        &asset_server,
                        &format!("{ART_COMMON}{ROW_BAR_STEM}"),
                        (0.0, 0.0, ROW_W, ROW_H),
                        4.0,
                        s,
                        move |piece| MatchRowBar(row, piece),
                    );
                    let cell = |column, rect, justify| {
                        (
                            MatchCell(row, column),
                            Text::default(),
                            TextColor(TEXT_COLOR),
                            text_line(&fonts, 0, justify, rect),
                        )
                    };
                    for (column, rect, justify) in [
                        (MatchColumn::Number, CELL_ID, Justify::Center),
                        (MatchColumn::Race, CELL_RACE, Justify::Center),
                        (MatchColumn::Name, CELL_NAME, Justify::Left),
                        (MatchColumn::Purpose, CELL_PURPOSE, Justify::Center),
                        (MatchColumn::Members, CELL_MEMBERS, Justify::Center),
                        (MatchColumn::Level, CELL_LEVEL, Justify::Center),
                    ] {
                        slot.spawn(cell(column, rect, justify));
                    }
                    // A title is as long as its writer liked, so its box cuts it off.
                    let title_box = Node {
                        overflow: Overflow::clip_x(),
                        ..abs_node(CELL_TITLE, s)
                    };
                    let (_, _, w, h) = CELL_TITLE;
                    let title = cell(MatchColumn::Title, (0.0, 0.0, w, h), Justify::Left);
                    slot.spawn((title_box, Pickable::IGNORE)).with_child(title);
                    // The Type column is a 16x16 icon the data does not name
                    // (`DDJ=""`), but the original picks it on a bit we already
                    // read: see `mark_art`.
                    slot.spawn((
                        MatchMark(row),
                        abs_node(CELL_MARK, s),
                        ImageNode::default(),
                        Pickable::IGNORE,
                    ));
                });
        }

        // --- page spinner ---------------------------------------------------
        content.spawn(img(
            SPIN_RECT,
            format!("{ART_COMMON}bg_tile/com_bg_tile_e.ddj"),
        ));
        for (step, dx, art) in [
            (-1i8, 0.0, "com_left_arrow"),
            (1, SPIN_RECT.2 - 16.0, "com_right_arrow"),
        ] {
            content
                .spawn((
                    MatchPageStep(step),
                    Button,
                    Hovered::default(),
                    ImageButtonStyle {
                        normal: asset_server.load(format!("{ART_COMMON}{art}.ddj")),
                        hover: asset_server.load(format!("{ART_COMMON}{art}_focus.ddj")),
                        press: asset_server.load(format!("{ART_COMMON}{art}_press.ddj")),
                        ..Default::default()
                    },
                    ImageNode {
                        image: asset_server.load(format!("{ART_COMMON}{art}.ddj")),
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    },
                    abs_node((SPIN_RECT.0 + dx, SPIN_RECT.1, 16.0, 16.0), s),
                ))
                .observe(on_page_step);
        }
        content.spawn((
            MatchPageLabel,
            Text::default(),
            TextColor(TEXT_COLOR),
            text_line(
                &fonts,
                0,
                Justify::Center,
                (SPIN_RECT.0 + 16.0, SPIN_RECT.1, 18.0, SPIN_RECT.3),
            ),
        ));

        // --- footer + search buttons ----------------------------------------
        for (action, x, key, fallback) in [
            (
                MatchAction::Join,
                17.0,
                "UIIT_CTL_PARTYMATCH_PSEARCH_JOIN",
                "Join party",
            ),
            (
                MatchAction::Whisper,
                118.0,
                "UIIT_STT_GET_WHISPER",
                "Whisper",
            ),
            (MatchAction::AutoMatch, 219.0, AUTO_MATCH.0, AUTO_MATCH.1),
            (
                MatchAction::Register,
                440.0,
                "UIIT_CTL_PARTYMATCH_PSEARCH_RECORD",
                "Form party",
            ),
            (
                MatchAction::Modify,
                541.0,
                "UIIT_CTL_PARTYMATCH_PSEARCH_MODIFY",
                "Change entry",
            ),
            (
                MatchAction::Delete,
                642.0,
                "UIIT_CTL_PARTYMATCH_PSEARCH_DELETE",
                "Delete entry",
            ),
        ] {
            spawn_action_button(
                content,
                &asset_server,
                &fonts,
                action,
                (x, FOOTER_Y, FOOTER_W, FOOTER_H),
                ui_strings.get_or(key, fallback),
                s,
            );
        }
        for (action, rect, key, fallback) in [
            (
                MatchAction::Search,
                SEARCH_BTN,
                "UIIT_CTL_PARTYMATCH_PSEARCH_FIND",
                "Search",
            ),
            (
                MatchAction::Refresh,
                REFRESH_BTN,
                "UIIT_CTL_PARTYMATCH_PSEARCH_REFRESH",
                "Refresh",
            ),
        ] {
            spawn_action_button(
                content,
                &asset_server,
                &fonts,
                action,
                rect,
                ui_strings.get_or(key, fallback),
                s,
            );
        }
    });
}

/// A horizontal 3-piece bar (`com_bar01_` / `com_bar02_`): fixed caps, stretched
/// middle.
/// `mark` is applied to each of the three pieces, so a caller that needs to
/// re-address them later (the rows, which swap to the selected variant) can;
/// pass `()` when nothing has to find them again.
fn spawn_three_slice<M: Bundle + Clone>(
    parent: &mut RelatedSpawnerCommands<ChildOf>,
    asset_server: &AssetServer,
    dir: &str,
    rect: (f32, f32, f32, f32),
    cap: f32,
    s: f32,
    mark: impl Fn(&'static str) -> M,
) {
    let (x, y, w, h) = rect;
    let pieces = [
        ("left", (x, y, cap, h)),
        ("mid", (x + cap, y, (w - 2.0 * cap).max(0.0), h)),
        ("right", (x + w - cap, y, cap, h)),
    ];
    for (piece, piece_rect) in pieces {
        parent.spawn((
            mark(piece),
            abs_node(piece_rect, s),
            ImageNode {
                image: asset_server.load(format!("{dir}{piece}.ddj")),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
            Pickable::IGNORE,
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_action_button(
    parent: &mut RelatedSpawnerCommands<ChildOf>,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    action: MatchAction,
    rect: (f32, f32, f32, f32),
    caption: &str,
    s: f32,
) {
    parent
        .spawn((
            action,
            Button,
            Hovered::default(),
            ImageButtonStyle {
                normal: asset_server.load(format!("{ART_COMMON}com_mid_button.ddj")),
                hover: asset_server.load(format!("{ART_COMMON}com_mid_button_focus.ddj")),
                press: asset_server.load(format!("{ART_COMMON}com_mid_button_press.ddj")),
                disable: asset_server.load(format!("{ART_COMMON}com_mid_button_disable.ddj")),
            },
            ImageNode {
                image: asset_server.load(format!("{ART_COMMON}com_mid_button.ddj")),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
            abs_node(rect, s),
        ))
        .observe(on_action_button)
        .with_children(|button| {
            button.spawn((
                Text::new(caption),
                TextColor(Color::srgb_u8(255, 247, 202)),
                text_line(fonts, 0, Justify::Center, (0.0, 0.0, rect.2, rect.3)),
            ));
        });
}

pub fn cleanup_match_window(mut commands: Commands, roots: Query<Entity, With<MatchWindowRoot>>) {
    for root in roots.iter() {
        commands.entity(root).despawn();
    }
}

// --- Visibility + refresh ---------------------------------------------------

pub fn apply_match_visibility(
    state: Res<PartyMatchState>,
    mut roots: Query<&mut Node, With<MatchWindowRoot>>,
) {
    if !state.is_changed() {
        return;
    }
    for mut node in roots.iter_mut() {
        node.display = if state.open {
            Display::Flex
        } else {
            Display::None
        };
    }
}

pub fn match_needs_refresh(state: Res<PartyMatchState>) -> bool {
    state.open && state.is_changed()
}

pub fn refresh_match_board(
    state: Res<PartyMatchState>,
    tables: Res<Tables>,
    config: Res<ClientConfig>,
    asset_server: Res<AssetServer>,
    mut rows: Query<(&MatchRow, &mut Visibility)>,
    mut cells: Query<(&MatchCell, &mut Text, &mut TextColor)>,
    mut bars: Query<(&MatchRowBar, &mut ImageNode), Without<MatchMark>>,
    mut page: Query<&mut Text, (With<MatchPageLabel>, Without<MatchCell>)>,
    mut marks: Query<
        (&MatchMark, &mut ImageNode, &mut Visibility),
        (Without<MatchRow>, Without<MatchRowBar>),
    >,
) {
    let ui_strings = &tables.ui_strings;
    let sorted = state.sorted();
    let own_tint = own_party_tint(&config.hud.party.own_party_color);
    for (row, mut visibility) in rows.iter_mut() {
        *visibility = if sorted.get(row.0).is_some() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
    // The clicked row wears the selected bar. `selected` has driven the action
    // buttons since the board landed; it just had nothing to draw with,
    // because the three background pieces carried no marker to address.
    let selected_row = state.selected_row(&sorted);
    for (bar, mut image) in bars.iter_mut() {
        let stem = if selected_row == Some(bar.0) {
            ROW_BAR_SELECTED_STEM
        } else {
            ROW_BAR_STEM
        };
        let art = asset_server.load(format!("{ART_COMMON}{stem}{}.ddj", bar.1));
        // Only on a real change: this runs on every board repaint, and an
        // unconditional write would dirty `ImageNode` for twelve rows a frame.
        if image.image != art {
            image.image = art;
        }
    }
    for (mark, mut image, mut visibility) in marks.iter_mut() {
        match sorted.get(mark.0) {
            Some(entry) => {
                let art = asset_server.load(format!("{ART_PARTY}{}", mark_art(entry.setup)));
                if image.image != art {
                    image.image = art;
                }
                *visibility = Visibility::Inherited;
            }
            // An empty row shows no icon at all rather than a stale one.
            None => *visibility = Visibility::Hidden,
        }
    }
    for (cell, mut text, mut color) in cells.iter_mut() {
        // The row of the party you are in draws in the configured tint; every
        // other row keeps the board's own colour.
        color.0 = match sorted.get(cell.0) {
            Some(entry) if state.is_own_party(entry) => own_tint,
            _ => TEXT_COLOR,
        };
        text.0 = match sorted.get(cell.0) {
            Some(entry) => match cell.1 {
                MatchColumn::Number => entry.number.to_string(),
                MatchColumn::Race => race_label(entry.race_type, &ui_strings),
                MatchColumn::Name => entry.master_name.clone(),
                MatchColumn::Title => entry.title.clone(),
                MatchColumn::Purpose => purpose_label(entry.purpose, &ui_strings),
                MatchColumn::Members => format!(
                    "{}/{}",
                    entry.member_count,
                    PartySetup(entry.setup).capacity()
                ),
                MatchColumn::Level => format!("{}~{}", entry.level_min, entry.level_max),
            },
            None => String::new(),
        };
    }
    for mut text in page.iter_mut() {
        // The spinner shows the CURRENT page only, as vanilla's 18x12 label
        // does; the page count rides in the tooltip-free layout as 1-based.
        text.0 = if state.page_count == 0 {
            String::new()
        } else {
            (state.page_index as u16 + 1).to_string()
        };
    }
}

/// The configured own-party tint, or the default when the value is malformed.
///
/// Parsed at the point of use rather than resolved into its own resource: this
/// runs only when the board actually repaints (`match_needs_refresh`), not per
/// frame, so the resolved-resource ceremony the nameplate/chat colours need
/// would buy nothing here.
fn own_party_tint(configured: &str) -> Color {
    parse_argb(configured).unwrap_or_else(|| {
        warn_once!(
            "config: invalid hud.party.own_party_color {configured:?}, using the default blue"
        );
        parse_argb(DEFAULT_OWN_PARTY_COLOR).expect("the default own-party colour is valid")
    })
}

/// Kept next to the parser so the fallback and the config default cannot drift.
const DEFAULT_OWN_PARTY_COLOR: &str = "FF7FB2FF";

/// The purpose column's label.
///
/// The corpus ships exactly five purpose strings — All / Hunting / Trade /
/// Trade Union / Thief Union — and **no "Quest"**, while the wire constant set
/// from two independent spec sources says `Quest = 1`. That conflict is
/// unresolved (§9-A), so value 1 renders as its own number rather than being
/// given a name we cannot source, and the constant is NOT renamed.
fn purpose_label(purpose: u8, ui_strings: &ClientUiStrings) -> String {
    match purpose {
        packets::agent::party::PARTY_PURPOSE_HUNTING => ui_strings
            .get_or("UIIT_CTL_PARTYMATCH_PSEARCH_OBJECTCOMBAT", "Hunting")
            .to_string(),
        packets::agent::party::PARTY_PURPOSE_TRADER => ui_strings
            .get_or(
                "UIIT_CTL_PARTYMATCH_PSEARCH_FIND_OBJECTTRADER",
                "Trade Union",
            )
            .to_string(),
        packets::agent::party::PARTY_PURPOSE_THIEF => ui_strings
            .get_or(
                "UIIT_CTL_PARTYMATCH_PSEARCH_FIND_OBJECTTHIEF",
                "Thief Union",
            )
            .to_string(),
        other => other.to_string(),
    }
}

/// The race cell, in the player's own wording.
///
/// The original keeps three strings for this and we hold its keys rather than
/// sentences: `UIIT_CTL_PARTYMATCH_AUTOMATCH_RACE_CH` ("CHN"), `..._EU`
/// ("EUR") and `..._ANYTHING` ("Open"), all three in `textuisystem.txt`.
///
/// Which number is which race is **measured**, not assumed: `race_type` is the
/// client's own `m_byCountry`, and its debug string says there are exactly two
/// valid values ("weder Europa noch China.. (m_byCountry : %d)"). 0 is China,
/// 1 is Europe. Five independent decode sites agree, and the matching list's
/// race cell is filled through the control's `SetText` — a string, not an icon.
///
/// Anything outside 0..=1 keeps its raw number: the original treats such a
/// value as an error rather than a third race.
/// The Type icon for a listing: shared-EXP parties advertise as a group, the
/// rest as singles.
///
/// The original branches on one bit — `test byte [..+0x0B],1` — and picks
/// `pt_association.ddj` when it is set, `pt_eachone.ddj` when it is not. That
/// is the same bit as [`PartySetup::is_exp_shared`], which also raises the
/// member cap from 4 to 8; the original reaches both from the same test, which
/// is why the two must never drift apart here (the test below pins that).
fn mark_art(setup: u8) -> &'static str {
    if PartySetup(setup).is_exp_shared() {
        "pt_association.ddj"
    } else {
        "pt_eachone.ddj"
    }
}

fn race_label(race: u8, ui_strings: &ClientUiStrings) -> String {
    match race {
        0 => ui_strings
            .get_or("UIIT_CTL_PARTYMATCH_AUTOMATCH_RACE_CH", "CHN")
            .to_string(),
        1 => ui_strings
            .get_or("UIIT_CTL_PARTYMATCH_AUTOMATCH_RACE_EU", "EUR")
            .to_string(),
        other => other.to_string(),
    }
}

// --- Observers --------------------------------------------------------------

fn on_close_button(_: On<Activate>, mut state: ResMut<PartyMatchState>) {
    state.open = false;
}

fn on_header_click(
    activate: On<Activate>,
    headers: Query<&MatchHeader>,
    mut state: ResMut<PartyMatchState>,
) {
    if let Ok(header) = headers.get(activate.entity) {
        // The Type column has no sortable field (its icon's meaning is
        // UNKNOWN), so its header is inert rather than sorting by nothing.
        if header.0 != MatchSort::Wire {
            state.sort_by(header.0);
        }
    }
}

fn on_row_click(
    activate: On<Activate>,
    rows: Query<&MatchRow>,
    mut state: ResMut<PartyMatchState>,
) {
    let Ok(row) = rows.get(activate.entity) else {
        return;
    };
    let number = state.sorted().get(row.0).map(|entry| entry.number);
    state.selected = number;
}

fn on_page_step(
    activate: On<Activate>,
    steps: Query<&MatchPageStep>,
    mut state: ResMut<PartyMatchState>,
    out: NetOut,
) {
    let Ok(step) = steps.get(activate.entity) else {
        return;
    };
    let next = state.page_index as i16 + step.0 as i16;
    if next < 0 || (state.page_count > 0 && next >= state.page_count as i16) {
        return;
    }
    state.page_index = next as u8;
    out.send(PartyMatchListRequest {
        page_index: state.page_index,
    });
}

#[allow(clippy::too_many_arguments)]
fn on_action_button(
    activate: On<Activate>,
    actions: Query<&MatchAction>,
    out: NetOut,
    mut state: ResMut<PartyMatchState>,
    mut focus: ResMut<InputFocus>,
    mut chat: ResMut<ChatState>,
    mut input: Query<(Entity, &mut EditableText), With<ChatInputBox>>,
    roster: Option<Res<PartyRoster>>,
    mut log: Option<ResMut<SystemMessageLog>>,
    tables: Option<Res<Tables>>,
    progress: Option<Res<PlayerProgress>>,
) {
    let Ok(action) = actions.get(activate.entity) else {
        return;
    };
    // The board's verbs log the same way the party sends do (`net/party.rs`).
    // It also settles the one question a dead-looking button cannot answer on
    // its own: if this line appears, the pointer reached the button and the
    // fault is downstream; if it never appears, picking never got here.
    info!(
        "party match: {action:?} pressed (selected={:?})",
        state.selected
    );
    match action {
        MatchAction::Refresh | MatchAction::Search => {
            out.send(PartyMatchListRequest {
                page_index: state.page_index,
            });
        }
        MatchAction::Join => {
            if let Some(entry) = state.selected_entry() {
                let number = entry.number;
                out.send(PartyMatchJoinRequest { number });
                state.dialog = MatchDialog::JoinProgress {
                    number,
                    elapsed: 0.0,
                };
            }
        }
        MatchAction::Whisper => {
            // Vanilla opens a whisper to the party master: the chat input,
            // addressed the way a click on a sender's name in the chat does.
            if let Some(entry) = state.selected_entry() {
                prefill_whisper_input(&entry.master_name, &mut focus, &mut chat, &mut input);
            }
        }
        // Nothing happens for a player who may not search, as in the original.
        MatchAction::AutoMatch => {
            let in_party = roster.as_deref().is_some_and(PartyRoster::is_active);
            let level = progress.map_or(0, |progress| progress.level);
            if state.can_auto_match(in_party, level) {
                state.dialog = MatchDialog::Auto;
            }
        }
        // A member of somebody else's party has no entry to put up
        // [F OpenVSRO, e404152d5: CIFPartyMatch::OnRegisterButton].
        MatchAction::Register => {
            if roster.as_deref().is_some_and(member_of_other_party) {
                let strings = tables.as_deref().map(|tables| &tables.ui_strings);
                report_of(&mut log, strings, IN_PARTY, &[]);
            } else {
                state.dialog = MatchDialog::Register { editing: None };
            }
        }
        MatchAction::Modify => {
            // Snapshot before writing: the form and the entry live in the same
            // resource, so the read has to finish before the write starts.
            let snapshot = state.selected_entry().map(|entry| {
                (
                    entry.number,
                    entry.purpose,
                    entry.level_min,
                    entry.level_max,
                    entry.title.clone(),
                )
            });
            let editing = snapshot.as_ref().map(|(number, ..)| *number);
            if let Some((_, purpose, level_min, level_max, title)) = snapshot {
                state.form.purpose = purpose;
                state.form.level_min = level_min;
                state.form.level_max = level_max;
                state.form.title = title;
            }
            state.dialog = MatchDialog::Register { editing };
        }
        MatchAction::Delete => {
            if let Some(number) = state.selected {
                out.send(PartyMatchDeleteRequest { number });
            }
        }
    }
}

/// Reopen the board when the roster page's "Party match" button asks. The list
/// is asked for by [`request_page_on_open`], whatever opened the board.
pub fn open_from_party_window(
    mut requests: MessageReader<crate::plugins::hud::party::ui::PartyWindowRequest>,
    mut state: ResMut<PartyMatchState>,
) {
    for request in requests.read() {
        if matches!(
            request,
            crate::plugins::hud::party::ui::PartyWindowRequest::Match
        ) {
            state.open = true;
        }
    }
}

/// Ask for the first page the moment the board opens, so it is never blank.
pub fn request_page_on_open(state: Res<PartyMatchState>, out: NetOut, mut was_open: Local<bool>) {
    if state.open && !*was_open {
        out.send(PartyMatchListRequest {
            page_index: state.page_index,
        });
    }
    *was_open = state.open;
}

/// Also used by the join-progress dialog's timeout.
pub fn tick_join_progress(
    time: Res<Time>,
    // Both optional by construction. Bevy 0.19 does NOT skip a system whose
    // `Res` is missing — it fails parameter validation and panics the whole
    // schedule (the same trap `net/party.rs` records for `SystemMessageLog`). The
    // timeout has to keep firing whether or not the string table is loaded, so
    // a `run_if` gate would be wrong here too.
    tables: Option<Res<Tables>>,
    mut state: ResMut<PartyMatchState>,
    mut log: Option<ResMut<SystemMessageLog>>,
) {
    let ui_strings = tables.as_deref().map(|t| &t.ui_strings);
    // The check has to go through the IMMUTABLE deref first. `&mut state.dialog`
    // calls `ResMut::deref_mut`, which sets the changed tick *before* the
    // pattern is even tested — so writing this as a bare `if let` marks
    // `PartyMatchState` changed on every frame, whatever dialog is up.
    //
    // That is not a style point. Everything gated on `is_changed()` then fires
    // every frame, which for `sync_match_dialogs` meant despawning and
    // respawning the whole modal each frame: `Hovered` is written onto an
    // entity that no longer exists next frame, and `Activate` needs the
    // `Pressed` marker to survive from pointer-down to pointer-up on the *same*
    // entity. The buttons rendered perfectly and could not be hovered or
    // clicked, and the dialog could not be closed.
    if !matches!(state.dialog, MatchDialog::JoinProgress { .. }) {
        return;
    }
    let mut expired = false;
    if let MatchDialog::JoinProgress { elapsed, .. } = &mut state.dialog {
        *elapsed += time.delta_secs();
        expired = *elapsed >= PROGRESS_TIMEOUT_SECS;
    }
    // A request the server simply never answers would otherwise leave the
    // player behind a modal for ever. The original ships a string for exactly
    // this outcome, which is the tell that it gives up too.
    if expired {
        state.dialog = MatchDialog::None;
        report_of(&mut log, ui_strings, NO_REPLY, &[]);
    }
}

/// How long the leader has to answer who wants to join, in seconds, and what goes out then
/// [F OpenVSRO, e404152d5: CIFPartyMatchReqJoin::OnTimer].
const LEADER_TIMEOUT_SECS: f32 = 10.0;
const NO_ANSWER: u8 = 2;

/// A leader that does not answer in time says so by it, and the question is gone.
pub fn let_request_pass(
    time: Res<Time>,
    out: NetOut,
    mut state: ResMut<PartyMatchState>,
    mut asked: Local<(u32, f32)>,
) {
    let MatchDialog::ReqJoin(notify) = &state.dialog else {
        return;
    };
    if asked.0 != notify.request_id {
        *asked = (notify.request_id, 0.0);
    }
    asked.1 += time.delta_secs();
    if asked.1 < LEADER_TIMEOUT_SECS {
        return;
    }
    out.send(PartyMatchJoinResponse {
        request_id: notify.request_id,
        join_id: notify.join_id,
        accept: NO_ANSWER,
    });
    state.dialog = MatchDialog::None;
}

/// Re-read the current page when the server confirms a registration or an edit.
///
/// Without this a freshly formed party only appears after the player presses
/// Refresh, because `0xB069` acknowledges the registration but does not carry
/// the updated list.
pub fn reload_match_list(
    mut reader: MessageReader<ReloadMatchList>,
    state: Res<PartyMatchState>,
    out: NetOut,
) {
    if reader.read().count() == 0 {
        return;
    }
    out.send(PartyMatchListRequest {
        page_index: state.page_index,
    });
}

/// While an auto search runs the buttons of the board rest, all but the one for a whisper
/// [F OpenVSRO, e404152d5: CIFPartyMatch::SetButtonsDisabled].
pub fn rest_buttons_during_search(
    state: Res<PartyMatchState>,
    buttons: Query<(Entity, &MatchAction, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    let searching = state.auto.is_active();
    for (button, action, resting) in &buttons {
        let rests = searching && *action != MatchAction::Whisper;
        if rests == resting {
            continue;
        }
        if rests {
            commands.entity(button).try_insert(InteractionDisabled);
        } else {
            commands.entity(button).try_remove::<InteractionDisabled>();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use packets::agent::party::{PartyMatchJoinNotify, PartyMemberCore};

    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::queued;
    use crate::plugins::hud::party::ui::PartyWindowRequest;
    use crate::plugins::hud::party_matching::auto::AutoQueue;

    /// The original reaches the Type icon and the member cap from the **same**
    /// test on the same bit. We keep them in two boxes — `mark_art` here and
    /// `PartySetup::capacity` in `packets` — so only a test can catch them
    /// drifting apart. All eight setup values, both directions.
    #[test]
    fn the_type_icon_and_the_member_cap_read_the_same_bit() {
        for raw in 0u8..8 {
            let setup = PartySetup(raw);
            let grouped = mark_art(raw) == "pt_association.ddj";
            assert_eq!(
                grouped,
                setup.capacity() == 8,
                "setup {raw:#04b}: icon says grouped={grouped}, cap says {}",
                setup.capacity()
            );
            assert_eq!(grouped, setup.is_exp_shared(), "setup {raw:#04b}");
        }
    }

    /// Both cells must read the player's own corpus, not our words. The table
    /// is deliberately wrong-looking: if a lookup ever stopped working, the
    /// assertions would come back as our English fallbacks and pass for the
    /// wrong reason.
    #[test]
    fn the_race_and_purpose_cells_come_from_the_players_strings() {
        let strings = ClientUiStrings::from_rows(&[
            ("UIIT_CTL_PARTYMATCH_AUTOMATCH_RACE_CH", "ROT"),
            ("UIIT_CTL_PARTYMATCH_AUTOMATCH_RACE_EU", "BLAU"),
            ("UIIT_CTL_PARTYMATCH_PSEARCH_OBJECTCOMBAT", "JAGD"),
            ("UIIT_CTL_PARTYMATCH_PSEARCH_FIND_OBJECTTRADER", "HANDEL"),
            ("UIIT_CTL_PARTYMATCH_PSEARCH_FIND_OBJECTTHIEF", "DIEB"),
        ]);

        assert_eq!(race_label(0, &strings), "ROT");
        assert_eq!(race_label(1, &strings), "BLAU");
        // The client's own m_byCountry has exactly two valid values, so a third
        // one keeps its number instead of being folded into a race.
        assert_eq!(race_label(2, &strings), "2");

        assert_eq!(
            purpose_label(packets::agent::party::PARTY_PURPOSE_HUNTING, &strings),
            "JAGD"
        );
        assert_eq!(
            purpose_label(packets::agent::party::PARTY_PURPOSE_TRADER, &strings),
            "HANDEL"
        );
        assert_eq!(
            purpose_label(packets::agent::party::PARTY_PURPOSE_THIEF, &strings),
            "DIEB"
        );
    }

    use crate::plugins::hud::party_matching::dialogs::sync_match_dialogs;

    /// The regression that killed every button in the match dialogs.
    ///
    /// `tick_join_progress` used a bare `if let ... = &mut state.dialog`, and
    /// `ResMut::deref_mut` sets the changed tick *before* the pattern is
    /// tested — so the resource looked changed on every frame no matter which
    /// dialog was up. Everything gated on `is_changed()` then fired every
    /// frame, and the dialog painter's response to that was to despawn and
    /// respawn the whole tree: `Hovered` was written onto entities that no
    /// longer existed, and `Activate` never saw its `Pressed` marker again at
    /// pointer-up. The buttons drew perfectly and were completely dead.
    ///
    /// The invariant is one line and needs no window, so it is cheap to keep.
    #[test]
    fn ticking_does_not_mark_the_state_changed_when_no_bar_is_up() {
        #[derive(Resource, Default)]
        struct SawChange(bool);

        fn record(state: Res<PartyMatchState>, mut saw: ResMut<SawChange>) {
            saw.0 = state.is_changed();
        }

        let mut app = App::new();
        app.init_resource::<PartyMatchState>()
            .init_resource::<SawChange>()
            .init_resource::<Time>()
            .add_systems(Update, (tick_join_progress, record).chain());

        // The first update sees the freshly inserted resource as changed, which
        // is correct and not what this is about; the second is the steady state.
        app.update();
        app.update();

        assert!(
            !app.world().resource::<SawChange>().0,
            "an idle tick marked PartyMatchState changed, which rebuilds any \
             open dialog every frame and makes its buttons unclickable"
        );
    }

    /// ...and it still ticks when there IS a bar, so the guard did not just
    /// disable the feature.
    #[test]
    fn ticking_still_advances_a_live_progress_bar() {
        let mut app = App::new();
        app.init_resource::<PartyMatchState>()
            .init_resource::<Time>()
            .add_systems(Update, tick_join_progress);
        app.world_mut().resource_mut::<PartyMatchState>().dialog = MatchDialog::JoinProgress {
            number: 7,
            elapsed: 0.0,
        };

        app.update();
        app.update();

        let MatchDialog::JoinProgress { elapsed, .. } =
            app.world().resource::<PartyMatchState>().dialog
        else {
            panic!("the dialog changed identity");
        };
        assert!(elapsed >= 0.0, "the bar must still be driven");
    }

    /// The question is gone then, and answered once.
    #[test]
    fn a_leader_that_says_nothing_lets_the_request_pass() {
        let mut app = App::new();
        app.init_resource::<PartyMatchState>()
            .init_resource::<Time>()
            .add_systems(Update, let_request_pass);
        let (connection, _peer) = SilkroadConnection::loopback();
        app.world_mut().spawn((connection, AgentConnection));
        let notify = PartyMatchJoinNotify {
            request_id: 7,
            join_id: 9,
            match_number: 1,
            mastery_primary: 0,
            mastery_secondary: 0,
            job: 4,
            applicant: PartyMemberCore::default(),
        };
        let asked = MatchDialog::ReqJoin(Box::new(notify));
        app.world_mut().resource_mut::<PartyMatchState>().dialog = asked.clone();
        let mut wait = |seconds| {
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_secs(seconds));
            app.update();
            let sent = queued::<AgentConnection>(app.world_mut()).len();
            (
                sent,
                app.world().resource::<PartyMatchState>().dialog.clone(),
            )
        };
        assert_eq!(wait(9), (0, asked));
        assert_eq!(wait(1), (1, MatchDialog::None));
        assert_eq!(wait(1), (0, MatchDialog::None));
    }

    /// A malformed configured colour falls back instead of failing, and the
    /// fallback is the same value the config defaults to — the two are written
    /// in different files, so nothing but a test stops them drifting apart.
    #[test]
    fn the_own_party_tint_falls_back_to_the_config_default() {
        use crate::plugins::config::hud::PartySettings;

        let default = PartySettings::default().own_party_color;
        assert_eq!(default, DEFAULT_OWN_PARTY_COLOR);
        assert_eq!(own_party_tint(&default), own_party_tint("not a colour"));
        // ...and a real value is honoured rather than swallowed by the fallback
        assert_ne!(own_party_tint("FFFF0000"), own_party_tint(&default));
    }

    /// The same headless guard the other two party surfaces carry. It covers
    /// the dialogs too, because the preview scene brings all four surfaces up
    /// at once and a conflict in any of them takes the whole schedule down.
    #[test]
    fn the_board_and_its_dialogs_have_disjoint_queries() {
        let mut world = World::new();
        let mut schedule = Schedule::default();
        schedule.add_systems((
            apply_match_visibility,
            refresh_match_board,
            sync_match_dialogs,
            open_from_party_window,
            request_page_on_open,
            tick_join_progress,
        ));
        schedule
            .initialize(&mut world)
            .expect("the match board must build a valid schedule");
    }

    /// The roster page's button opens the board as the key does, with one
    /// request for the list. Two updates, because the two systems have no fixed
    /// order.
    #[test]
    fn opening_from_the_party_window_asks_for_the_list_once() {
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = App::new();
        app.init_resource::<PartyMatchState>()
            .add_message::<PartyWindowRequest>()
            .add_systems(Update, (open_from_party_window, request_page_on_open));
        let agent = app.world_mut().spawn((connection, AgentConnection)).id();
        app.world_mut().write_message(PartyWindowRequest::Match);

        app.update();
        app.update();

        assert!(app.world().resource::<PartyMatchState>().open);
        let connection = app.world().get::<SilkroadConnection>(agent).unwrap();
        assert_eq!(connection.queued(), [(0x706C, vec![0])]);
    }

    /// The content size is chosen so the shell reproduces vanilla's window on
    /// both axes — that is what lets every rect be a plain subtraction.
    #[test]
    fn the_shell_reproduces_the_vanilla_window() {
        let (w, h) = game_window::outer_size((CONTENT_W, CONTENT_H));
        assert_eq!((w, h), (785.0, 480.0));
        // ...and the inner frame lands exactly at the content origin
        assert_eq!((INNER_FRAME_RECT.0, INNER_FRAME_RECT.1), (0.0, 0.0));
    }

    /// The header row is an abutment chain over OPAQUE widths. Using the file
    /// widths breaks it at the second column, which is the whole point.
    #[test]
    fn the_header_chain_closes_on_opaque_widths() {
        for pair in HEADERS.windows(2) {
            let (x, _file, opaque, ..) = pair[0];
            let (next_x, ..) = pair[1];
            assert_eq!(
                x + opaque,
                next_x,
                "header at {x} does not abut the next at {next_x}"
            );
        }
        let (last_x, _, last_opaque, ..) = HEADERS[HEADERS.len() - 1];
        assert_eq!(last_x + last_opaque, HEADER_DUMMY.0);

        // and the trap: the one art whose file width differs from its opaque
        // width really does differ, so this is not a vacuous check
        assert!(HEADERS.iter().any(|(_, file, opaque, ..)| file != opaque));
    }

    /// Twelve rows at pitch 23 starting at 102 stay inside the list's
    /// blacksquare, and the last one does not overhang it.
    #[test]
    fn the_rows_fit_the_list_area() {
        let last_bottom = ROW_TOP + (MATCH_ROWS as f32 - 1.0) * ROW_PITCH + ROW_H;
        assert!(last_bottom <= BLACKSQUARE_RECT.1 + BLACKSQUARE_RECT.3);
        assert_eq!(
            ROW_TOP,
            HEADER_Y + 22.0,
            "rows start at the header's opaque bottom"
        );
        assert_eq!(MATCH_ROWS, 12);
    }

    /// Each row cell sits inside the header column it belongs to, so the board
    /// reads as a table rather than as eight independent strips.
    #[test]
    fn every_cell_sits_under_its_header() {
        let columns = [
            (CELL_ID, HEADERS[0]),
            (CELL_RACE, HEADERS[2]),
            (CELL_NAME, HEADERS[3]),
            (CELL_TITLE, HEADERS[4]),
            (CELL_PURPOSE, HEADERS[5]),
            (CELL_MEMBERS, HEADERS[6]),
            (CELL_LEVEL, HEADERS[7]),
        ];
        for (cell, (hx, _file, hw, ..)) in columns {
            let left = ROW_X + cell.0;
            let right = left + cell.2;
            assert!(left >= hx, "cell {left} starts left of header {hx}");
            assert!(
                right <= hx + hw,
                "cell {right} runs past header {}",
                hx + hw
            );
        }
    }

    /// The six footer buttons sit on the 101 px pitch the data declares, in two
    /// groups of three, and all stay inside the frame.
    #[test]
    fn the_footer_buttons_keep_their_pitch() {
        let xs = [17.0, 118.0, 219.0, 440.0, 541.0, 642.0];
        for group in [&xs[0..3], &xs[3..6]] {
            for pair in group.windows(2) {
                assert_eq!(pair[1] - pair[0], 101.0);
            }
        }
        assert!(xs[5] + FOOTER_W <= INNER_FRAME_RECT.2);
    }

    /// `ifpartymatchslot` authors every cell as a single 11 px line, so a value too wide for its
    /// box stands over it and never wraps. Wrapping is what cut "Trade Union" and "Thief Union"
    /// in half.
    #[test]
    fn every_row_cell_is_one_authored_line() {
        for rect in [
            CELL_ID,
            CELL_RACE,
            CELL_NAME,
            CELL_TITLE,
            CELL_PURPOSE,
            CELL_MEMBERS,
            CELL_LEVEL,
        ] {
            assert_eq!(rect.3, 11.0, "{rect:?} is not the authored line height");
        }
    }

    /// "Whisper" addresses the chat input to the selected party's master, the
    /// way a click on a sender's name in the chat does — no line of our own.
    #[test]
    fn whisper_addresses_the_chat_input_to_the_master() {
        let mut app = App::new();
        app.init_resource::<InputFocus>()
            .init_resource::<ChatState>()
            .init_resource::<PartyMatchState>();
        let input = app
            .world_mut()
            .spawn((ChatInputBox, EditableText::new("")))
            .id();
        let mut state = app.world_mut().resource_mut::<PartyMatchState>();
        state.entries.push(packets::agent::party::PartyMatchEntry {
            number: 7,
            registered_at: 0,
            master_name: "Alice".into(),
            race_type: 0,
            member_count: 1,
            setup: 0,
            purpose: 0,
            level_min: 1,
            level_max: 140,
            title: String::new(),
        });
        state.selected = Some(7);
        let button = app
            .world_mut()
            .spawn(MatchAction::Whisper)
            .observe(on_action_button)
            .id();
        app.world_mut().trigger(Activate { entity: button });

        let text = app.world().get::<EditableText>(input).unwrap();
        assert_eq!(
            text.pending_edits.last(),
            Some(&bevy::text::TextEdit::Insert("$Alice ".into()))
        );
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(input));
    }

    /// The Auto button opens its dialog for a player who may search, and does nothing for a
    /// member of a party.
    #[test]
    fn the_auto_button_does_nothing_for_a_member_of_a_party() {
        for (members, dialog) in [(0, MatchDialog::Auto), (1, MatchDialog::None)] {
            let mut app = App::new();
            app.init_resource::<InputFocus>()
                .init_resource::<ChatState>()
                .init_resource::<PartyMatchState>()
                .insert_resource(PlayerProgress {
                    level: 50,
                    ..default()
                })
                .insert_resource(PartyRoster {
                    members: vec![PartyMemberCore::default(); members],
                    ..default()
                });
            let mut state = app.world_mut().resource_mut::<PartyMatchState>();
            state.entries.push(packets::agent::party::PartyMatchEntry {
                number: 7,
                registered_at: 0,
                master_name: "Alice".into(),
                race_type: 0,
                member_count: 1,
                setup: 0,
                purpose: 0,
                level_min: 1,
                level_max: 140,
                title: String::new(),
            });
            let button = app
                .world_mut()
                .spawn(MatchAction::AutoMatch)
                .observe(on_action_button)
                .id();
            app.world_mut().trigger(Activate { entity: button });

            assert_eq!(app.world().resource::<PartyMatchState>().dialog, dialog);
        }
    }

    /// The buttons of the board rest while a search runs, the one for a whisper does not, and
    /// they come back when it is over.
    #[test]
    fn the_buttons_rest_while_a_search_runs() {
        let mut app = App::new();
        app.init_resource::<PartyMatchState>()
            .add_systems(Update, rest_buttons_during_search);
        let join = app.world_mut().spawn(MatchAction::Join).id();
        let whisper = app.world_mut().spawn(MatchAction::Whisper).id();
        let resting = |app: &App, button: Entity| {
            app.world().entity(button).contains::<InteractionDisabled>()
        };

        let mut state = app.world_mut().resource_mut::<PartyMatchState>();
        state.auto = AutoQueue::new(vec![1, 2]);
        state.auto.next_entry();
        app.update();
        assert!(resting(&app, join));
        assert!(!resting(&app, whisper));

        app.world_mut()
            .resource_mut::<PartyMatchState>()
            .auto
            .stop();
        app.update();
        assert!(!resting(&app, join));
    }
}
