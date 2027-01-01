//! The player stall window (`GDR_STALL`, `ginterface.txt:821`, id 33,
//! `467x490` on the shared `mframe_wnd_` chrome) — the shell, its 14
//! `ifstall.txt` blocks and the 2x5 item grid (#779, EP-16.2).
//!
//! Idea, and the one thing that makes this window different from every other
//! HUD transcription in the tree: **`ifstall.txt`'s rects are absolute window
//! space, not content space.** The proof is in the data —
//! `GDR_STALL_INTERNAL_FRAME` is `11,39,447,440`, so its right edge is
//! `11+447 = 458 = 467-9` and its bottom `39+440 = 479 = 490-11`, i.e. the
//! numbers are measured from the *window's* top-left, not from a content
//! origin (`docs/re/ui/hud-stall-window.md` §3d). Applying this lane's usual
//! `CONTENT_TOP` convention would shift the whole window down by 36 px, which
//! the unit doc names as the single most likely silent error here. So the
//! shell is spawned with `content_at: (0, 0)` and every constant below is the
//! resinfo rect verbatim.
//!
//! What the data does *not* say out loud:
//!
//! * **The grid is 2 columns x 5 rows at pitch 204x40.** Nothing declares it;
//!   it is arithmetic on three independent facts (§3f): the divider
//!   `GDR_STALL_BGTILE_4` at `226,115,15,201` splits the `423`-wide scroll
//!   manager as `204 + 15 + 204`; the unreferenced row plates
//!   `stl_slot_02/05.ddj` are `205x41` opaque, i.e. `204+1` by `40+1` in the
//!   shared-border idiom; and the row template `ifstallslot.txt` fits inside
//!   204x40 (max extents 200 and 38). Ten slots is also the wire capacity
//!   (`docs/re/systems/stall.md:78-80`).
//! * **The row plate is drawn code-side.** `ifstallslot.txt` declares no row
//!   background, which is exactly why `stl_slot_02/05.ddj` are referenced by
//!   no resinfo file at all. Drawing them is a sourced-from-art decision, not
//!   an invention (§3f).
//! * **Two authored overflows are reproduced, not clamped** (§3e): the
//!   greeting plate `stl_slot_03` runs to x=448, 6 px past its background
//!   tile's right edge (`27+415 = 442`), and the state badge `stl_slot_04`
//!   reaches y=109, 1 px past `GDR_STALL_BGTILE_1`'s bottom (`55+53 = 108`).
//!   Both stay inside the internal frame. A tidy implementation would "fix"
//!   them and stop matching the original.
//!
//! Deliberately **not** here, per the ticket and §8 step 7: no colour picker
//! (the strings and art ship but no control declares them), and none of the
//! `stl_purchase_tab_*` / `stl_sale_tab_*` family (dead `FleaMarketMode`
//! content). The chat under the grid (`GDR_STALL_CHAT`) is `chat.rs`, the
//! buyer half of the wire `net.rs` (#780); the shell itself still renders purely
//! from [`StallState`], and a click on a listed row asks whether to buy it
//! (`stock.rs`).
//!
//! Accessibility (§8 step 8): the state badge is an icon *and* a text plate
//! whose string is runtime-swapped between `UIIT_STT_TRADING_NOW` and
//! `UIIT_STT_STALL_MODIFYING`. Both strings ship, so the state reaches a
//! screen reader as text rather than only as an icon swap.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{FontSize, LineHeight};
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, Button};
use packets::agent::character_data::{InventoryItem, ItemTypeData};
use sro_ui::tooltip::{Tooltip, TooltipSource};

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::FontAssets;
use crate::plugins::hud::game_window::{self, abs_node, spawn_game_window_with, tiles};
use crate::plugins::hud::gold_amount::{format_thousands, gold_color};
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::modal_dialog::plate_node;
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::slot::{stretched, SlotEdge, SlotPlus};
use crate::plugins::hud::stall::chat::ChatPending;
use crate::plugins::hud::stall::model::{StallState, StallTradingState};
use crate::plugins::hud::stall::stock::{row_prompt, StockModal, StockModalRoot};
use crate::plugins::hud::stall::wording::{on_text_button, StallText, StallWording, WordingBox};
use crate::plugins::hud::stall_network::ui::NOT_REPAIRABLE;
use crate::plugins::hud::storage::model::HoverTeller;
use crate::plugins::hud::window_positions::Stand;
use crate::plugins::net::inventory::is_repairable;
use crate::plugins::textdata::Tables;
use crate::plugins::ui_v2::style::ImageButtonStyle;

/// `ginterface.txt:830` `Rect="0,0,467,490"`.
const OUTER: (f32, f32) = (467.0, 490.0);
/// `GDR_STALL_INTERNAL_FRAME` `11,39,447,440` on `int_window_` (id 104).
const INNER_FRAME: (f32, f32, f32, f32) = (11.0, 39.0, 447.0, 440.0);
const INNER_FRAME_DIR: &str = "media://interface/inventory/int_window_";
/// `int_window_` pieces are 16x16, as in the inventory and skill windows.
const INNER_FRAME_CORNER: f32 = 16.0;

/// The three `com_bg_tile_b` fills and the `com_bg_tile_e` grid divider,
/// verbatim (ids 100..103).
const BGTILE_1: (f32, f32, f32, f32) = (27.0, 55.0, 415.0, 53.0);
const BGTILE_2: (f32, f32, f32, f32) = (27.0, 324.0, 415.0, 34.0);
/// The 5 px seam between the chat module's two panes (§3g) — the block that
/// looks like decoration and is not.
const BGTILE_3: (f32, f32, f32, f32) = (326.0, 358.0, 7.0, 105.0);
const BGTILE_4: (f32, f32, f32, f32) = (226.0, 115.0, 15.0, 201.0);
const BG_TILE_B: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_b.ddj";
const BG_TILE_E: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_e.ddj";

/// Header band: the title plate and its edit button, both at their art size
/// (the blocks declare `Rect` with w=h=0, which means "use the DDJ extent").
const TITLE_BUTTON: (f32, f32, f32, f32) = (22.0, 51.0, 28.0, 28.0);
const TITLE_PLATE: (f32, f32, f32, f32) = (48.0, 50.0, 308.0, 28.0);
/// `GDR_BTN_TRADINGSTATE`, `com_button.ddj` 76x24 at `369,51`.
const TRADING_BUTTON: (f32, f32, f32, f32) = (369.0, 51.0, 76.0, 24.0);
/// `GDR_STALL_OWNERSTATE_MSG`, `stl_slot_04.ddj` 96x24 at `350,85` — reaches
/// y=109, 1 px below BGTILE_1 (§3e overflow #2).
const STATE_BADGE: (f32, f32, f32, f32) = (350.0, 85.0, 96.0, 24.0);
/// `GDR_STALL_OWNERSTATE_ICON` `354,88,20,20`.
const STATE_ICON: (f32, f32, f32, f32) = (354.0, 88.0, 20.0, 20.0);
/// Badge text box from the block's own `ClientRect="27,4,2,2"` inset on the
/// 96x24 plate: x 377->444, y 89->107, immediately right of the icon.
const STATE_TEXT: (f32, f32, f32, f32) = (377.0, 89.0, 67.0, 18.0);

/// Greeting band: the edit button and the plate that overhangs its tile by
/// 6 px (§3e overflow #1).
const GREETING_BUTTON: (f32, f32, f32, f32) = (22.0, 328.0, 28.0, 28.0);
const GREETING_PLATE: (f32, f32, f32, f32) = (48.0, 327.0, 400.0, 28.0);

/// `GDR_STALL_DISPLAY:CIFScrollManager` `22,108,423,216` — the grid host.
const DISPLAY: (f32, f32, f32, f32) = (22.0, 108.0, 423.0, 216.0);
/// Column origins and cell pitch, derived in §3f (see the module note).
const GRID_COL_X: [f32; 2] = [22.0, 241.0];
const GRID_Y0: f32 = 115.0;
const CELL_W: f32 = 204.0;
const CELL_H: f32 = 40.0;
pub const GRID_ROWS: usize = 5;
pub const GRID_COLS: usize = 2;
/// Wire capacity, and what the grid arithmetic lands on independently.
pub const STALL_SLOTS: usize = GRID_ROWS * GRID_COLS;
/// The row plate: 205x41 opaque, one pixel of shared border past the cell.
const ROW_PLATE_W: f32 = 205.0;
const ROW_PLATE_H: f32 = 41.0;

/// `GDR_STALL_CHAT` `22,357,423,110`, the place of the chat (§3g).
const CHAT_HOST: (f32, f32, f32, f32) = (22.0, 357.0, 423.0, 110.0);

const TITLE_BUTTON_ART: &str = "media://interface/stall/stl_titlebutton";
const WORD_BUTTON_ART: &str = "media://interface/stall/stl_wordbutton";
const TITLE_PLATE_DDJ: &str = "media://interface/stall/stl_slot_01.ddj";
const GREETING_PLATE_DDJ: &str = "media://interface/stall/stl_slot_03.ddj";
const BADGE_DDJ: &str = "media://interface/stall/stl_slot_04.ddj";
const COM_BUTTON_ART: &str = "media://interface/ifcommon/com_button";
/// `ifstall.txt:10` names `stl_condition_icon_1.ddj`, which **is not on disk**
/// (only `_01` and `_02` ship) — a dangling reference in the shipped data
/// (§9-U2). We draw `_01` for open and `_02` for modifying, which is the only
/// reading under which both files have a purpose.
const STATE_ICON_OPEN_DDJ: &str = "media://interface/stall/stl_condition_icon_01.ddj";
const STATE_ICON_MODIFY_DDJ: &str = "media://interface/stall/stl_condition_icon_02.ddj";
/// The two plates of a row: `_02` holds an item, `_05` is empty
/// [F OpenVSRO, e404152d5: CIFStallSlot::SetItem, Clear].
const ROW_PLATE_DDJ: &str = "media://interface/stall/stl_slot_02.ddj";
const EMPTY_ROW_PLATE_DDJ: &str = "media://interface/stall/stl_slot_05.ddj";
/// How much of its icon a visitor sees of an item in a stall that is not on sale: 128 of 255
/// [F OpenVSRO, e404152d5: CIFStall::SetTrading].
const HALF_SEEN: f32 = 128.0 / 255.0;
/// `GDR_STALLSLOT_MODIFY` (`ifstallslot.txt:6`) — the row template's **only**
/// control, and the original's answer to "how does an owner edit a listed
/// row": a button on the row, not a gesture and not a context menu (the
/// corpus authors no menu for this window; the one popup descriptor it has,
/// `ifnewitemslotpopupwnd.txt`, is the new item mall's).
///
/// The block carries `Rect="183,0,0,0"` — the zero size is this corpus's "the
/// art decides", as in the mall's own buttons — and the art measures 24x24
/// (DDS header of all four `stl_edit_button*` states). 183 + 24 = 207 lands
/// one pixel inside the 208-wide plate texture; the doc's "max extents 200"
/// counts only the blocks that state a size.
const MODIFY_BUTTON: (f32, f32, f32, f32) = (183.0, 0.0, 24.0, 24.0);

/// The rest of `ifstallslot.txt`, row-local. The template is exactly the
/// `204x40` row plate ([`CELL_W`]/[`CELL_H`]), so these drop in as offsets.
///
/// The name was placed at `x + 6` with a width derived from the cell, which
/// put it **on top of the icon** — the icon's authored box is `3,3,32,32` and
/// the name's starts at **46**, clear of it
/// (`evidence/gallery-2026-10-23/stall.png`). The price moves with it: the
/// data puts it on the row's **second** line (`y = 26`), right-aligned
/// (`HAlign=2`), not beside the name.
/// `GDR_STALLSLOT_ICON` (`ifstallslot.txt:82`, rect `:93`) — the item's
/// picture, in the socket baked into the row plate art. It is the box the name
/// has to clear, and its **class** is what makes the row draggable:
/// `CIFSlotWithHelp`, the corpus's drag-and-drop socket
/// (`stock::StallCarry`).
pub const SLOT_ICON: (f32, f32, f32, f32) = (3.0, 3.0, 32.0, 32.0);
const SLOT_ICON_RIGHT: f32 = SLOT_ICON.0 + SLOT_ICON.2;
const SLOT_NAME: (f32, f32, f32, f32) = (46.0, 6.0, 132.0, 14.0);
/// `GDR_STALLSLOT_AMOUNT` (`ifstallslot.txt:44`, rect `:53`) — the quantity,
/// on the row's second line to the LEFT of the price and right-aligned like
/// it (`HAlign=2`, `:51`). It shares that line: 42..83 for the amount,
/// 86..200 for the price, which is why the two never collide.
const SLOT_AMOUNT: (f32, f32, f32, f32) = (42.0, 26.0, 41.0, 12.0);
const SLOT_PRICE: (f32, f32, f32, f32) = (86.0, 26.0, 114.0, 12.0);
const MODIFY_BUTTON_ART: &str = "media://interface/stall/stl_edit_button";

/// `HAlign` and `VAlign` of a text block: 0 is the start, 1 the middle, 2 the
/// end.
type TextAlign = (JustifyContent, AlignItems);
/// The title, the greeting, the badge and the trading button (1 and 1).
const CENTERED: TextAlign = (JustifyContent::Center, AlignItems::Center);
/// A row's name (1 and 0).
const NAME_ALIGN: TextAlign = (JustifyContent::Center, AlignItems::FlexStart);
/// A row's amount and price (2 and 0).
const NUMBER_ALIGN: TextAlign = (JustifyContent::FlexEnd, AlignItems::FlexStart);

/// Font sizes: the tree carries `FontIndex=0` everywhere, and this lane draws
/// that index at 9 px (see the sibling windows).
/// All 14 blocks of `ifstall.txt` carry `FontIndex=0` = 9 pt = 12 px
/// ([`font_index_px`]): the title plate `GDR_STALL_STALLTITLE` (`:82`, index on
/// `:88`), the greeting `GDR_STALL_GREETING` (`:63`, `:69`) and the state badge
/// `GDR_STALL_OWNERSTATE_MSG` (`:25`, `:31`). Both plates are 28 tall and the
/// badge text 18, so the authored boxes hold the line with room. The 9 px here
/// was the legend's *point* value used as pixels.
const FONT: f32 = font_index_px(0);
/// `GDR_BTN_TRADINGSTATE` is the one cream label in the file
/// (`FontColor="255,254,251,216"`, ARGB).
const TRADING_LABEL_COLOR: Color = Color::srgb_u8(254, 251, 216);

#[derive(Component)]
pub struct StallWindowRoot;

/// The rebuilt half of the window (everything but the chrome).
#[derive(Component)]
pub struct StallBoard;

/// One of the ten grid cells, in reading order (row-major).
#[derive(Component, Clone, Copy)]
pub struct StallSlot(pub usize);

/// Tell the tooltip which good is under the pointer: its slot is a `CIFSlotWithHelp`
/// [F OpenVSRO, e404152d5: CIFStall].
pub fn track_stall_hover(
    state: Res<StallState>,
    cells: Query<(&StallSlot, &Hovered)>,
    mut tooltip: HoverTeller,
) {
    let pointed = cells.iter().find(|(_, hovered)| hovered.get());
    let row = pointed.and_then(|(cell, _)| state.slots.get(cell.0)?.as_ref());
    tooltip.tell(row.map(|row| &row.item));
}

/// The edit button of row `index` (`GDR_STALLSLOT_MODIFY`).
#[derive(Component)]
pub struct StallModifyButton(pub usize);

/// The row's edit button asks for a new price (`stock.rs`). The data puts it on
/// a button; the row itself is what the owner drags out of the stall.
fn on_stall_modify_button(
    activate: On<Activate>,
    buttons: Query<&StallModifyButton>,
    state: Res<StallState>,
    mut modal: ResMut<StockModal>,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    let Ok(slot) = u8::try_from(button.0) else {
        return;
    };
    modal.prompt = row_prompt(&state, slot);
}

/// Window-space rect of grid cell `index`, row-major: `(0,0)` is the top-left
/// cell of the left column.
pub fn slot_rect(index: usize) -> (f32, f32, f32, f32) {
    let col = index % GRID_COLS;
    let row = index / GRID_COLS;
    (
        GRID_COL_X[col],
        GRID_Y0 + row as f32 * CELL_H,
        CELL_W,
        CELL_H,
    )
}

/// Opens the window: the `mframe_wnd_` shell in **window space** plus the
/// `int_window_` internal frame the tree declares.
pub fn spawn_stall_window(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    cameras: Query<Entity, With<Camera2d>>,
) {
    let ui_strings = &tables.ui_strings;
    let Ok(camera) = cameras.single() else {
        warn!("stall window: no 2d camera to attach to");
        return;
    };
    let window = spawn_game_window_with(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        ui_strings.get_or("UIIT_STT_STALL", "Stall"),
        game_window::WindowGeometry {
            outer: OUTER,
            // window space, not content space — see the module note (§3d)
            content_at: (0.0, 0.0),
        },
        Some(game_window::InnerFrame {
            dir: INNER_FRAME_DIR,
            rect: INNER_FRAME,
            corner: INNER_FRAME_CORNER,
        }),
        default(),
        hud_scale(),
        game_window::GameWindowStyle::default(),
    );
    // No `PersistedWindow`: `wndpos.dat` has exactly ten slots and none of
    // them is the stall (`docs/re/ui/wndpos-persistence.md` §2 — the registry
    // row it *does* carry is `GDR_STALL`'s ginterface id, not a file slot), so
    // opting in would invent an eleventh slot.
    // Ours (ADR-0009): the original has it in the middle, over the bag the goods
    // are dragged out of.
    commands
        .entity(window.root)
        .insert((StallWindowRoot, Stand::LeftMiddle));
    commands
        .entity(window.expect_close_button())
        .observe(super::net::on_stall_close_button);
    commands.entity(window.content).with_children(|content| {
        let whole = plate_node((0.0, 0.0, OUTER.0, OUTER.1));
        content.spawn((StallBoard, whole, Pickable::IGNORE));
        content.spawn((ChatPending, plate_node(CHAT_HOST), Pickable::IGNORE));
    });
}

/// Rebuilds the board from [`StallState`]: the four tiles, the header band,
/// the 2x5 grid and the greeting band.
pub fn refresh_stall_window(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    state: Res<StallState>,
    boards: Query<Entity, With<StallBoard>>,
) {
    let ui_strings = &tables.ui_strings;
    if !state.is_changed() {
        return;
    }
    let s = hud_scale();
    let font = fonts.nine.clone();
    let art = |rect: (f32, f32, f32, f32), path: &str| {
        (
            abs_node(rect, s),
            ImageNode {
                image: asset_server.load(path.to_string()),
                ..default()
            },
            Pickable::IGNORE,
        )
    };
    // Each button has four pictures.
    let button = |rect: (f32, f32, f32, f32), art: &str| {
        let picture = |state: &str| asset_server.load(format!("{art}{state}.ddj"));
        (
            Button,
            Hovered::default(),
            abs_node(rect, s),
            ImageNode {
                image: picture(""),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
            ImageButtonStyle {
                normal: picture(""),
                hover: picture("_focus"),
                press: picture("_press"),
                disable: picture("_disable"),
            },
        )
    };
    // Every label in this window is one authored line in a box as tall as the
    // font (the row cells are 12..14 with `FontIndex=0` = 12 px), so the line
    // box is the rounded size itself rather than bevy's 1.2 — the same pairing
    // the line-height slice gave `minimap`, `underbar` and `item_mall`.
    // `LineHeight` is its own component in bevy 0.20, not a `TextFont` field.
    //
    // A text wider than its box shows its beginning. The box is a node of its
    // own because `Overflow::clip` cuts a node's children, not its own text,
    // and because an unwrapped text ignores its `Justify`.
    let label = |content: String, rect: (f32, f32, f32, f32), align: TextAlign, color: Color| {
        let size = text_px(FONT, s);
        (
            Node {
                justify_content: align.0,
                align_items: align.1,
                overflow: Overflow::clip(),
                ..abs_node(rect, s)
            },
            Pickable::IGNORE,
            children![(
                Text::new(content),
                TextLayout::new(Justify::Left, LineBreak::NoWrap),
                TextFont {
                    font: font.clone().into(),
                    font_size: FontSize::Px(size),
                    ..default()
                },
                LineHeight::Px(size),
                TextColor(color),
                Node {
                    max_width: Val::Percent(100.0),
                    ..default()
                },
                Pickable::IGNORE,
            )],
        )
    };

    let (state_key, state_fallback, state_icon) = match state.trading {
        StallTradingState::Open => ("UIIT_STT_TRADING_NOW", "Trading now", STATE_ICON_OPEN_DDJ),
        StallTradingState::Modifying => (
            "UIIT_STT_STALL_MODIFYING",
            "Modifying",
            STATE_ICON_MODIFY_DDJ,
        ),
    };
    let toggle_key = match state.trading {
        StallTradingState::Open => ("UIIT_STT_END_STALL", "Modify stall"),
        StallTradingState::Modifying => ("UIIT_STT_START_STALL", "Open stall"),
    };
    // What a button says it is for, when the pointer rests on it.
    let tip =
        |key: &str, english: &str| TooltipSource(Tooltip::plain(ui_strings.get_or(key, english)));

    for board in boards.iter() {
        commands.entity(board).despawn_related::<Children>();
        commands.entity(board).with_children(|window| {
            // --- background tiles (ids 100..103) -------------------------
            for rect in [BGTILE_1, BGTILE_2, BGTILE_3] {
                window.spawn(tiles(&asset_server, rect, s, BG_TILE_B));
            }
            window.spawn(tiles(&asset_server, BGTILE_4, s, BG_TILE_E));

            // --- header band ---------------------------------------------
            window.spawn(art(TITLE_PLATE, TITLE_PLATE_DDJ));
            window.spawn(label(
                state.title.clone(),
                inset(TITLE_PLATE, 6.0),
                CENTERED,
                Color::WHITE,
            ));
            let title = window
                .spawn((
                    StallText::Title,
                    button(TITLE_BUTTON, TITLE_BUTTON_ART),
                    tip("UIIT_STT_TOGGLE_STORE_TITLE_CHANGE", "Change stall name"),
                ))
                .observe(on_text_button)
                .id();

            let trading = window
                .spawn(button(TRADING_BUTTON, COM_BUTTON_ART))
                .observe(super::owner::on_trading_state_button)
                .id();
            window.spawn(label(
                ui_strings.get_or(toggle_key.0, toggle_key.1).to_string(),
                inset(TRADING_BUTTON, 4.0),
                CENTERED,
                TRADING_LABEL_COLOR,
            ));

            // The badge is an icon PLUS text, so the state reaches a screen
            // reader as words and not only as a swapped icon (§8 step 8).
            window.spawn(art(STATE_BADGE, BADGE_DDJ));
            window.spawn(art(STATE_ICON, state_icon));
            window.spawn(label(
                ui_strings.get_or(state_key, state_fallback).to_string(),
                STATE_TEXT,
                CENTERED,
                Color::WHITE,
            ));

            // --- the 2x5 grid --------------------------------------------
            for index in 0..STALL_SLOTS {
                let (x, y, _, _) = slot_rect(index);
                let occupied = state.slots.get(index).and_then(Option::as_ref).is_some();
                let plate = if occupied {
                    ROW_PLATE_DDJ
                } else {
                    EMPTY_ROW_PLATE_DDJ
                };
                let mut cell = window.spawn((
                    abs_node((x, y, ROW_PLATE_W, ROW_PLATE_H), s),
                    ImageNode {
                        image: asset_server.load(plate),
                        // the file is larger than its opaque plate
                        rect: Some(Rect::new(0.0, 0.0, ROW_PLATE_W, ROW_PLATE_H)),
                        ..default()
                    },
                    StallSlot(index),
                ));
                // Only a listed row is a target: an empty plate that swallows
                // clicks would send buys for slots the stall does not sell
                // (#780).
                if occupied {
                    // `Hovered` is what tells a release over the row it came
                    // from (a click-carry) from a release somewhere else
                    // (`stock::finish_stall_carry`).
                    cell.insert(Hovered::default());
                    cell.observe(super::net::on_stall_slot_press);
                } else {
                    cell.insert(Pickable::IGNORE);
                }
                if let Some(row) = state.slots.get(index).and_then(Option::as_ref) {
                    let item_row = tables.item_data.get(&(row.item.ref_id as i32));
                    let icon = item_row.and_then(|item| item.icon_path());
                    if let Some(icon) = icon {
                        let (place, mut picture, pickable) = art(
                            (x + SLOT_ICON.0, y + SLOT_ICON.1, SLOT_ICON.2, SLOT_ICON.3),
                            &icon,
                        );
                        // A visitor sees the items of a stall that is not on sale half through
                        // [F OpenVSRO, e404152d5: CIFStall::SetTrading].
                        if !state.owner && state.trading == StallTradingState::Modifying {
                            picture.color = Color::srgba(1.0, 1.0, 1.0, HALF_SEEN);
                        }
                        let see_through = ImageNode {
                            color: picture.color,
                            ..stretched()
                        };
                        let edge = SlotEdge::of(item_row, Some(&row.item));
                        let edge = (edge, place.clone(), see_through);
                        window.spawn((place.clone(), picture, pickable));
                        window.spawn(edge);
                        let over = (place, Pickable::IGNORE);
                        let plus = SlotPlus::of(Some(&row.item));
                        window.spawn(over).with_child(plus);
                    }
                    window.spawn(label(
                        row.name.clone(),
                        (x + SLOT_NAME.0, y + SLOT_NAME.1, SLOT_NAME.2, SLOT_NAME.3),
                        NAME_ALIGN,
                        name_color(&row.item, &tables),
                    ));
                    window.spawn(label(
                        quantity_text(row.quantity, ui_strings.get_or("UIIT_STT_UNIT", "Unit")),
                        (
                            x + SLOT_AMOUNT.0,
                            y + SLOT_AMOUNT.1,
                            SLOT_AMOUNT.2,
                            SLOT_AMOUNT.3,
                        ),
                        NUMBER_ALIGN,
                        Color::WHITE,
                    ));
                    window.spawn(label(
                        price_text(row.price, ui_strings.get_or("UIIT_STT_GOLD", "Gold")),
                        (
                            x + SLOT_PRICE.0,
                            y + SLOT_PRICE.1,
                            SLOT_PRICE.2,
                            SLOT_PRICE.3,
                        ),
                        NUMBER_ALIGN,
                        gold_color(row.price),
                    ));
                    // Every listed row has the button, and only the owner of a stall that is not on
                    // sale may use it [F OpenVSRO, e404152d5: CIFStall::SetRowItem, SetTrading].
                    let (dx, dy, w, h) = MODIFY_BUTTON;
                    let place = (x + dx, y + dy, w, h);
                    let mut edit =
                        window.spawn((StallModifyButton(index), button(place, MODIFY_BUTTON_ART)));
                    edit.observe(on_stall_modify_button);
                    if state.owner && state.trading == StallTradingState::Modifying {
                        edit.insert(tip(
                            "UIIT_STT_TOGGLE_STORE_PRICE_CHANGE",
                            "Modify item price",
                        ));
                    } else {
                        edit.insert(InteractionDisabled);
                    }
                }
            }

            // --- greeting band -------------------------------------------
            window.spawn(art(GREETING_PLATE, GREETING_PLATE_DDJ));
            window.spawn(label(
                state.greeting.clone(),
                inset(GREETING_PLATE, 6.0),
                CENTERED,
                Color::WHITE,
            ));
            let greeting = window
                .spawn((
                    StallText::Greeting,
                    button(GREETING_BUTTON, WORD_BUTTON_ART),
                    tip(
                        "UIIT_STT_TOGGLE_STORE_MASTER_MESSAGE",
                        "Stall manager's remarks",
                    ),
                ))
                .observe(on_text_button)
                .id();

            // A visitor sees the owner's buttons locked, and the owner cannot rename a stall that
            // is on sale [F OpenVSRO, e404152d5: CIFStall::SetOwner, SetTrading].
            if !state.owner {
                for button in [trading, title, greeting] {
                    window.commands().entity(button).insert(InteractionDisabled);
                }
            } else if state.trading == StallTradingState::Open {
                window.commands().entity(title).insert(InteractionDisabled);
            }
        });
    }
}

/// The colour of the name of a row: red for equipment that cannot be repaired
/// [F OpenVSRO, e404152d5: CIFStallSlot::RefreshDisplay].
fn name_color(item: &InventoryItem, tables: &Tables) -> Color {
    match &item.data {
        ItemTypeData::Equipment(of) if !is_repairable(of, &tables.magic_options) => NOT_REPAIRABLE,
        _ => Color::WHITE,
    }
}

/// The quantity of a row with its unit [F OpenVSRO, e404152d5: CIFStallSlot::SetQuantity].
fn quantity_text(quantity: u16, unit: &str) -> String {
    format!("{quantity} {unit}")
}

/// The price of a row in groups of three, with the word for gold; its colour tells how large it
/// is [F OpenVSRO, e404152d5: CIFStallSlot::SetPrice].
fn price_text(price: u64, gold: &str) -> String {
    format!("{} {gold}", format_thousands(price))
}

/// Text box inside a plate, `pad` in from every edge.
fn inset(rect: (f32, f32, f32, f32), pad: f32) -> (f32, f32, f32, f32) {
    (
        rect.0 + pad,
        rect.1 + pad,
        rect.2 - 2.0 * pad,
        rect.3 - 2.0 * pad,
    )
}

/// Despawns the window when the state closes.
pub fn despawn_closing_stall(
    mut commands: Commands,
    state: Res<StallState>,
    roots: Query<Entity, With<StallWindowRoot>>,
) {
    if state.open {
        return;
    }
    for root in roots.iter() {
        commands.entity(root).despawn();
    }
}

/// Opens the window when the state says so and nothing is on screen yet.
pub fn open_pending_stall(state: Res<StallState>, roots: Query<(), With<StallWindowRoot>>) -> bool {
    state.open && roots.is_empty()
}

/// The window brings the bag with it, to drag items from and into. Once: what the player
/// closes afterwards stays closed [F OpenVSRO, e404152d5: CIFStall::SetVisible].
pub fn open_bag_with_stall(
    stall: Res<StallState>,
    mut bag: ResMut<InventoryState>,
    mut was_open: Local<bool>,
) {
    if stall.open && !*was_open {
        bag.open = true;
    }
    *was_open = stall.open;
}

/// Scene exit tears the window down with everything else.
pub fn cleanup_stall(
    mut commands: Commands,
    mut state: ResMut<StallState>,
    mut wording: ResMut<StallWording>,
    mut stock: ResMut<StockModal>,
    roots: Query<
        Entity,
        Or<(
            With<StallWindowRoot>,
            With<WordingBox>,
            With<StockModalRoot>,
        )>,
    >,
) {
    for root in roots.iter() {
        commands.entity(root).despawn();
    }
    *state = StallState::default();
    wording.0 = None;
    stock.prompt = None;
}

#[cfg(test)]
mod test {
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::character_data::{EquipmentData, MagicParam, RentInfo};

    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::stall::model::{self, StallRow};
    use crate::plugins::hud::stall::network_question::NetworkQuestion;
    use crate::plugins::hud::stall::stock::{StallCarry, StockTarget};
    use crate::plugins::hud::storage::model::StorageHoveredItem;
    use crate::plugins::hud::window_smoke::click;
    use crate::plugins::textdata::{ClientItemData, ClientMagicOptions};
    use crate::plugins::world_origin::WorldOrigin;

    #[test]
    fn the_tooltip_is_about_the_good_under_the_pointer() {
        let good = model::test_row("Potion", 5, 70);
        let shown = |cell| {
            let mut state = StallState::default();
            state.slots[0] = Some(good.clone());
            let mut world = World::new();
            world.insert_resource(state);
            world.init_resource::<StorageHoveredItem>();
            world.spawn((StallSlot(cell), Hovered(true)));
            world
                .run_system_once(track_stall_hover)
                .expect("the system runs");
            world.resource::<StorageHoveredItem>().0.clone()
        };
        assert_eq!(shown(0), Some(good.item.clone()));
        assert_eq!(shown(1), None);
    }

    /// The edit button sits where the row template puts it, at the size its
    /// art measures: `183 + 24 = 207`, one pixel inside the 208-wide plate
    /// texture and three past the 204-wide cell the grid arithmetic uses. The
    /// overhang is the data's, so a later tidy-up that "fixes" it to
    /// `CELL_W - 24` would be moving a control the original placed.
    #[test]
    fn the_edit_button_is_where_the_row_template_puts_it() {
        assert_eq!(MODIFY_BUTTON, (183.0, 0.0, 24.0, 24.0));
        assert!(MODIFY_BUTTON.0 + MODIFY_BUTTON.2 > CELL_W);
        assert!(MODIFY_BUTTON.0 + MODIFY_BUTTON.2 <= 208.0);
        assert!(MODIFY_BUTTON.1 + MODIFY_BUTTON.3 <= ROW_PLATE_H);
    }

    /// The board of a stall that is not on sale, as the owner or a visitor sees it.
    fn board(owner: bool) -> (App, std::net::TcpStream) {
        let (connection, peer) = SilkroadConnection::loopback();
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
            bevy::ui_widgets::ButtonPlugin,
        ))
        .init_asset::<Image>()
        .init_resource::<Tables>()
        .init_resource::<StallWording>()
        .init_resource::<NetworkQuestion>()
        .init_resource::<WorldOrigin>()
        .insert_resource(FontAssets {
            one: Handle::default(),
            two: Handle::default(),
            three: Handle::default(),
            nine: Handle::default(),
        })
        .insert_resource(StallState {
            open: true,
            owner,
            trading: StallTradingState::Modifying,
            ..default()
        });
        let world = app.world_mut();
        world.spawn((connection, AgentConnection));
        world.spawn((StallBoard, Node::default()));
        world
            .run_system_cached(refresh_stall_window)
            .expect("refresh_stall_window failed");
        (app, peer)
    }

    #[test]
    fn a_visitor_is_asked_before_it_buys() {
        let (mut app, _peer) = board(false);
        app.init_resource::<StockModal>()
            .init_resource::<StallCarry>()
            .init_resource::<InventoryState>();
        let world = app.world_mut();
        world.resource_mut::<StallState>().slots[2] = Some(model::test_row("Potion", 5, 70));
        world
            .run_system_cached(refresh_stall_window)
            .expect("refresh_stall_window failed");
        let mut cells = world.query::<(Entity, &StallSlot)>();
        let cell = cells.iter(world).find(|(_, slot)| slot.0 == 2);
        let (cell, _) = cell.expect("the row is there");

        click(&mut app, cell);

        let world = app.world_mut();
        let asked = world.resource::<StockModal>().prompt.as_ref();
        let asked = asked.map(|prompt| prompt.target);
        assert_eq!(asked, Some(StockTarget::Purchase(2)));
        let mut servers = world.query::<&SilkroadConnection>();
        let sent = servers.single(world).expect("one server").queued();
        assert!(sent.is_empty(), "{sent:?}");
    }

    /// The window brings the bag with it, once.
    #[test]
    fn the_stall_window_opens_the_bag_with_it() {
        let mut app = App::new();
        app.init_resource::<StallState>()
            .init_resource::<InventoryState>()
            .add_systems(Update, open_bag_with_stall);
        app.update();
        assert!(!app.world().resource::<InventoryState>().open);

        app.world_mut().resource_mut::<StallState>().open = true;
        app.update();
        assert!(app.world().resource::<InventoryState>().open);

        app.world_mut().resource_mut::<InventoryState>().open = false;
        app.update();
        assert!(!app.world().resource::<InventoryState>().open);
    }

    /// The owner of a stall that is not on sale may rename it and change a price. In a stall that
    /// is on sale, or in another's, those two buttons are there and locked.
    #[test]
    fn the_buttons_are_locked_but_for_the_owner_of_a_stall_that_is_not_on_sale() {
        let off_sale = StallTradingState::Modifying;
        let on_sale = StallTradingState::Open;
        for (owner, trading, locked) in [
            (true, off_sale, false),
            (true, on_sale, true),
            (false, off_sale, true),
            (false, on_sale, true),
        ] {
            let (mut app, _peer) = board(owner);
            let world = app.world_mut();
            let mut state = world.resource_mut::<StallState>();
            state.trading = trading;
            state.slots[0] = Some(model::test_row("Potion", 5, 70));
            world
                .run_system_cached(refresh_stall_window)
                .expect("refresh_stall_window failed");
            let mut edits = world.query::<(&StallModifyButton, Has<InteractionDisabled>)>();
            let edits: Vec<(usize, bool)> = edits
                .iter(world)
                .map(|(edit, locked)| (edit.0, locked))
                .collect();
            assert_eq!(edits, [(0, locked)], "{owner} {trading:?}");
            let mut texts = world.query::<(&StallText, Has<InteractionDisabled>)>();
            let title = texts
                .iter(world)
                .find(|(text, _)| **text == StallText::Title);
            let title = title.map(|(_, locked)| locked);
            assert_eq!(title, Some(locked), "{owner} {trading:?}");
        }
    }

    /// The two text buttons always say what they are for. The button of a row does only while its
    /// owner may use it.
    #[test]
    fn the_buttons_of_the_stall_say_what_they_are_for() {
        let (mut app, _peer) = board(true);
        let world = app.world_mut();
        world.resource_mut::<StallState>().slots[0] = Some(model::test_row("Potion", 5, 70));
        for (trading, tipped) in [
            (StallTradingState::Modifying, true),
            (StallTradingState::Open, false),
        ] {
            world.resource_mut::<StallState>().trading = trading;
            world
                .run_system_cached(refresh_stall_window)
                .expect("refresh_stall_window failed");
            let mut texts = world.query::<(&StallText, Has<TooltipSource>)>();
            let texts: Vec<bool> = texts.iter(world).map(|(_, tip)| tip).collect();
            assert_eq!(texts, [true, true], "{trading:?}");
            let mut edits = world.query::<(&StallModifyButton, Has<TooltipSource>)>();
            let edits: Vec<bool> = edits.iter(world).map(|(_, tip)| tip).collect();
            assert_eq!(edits, [tipped], "{trading:?}");
        }
    }

    /// A visitor sees the items of a stall that is not on sale half through.
    #[test]
    fn a_visitor_sees_the_items_of_a_stall_that_is_not_on_sale_half_through() {
        let mut potion = vec![String::from("0"); 161];
        potion[54] = "item\\etc\\hp_potion.ddj".into();
        for (owner, trading, alpha) in [
            (false, StallTradingState::Modifying, HALF_SEEN),
            (false, StallTradingState::Open, 1.0),
            (true, StallTradingState::Modifying, 1.0),
        ] {
            let (mut app, _peer) = board(owner);
            let world = app.world_mut();
            world.insert_resource(Tables {
                item_data: ClientItemData::from_data(ItemData(
                    [(4, test_row(potion.clone()))].into(),
                )),
                ..default()
            });
            let mut state = world.resource_mut::<StallState>();
            state.trading = trading;
            state.slots[0] = Some(model::test_row("Potion", 5, 70));
            world
                .run_system_cached(refresh_stall_window)
                .expect("refresh_stall_window failed");
            let mut pictures = world.query::<&ImageNode>();
            let icon = pictures.iter(world).find(|picture| {
                let path = picture.image.path().map(ToString::to_string);
                path.is_some_and(|path| path.ends_with("hp_potion.ddj"))
            });
            let seen = icon.expect("the row shows its item").color.alpha();
            assert!((seen - alpha).abs() < 0.001, "{owner} {trading:?}: {seen}");
        }
    }

    /// A row that holds an item has one plate, one that holds none has the other.
    #[test]
    fn an_empty_row_has_the_plate_of_an_empty_row() {
        let (mut app, _peer) = board(false);
        let world = app.world_mut();
        world.resource_mut::<StallState>().slots[0] = Some(model::test_row("Potion", 5, 70));
        world
            .run_system_cached(refresh_stall_window)
            .expect("refresh_stall_window failed");
        let mut cells = world.query::<(&StallSlot, &ImageNode)>();
        let mut plates: Vec<(usize, String)> = cells
            .iter(world)
            .map(|(slot, plate)| {
                (
                    slot.0,
                    plate
                        .image
                        .path()
                        .map(ToString::to_string)
                        .unwrap_or_default(),
                )
            })
            .collect();
        plates.sort();
        assert!(plates[0].1.ends_with("stl_slot_02.ddj"), "{plates:?}");
        let rest = &plates[1..];
        assert!(
            rest.iter()
                .all(|(_, plate)| plate.ends_with("stl_slot_05.ddj")),
            "{plates:?}"
        );
        assert_eq!(plates.len(), STALL_SLOTS);
    }

    /// The name of equipment that cannot be repaired is red, any other name is white.
    #[test]
    fn the_name_of_what_cannot_be_repaired_is_red() {
        let equipment = |mag_params| {
            ItemTypeData::Equipment(EquipmentData {
                opt_level: 0,
                variance: 0,
                durability: 1,
                mag_params,
                socket_tag: 1,
                sockets: vec![],
                elixir_tag: 2,
                adv_elixirs: vec![],
            })
        };
        let curse = vec![MagicParam { kind: 65, value: 1 }];
        for (data, color) in [
            (equipment(curse), NOT_REPAIRABLE),
            (equipment(vec![]), Color::WHITE),
        ] {
            let (mut app, _peer) = board(false);
            let world = app.world_mut();
            world.insert_resource(Tables {
                magic_options: ClientMagicOptions::of(&[(65, "MATTR_NOT_REPARABLE", [0; 4])]),
                ..default()
            });
            let mut row = model::test_row("Blade", 1, 70);
            row.item.data = data;
            world.resource_mut::<StallState>().slots[0] = Some(row);
            world
                .run_system_cached(refresh_stall_window)
                .expect("refresh_stall_window failed");
            let mut texts = world.query::<(&Text, &TextColor)>();
            let name = texts.iter(world).find(|(text, _)| text.0 == "Blade");
            assert_eq!(name.map(|(_, shown)| shown.0), Some(color));
        }
    }

    /// A row says its quantity with the unit, and its price in groups of three with the
    /// word for gold, in the colour of the amount.
    #[test]
    fn a_row_tells_its_quantity_and_price_as_the_original_does() {
        let (mut app, _peer) = board(false);
        let world = app.world_mut();
        world.resource_mut::<StallState>().slots[0] = Some(model::test_row("Potion", 5, 1_234_567));
        world
            .run_system_cached(refresh_stall_window)
            .expect("refresh_stall_window failed");
        let mut texts = world.query::<(&Text, &TextColor)>();
        let shown: Vec<(String, Color)> = texts
            .iter(world)
            .map(|(text, color)| (text.0.clone(), color.0))
            .collect();
        let price = ("1,234,567 Gold".to_owned(), gold_color(1_234_567));
        assert!(
            shown.contains(&("5 Unit".to_owned(), Color::WHITE)),
            "{shown:?}"
        );
        assert!(shown.contains(&price), "{shown:?}");
    }

    /// The owner's click puts the stall on sale. A visitor sees the same button,
    /// and it asks for nothing.
    #[test]
    fn only_the_owners_click_puts_the_stall_on_sale() {
        for owner in [true, false] {
            let (mut app, _peer) = board(owner);
            let world = app.world_mut();
            let mut nodes = world.query::<(Entity, &Node)>();
            let place = abs_node(TRADING_BUTTON, hud_scale());
            let (button, _) = nodes
                .iter(world)
                .find(|(_, node)| **node == place)
                .expect("the trading button");

            click(&mut app, button);

            let world = app.world_mut();
            let mut connections = world.query::<&SilkroadConnection>();
            let sent = connections.single(world).expect("one").queued();
            let on_sale = (0x70BA, vec![5, 1, 0, 0]);
            assert_eq!(sent, Vec::from_iter(owner.then_some(on_sale)));
        }
    }

    /// A box covers the whole screen: one that outlived the world would keep
    /// every click from the login window.
    #[test]
    fn leaving_the_world_closes_the_boxes() {
        let mut world = World::new();
        world.init_resource::<StallState>();
        world.insert_resource(StallWording(Some(StallText::Title)));
        world.init_resource::<StockModal>();
        let boxes = [
            world.spawn(WordingBox).id(),
            world.spawn(StockModalRoot).id(),
        ];
        world
            .run_system_cached(cleanup_stall)
            .expect("cleanup_stall failed");
        assert!(boxes.iter().all(|left| world.get_entity(*left).is_err()));
        assert_eq!(world.resource::<StallWording>().0, None);
    }

    #[test]
    fn only_the_owners_click_opens_the_box_for_a_text() {
        for owner in [true, false] {
            for text in [StallText::Title, StallText::Greeting] {
                let (mut app, _peer) = board(owner);
                let world = app.world_mut();
                let mut buttons = world.query::<(Entity, &StallText)>();
                let (button, _) = buttons
                    .iter(world)
                    .find(|(_, of)| **of == text)
                    .expect("the text's button");

                click(&mut app, button);

                let asked = app.world().resource::<StallWording>().0;
                assert_eq!(asked, owner.then_some(text));
            }
        }
    }

    /// The grid arithmetic of §3f, re-derived from the transcribed numbers so
    /// a future edit cannot quietly break the three closures that identify it.
    #[test]
    fn the_grid_is_two_columns_of_five_at_pitch_204_by_40() {
        assert_eq!(STALL_SLOTS, 10);
        // column origins + divider + column = the scroll manager's width
        assert_eq!(GRID_COL_X[1] - GRID_COL_X[0], CELL_W + BGTILE_4.2);
        assert_eq!(CELL_W + BGTILE_4.2 + CELL_W, DISPLAY.2);
        // the divider is centred in it
        assert_eq!((DISPLAY.2 - BGTILE_4.2) / 2.0, CELL_W);
        // the row plate is the cell plus the shared 1 px border
        assert_eq!(ROW_PLATE_W, CELL_W + 1.0);
        assert_eq!(ROW_PLATE_H, CELL_H + 1.0);
        // and the last row's plate bottom is the divider's bottom, exactly
        let (_, last_y, _, _) = slot_rect(STALL_SLOTS - 1);
        assert_eq!(last_y + ROW_PLATE_H, BGTILE_4.1 + BGTILE_4.3);
    }

    /// Row-major order, both columns, five rows — an off-by-one here would
    /// silently stack two slots on one plate.
    #[test]
    fn slots_run_row_major_over_both_columns() {
        assert_eq!(slot_rect(0), (22.0, 115.0, 204.0, 40.0));
        assert_eq!(slot_rect(1), (241.0, 115.0, 204.0, 40.0));
        assert_eq!(slot_rect(2), (22.0, 155.0, 204.0, 40.0));
        assert_eq!(slot_rect(9), (241.0, 275.0, 204.0, 40.0));
        let ys: Vec<f32> = (0..STALL_SLOTS)
            .step_by(2)
            .map(|i| slot_rect(i).1)
            .collect();
        assert_eq!(ys, vec![115.0, 155.0, 195.0, 235.0, 275.0]);
    }

    /// Window space, not content space (§3d): the internal frame's closure is
    /// what proves the convention, so it is asserted rather than trusted.
    #[test]
    fn the_internal_frame_closes_against_the_window_not_a_content_box() {
        assert_eq!(INNER_FRAME.0 + INNER_FRAME.2, OUTER.0 - 9.0);
        assert_eq!(INNER_FRAME.1 + INNER_FRAME.3, OUTER.1 - 11.0);
        // every transcribed rect lives inside that frame
        for rect in [
            BGTILE_1,
            BGTILE_2,
            BGTILE_3,
            BGTILE_4,
            TITLE_PLATE,
            TRADING_BUTTON,
            STATE_BADGE,
            GREETING_PLATE,
            DISPLAY,
            CHAT_HOST,
        ] {
            assert!(rect.0 >= INNER_FRAME.0, "{rect:?} left of the frame");
            assert!(
                rect.0 + rect.2 <= INNER_FRAME.0 + INNER_FRAME.2,
                "{rect:?} right of the frame"
            );
        }
    }

    /// Both authored overflows are reproduced, not clamped (§3e). This test
    /// exists to fail if someone "fixes" them.
    #[test]
    fn the_two_authored_overflows_are_reproduced() {
        // greeting plate runs 6 px past its background tile
        assert_eq!(GREETING_PLATE.0 + GREETING_PLATE.2, 448.0);
        assert_eq!(BGTILE_2.0 + BGTILE_2.2, 442.0);
        // state badge reaches 1 px below its tile
        assert_eq!(STATE_BADGE.1 + STATE_BADGE.3, 109.0);
        assert_eq!(BGTILE_1.1 + BGTILE_1.3, 108.0);
    }

    /// The reported overlap: the name was drawn at `x + 6`, i.e. straight over
    /// the icon socket the row plate bakes in at `3,3,32,32`. The authored
    /// name box starts at 46 and clears it with room to spare.
    #[test]
    fn the_row_name_clears_the_icon_socket() {
        assert!(
            SLOT_NAME.0 >= SLOT_ICON_RIGHT,
            "the name starts at {} but the icon ends at {SLOT_ICON_RIGHT}",
            SLOT_NAME.0
        );
        // and both authored boxes stay inside the row template
        for (x, y, w, h) in [SLOT_NAME, SLOT_PRICE] {
            assert!(x + w <= CELL_W, "{x}+{w} wider than the row");
            assert!(y + h <= CELL_H, "{y}+{h} taller than the row");
        }
        // the price is the row's second line, not the name's neighbour
        assert!(SLOT_PRICE.1 >= SLOT_NAME.1 + SLOT_NAME.3);
    }

    /// The quantity cell `GDR_STALLSLOT_AMOUNT` shares the row's second line
    /// with the price, and the two authored boxes do not overlap — which is
    /// the only thing that makes drawing both of them safe.
    #[test]
    fn the_amount_and_the_price_share_the_second_line_without_touching() {
        assert_eq!(SLOT_AMOUNT.1, SLOT_PRICE.1);
        assert!(
            SLOT_AMOUNT.0 + SLOT_AMOUNT.2 <= SLOT_PRICE.0,
            "the amount ends at {} and the price starts at {}",
            SLOT_AMOUNT.0 + SLOT_AMOUNT.2,
            SLOT_PRICE.0
        );
        // and it clears the icon socket the same way the name does
        assert!(SLOT_AMOUNT.0 >= SLOT_ICON_RIGHT);
        assert!(SLOT_AMOUNT.0 + SLOT_AMOUNT.2 <= CELL_W);
        assert!(SLOT_AMOUNT.1 + SLOT_AMOUNT.3 <= CELL_H);
    }

    /// Player report: a long name wrapped onto the amount and the price, and
    /// no row showed its item.
    #[test]
    fn a_long_name_keeps_to_its_line_and_the_row_shows_its_item() {
        const NAME: &str = "HP Recovery Potion (Small)";
        let mut potion = vec![String::from("0"); 161];
        potion[54] = "item\\etc\\hp_potion.ddj".into();
        let mut state = StallState {
            open: true,
            owner: true,
            slots: vec![None; STALL_SLOTS],
            ..default()
        };
        state.slots[0] = Some(StallRow {
            item: InventoryItem {
                slot: 0,
                rent: RentInfo::default(),
                ref_id: 4,
                data: ItemTypeData::Expendable {
                    stack_count: 50,
                    assimilation_prob: None,
                    mag_params: vec![],
                },
            },
            inventory_slot: 13,
            name: NAME.into(),
            quantity: 50,
            price: 100,
        });
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .insert_resource(FontAssets {
            one: Handle::default(),
            two: Handle::default(),
            three: Handle::default(),
            nine: Handle::default(),
        })
        .insert_resource(Tables {
            item_data: ClientItemData::from_data(ItemData([(4, test_row(potion))].into())),
            ..default()
        })
        .insert_resource(state);
        let world = app.world_mut();
        world.spawn((StallBoard, Node::default()));
        world
            .run_system_cached(refresh_stall_window)
            .expect("refresh_stall_window failed");

        let (x, y, ..) = slot_rect(0);
        let at = |(dx, dy, w, h)| abs_node((x + dx, y + dy, w, h), hud_scale());
        let mut texts = world.query::<(&Text, &TextLayout, &ChildOf)>();
        let (_, layout, line) = texts
            .iter(world)
            .find(|(text, ..)| text.0 == NAME)
            .expect("the name");
        assert_eq!(layout.linebreak, LineBreak::NoWrap);
        let line = world.get::<Node>(line.parent()).expect("the name's box");
        assert_eq!(line.overflow, Overflow::clip());
        assert_eq!(
            (line.left, line.width),
            (at(SLOT_NAME).left, at(SLOT_NAME).width)
        );

        let mut pictures = world.query::<(&Node, &ImageNode)>();
        assert!(pictures.iter(world).any(|(node, _)| *node == at(SLOT_ICON)));
    }
}
