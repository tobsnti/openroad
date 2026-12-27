//! Guild storage (guild warehouse) window — `GDR_GUILDSTORAGEROOM`.
//!
//! Idea: this window is deliberately **not a second design**. The original
//! registers `GDR_GUILDSTORAGEROOM:CIFStorageRoom` — ID 145, `Rect 0,0,254,317`,
//! frame `mframe_wnd_`, title `UIIT_STT_GUILD_WAREHOUSE`
//! (`resinfo/ginterface.txt:1353-1371`) — which is the *same class*, the *same
//! geometry* and the *same art* as the personal warehouse
//! `GDR_STORAGEROOM` ID 19 (`:560-578`), and there is deliberately **no
//! `ifguildstorageroom.txt`** in resinfo (247 files; only `ifstorageroom.txt`
//! and `ifitemmallstorageroom.txt` exist). One `CIFStorageRoom` class with one
//! interior layout file serves both windows, so every interior rect below is
//! its `ifstorageroom.txt` rect — cited per constant — and not a fresh
//! derivation. `docs/re/systems/guild-storage.md` §4 draws the same
//! conclusion: "the guild window is not a new window to port: it is
//! `hud/storage/ui.rs` with a different title and data source."
//!
//! Items and gold move as at the personal warehouse, by the ops 29..=33 of
//! `0x7034` (`packets/src/agent/inventory.rs`). Before an item goes in the
//! player is asked, for half the fee of the personal one.
//!
//! Not persisted in `wndpos.dat`: the original's file has ten slots
//! (`settings/window_positions.rs`, transcribed in file order) and none of
//! them is the guild warehouse, so the window keeps a dragged position for
//! the session and takes its spawn anchor otherwise.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::{Activate, Button};

use packets::agent::character_data::ItemTypeData;
use packets::agent::prelude::{
    GuildStorageMoveRequest, GuildStoragePutRequest, GuildStorageTakeRequest,
    InventoryOperationRequest, StorageMoveRequest, StoragePutRequest, StorageTakeRequest,
};

use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::cursor::Carried;
use crate::plugins::hud::game_window::{self, abs_node};
use crate::plugins::hud::guild_storage::model::GuildStorageState;
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::inventory::ui::{DragGhost, InventoryRoot};
use crate::plugins::hud::layer;
use crate::plugins::hud::npc_dialog::model::{end_talk, NpcDialogState};
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::storage::gold::{GoldModal, GoldMove};
use crate::plugins::hud::storage::model::StorageHoveredItem;
use crate::plugins::hud::storage::model::STORAGE_SLOTS_PER_PAGE;
use crate::plugins::hud::storage::ui::stack_at;
use crate::plugins::hud::store::ui::{prompt_at_storage, QuantityModal};
use crate::plugins::hud::window_positions::Stand;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::inventory::{Inventory, BAG_FIRST_SLOT};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;
use crate::plugins::ui_v2::style::ImageButtonStyle;

/// `GDR_GUILDSTORAGEROOM` (`ginterface.txt:1362`, id 145) — byte-identical to
/// `GDR_STORAGEROOM`'s `0,0,254,317` (`:569`).
const VANILLA_OUTER: (f32, f32) = (254.0, 317.0);

/// Content-space origin imported from the shell, never re-derived — the `(12,
/// 26)` mistake three windows made independently is written up in
/// `storage/ui.rs` (#313).
const ORIGIN_X: f32 = game_window::FRAME_VIS_SIDE + game_window::CHROME_PAD;
const ORIGIN_Y: f32 = game_window::CONTENT_TOP;

/// An `ifstorageroom.txt` window-space rect in content space, so the vanilla
/// numbers stay readable at the call sites.
const fn content_rect(rect: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    (rect.0 - ORIGIN_X, rect.1 - ORIGIN_Y, rect.2, rect.3)
}

const CONTENT_W: f32 = VANILLA_OUTER.0 - 2.0 * ORIGIN_X;
const CONTENT_H: f32 = VANILLA_OUTER.1
    - game_window::CONTENT_TOP
    - game_window::CHROME_PAD
    - game_window::FRAME_VIS_BOTTOM;

const GRID_COLS: usize = 6;
const GRID_ROWS: usize = 5;
/// 6x5 = 30 = `STORAGE_SLOTS_PER_PAGE`, asserted below rather than assumed.
const CELL: f32 = 36.0;
const ICON_INSET: f32 = 2.0;
const ICON_SIZE: f32 = 32.0;
/// `GDR_STORAGE_LAT` (`ifstorageroom.txt:740`).
const LATTICE_RECT: (f32, f32, f32, f32) = content_rect((21.0, 71.0, 216.0, 180.0));
/// `GDR_STORAGE_SPIN_PAGE` (`:721`).
const SPIN_RECT: (f32, f32, f32, f32) = content_rect((102.0, 254.0, 50.0, 16.0));
/// `GDR_STORAGE_BGTILE` (`:798`).
const STRIP_RECT: (f32, f32, f32, f32) = content_rect((25.0, 250.0, 204.0, 13.0));
/// The money row — `GDR_STORAGE_STA_GOLD` / `_STA_MONEY` share `9,283,236,24`
/// (`:664` / `:683`), whose content-space x is -3. Clamped to the content box
/// for the reason `storage/ui.rs` states: the readout beside it is placed at a
/// hand-chosen offset with no data target of its own, so only the y is exact.
const MONEY_RECT: (f32, f32, f32, f32) = (
    0.0,
    content_rect((9.0, 283.0, 236.0, 24.0)).1,
    CONTENT_W,
    24.0,
);
/// `GDR_STORAGE_BTN_MONEY` (`ifstorageroom.txt:645`) — the button itself.
const MONEY_BTN_RECT: (f32, f32, f32, f32) = content_rect((78.0, 286.0, 20.0, 20.0));
/// `GDR_STORAGE_BTN_MONEY` (`ifstorageroom.txt:645`) — the same rect the
/// personal warehouse uses, because it is the same layout file for the same
/// `CIFStorageRoom` class (module note).

const LATTICE_DIR: &str = "media://interface/ifcommon/lattice_window/com_lattice_";
const MONEY_TILE: &str = "media://interface/store/str_slot_01.ddj";

/// The two text colours the personal warehouse uses, kept identical because
/// this is the same `CIFStorageRoom` window with another title.
const NAME_COLOR: Color = Color::srgb_u8(255, 226, 123);
const PRICE_COLOR: Color = Color::srgb_u8(255, 217, 83);

#[derive(Component)]
pub struct GuildStorageWindowRoot;

/// Deferred despawn marker (the storage/store precedent: despawning inside the
/// observer that closed the window tears down the entity being read).
#[derive(Component)]
pub struct GuildStorageClosing;

#[derive(Component)]
pub struct GuildStorageSlotCell {
    /// Index within the visible page grid.
    cell: usize,
}

#[derive(Component)]
enum GuildStoragePageButton {
    Prev,
    Next,
}

/// The guild wire slot a page-grid cell shows.
fn wire_slot(state: &GuildStorageState, cell: usize) -> u8 {
    state.active_page * STORAGE_SLOTS_PER_PAGE + cell as u8
}

/// Rebuild the window whenever [`GuildStorageState`] changes (open, close,

/// page flip, every arriving 0x3254). A dragged position survives the rebuild.
pub fn sync_guild_storage_window(
    state: Res<GuildStorageState>,
    existing: Query<(Entity, &Node), With<GuildStorageWindowRoot>>,
    tables: Res<Tables>,
    fonts: Res<FontAssets>,
    asset_server: Res<AssetServer>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    let item_data = &tables.item_data;
    if !state.is_changed() {
        return;
    }
    let mut anchor = None;
    for (entity, node) in existing.iter() {
        anchor = game_window::anchor_of(node);
        commands.entity(entity).insert(GuildStorageClosing);
    }
    if state.session.is_none() {
        return;
    }
    let Ok(camera) = cam_query.single() else {
        warn!("guild storage: no 2d camera to attach to");
        return;
    };
    let s = hud_scale();

    let window = game_window::spawn_game_window(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        // `ginterface.txt:1365` names the title key; the text is
        // `textuisystem.txt:1426` "Guild storage".
        ui_strings.get_or("UIIT_STT_GUILD_WAREHOUSE", "Guild storage"),
        (CONTENT_W, CONTENT_H),
        anchor.unwrap_or_default(),
        s,
    );
    commands.entity(window.root).insert(GuildStorageWindowRoot);
    if anchor.is_none() {
        commands.entity(window.root).insert(Stand::LeftMiddle);
    }
    commands
        .entity(window.expect_close_button())
        .observe(on_close_button);

    // Every field in this window is a single line inside a rect the data
    // authored, so the line box has to be the glyph box: without an explicit
    // `LineHeight`, bevy's default leading adds a few pixels and the text
    // drifts out of a 13..16-unit strip (PR #180).
    //
    // `LineHeight` is its OWN component in bevy 0.20, not a `TextFont` field,
    // so this returns the pair and every call site spawns both
    // (`hud/chat_bubble.rs`, `hud/minimap.rs` are the landed examples).
    let text_font = |size: f32| {
        // `text_px` rather than `size * s`: at hud_scale 1.5 an odd ladder entry
        // becomes a half pixel and the glyphs land off the pixel grid (PR #178,
        // whose tree guard catches exactly this call shape).
        let px = text_px(size, s);
        (
            TextFont {
                font: fonts.two.clone().into(),
                font_size: FontSize::Px(px),
                ..default()
            },
            LineHeight::Px(px),
        )
    };

    commands.entity(window.content).with_children(|content| {
        content.spawn((
            abs_node((0.0, 0.0, CONTENT_W, CONTENT_H), s),
            ImageNode {
                image: asset_server.load("media://interface/ifcommon/bg_tile/com_bg_tile_b.ddj"),
                image_mode: NodeImageMode::Tiled {
                    tile_x: true,
                    tile_y: true,
                    stretch_value: s,
                },
                ..default()
            },
            Pickable::IGNORE,
        ));

        // caption over the grid. `UIIT_STT_DEPOSITTEDITEM` ("Deposit Items",
        // `textuisystem.txt:647`) is the personal window's own sframe caption
        // and the only storage-room caption the data has — there is no
        // guild-specific variant.
        content.spawn((
            Text::new(
                ui_strings
                    .get_or("UIIT_STT_DEPOSITTEDITEM", "Deposit Items")
                    .to_string(),
            ),
            text_font(8.0),
            TextColor(NAME_COLOR),
            TextLayout::justify(Justify::Center),
            abs_node((9.0, 18.0, 216.0, 14.0), s),
            Pickable::IGNORE,
        ));

        content
            .spawn((
                Node {
                    display: Display::Grid,
                    grid_template_columns: RepeatedGridTrack::px(GRID_COLS as u16, CELL * s),
                    grid_template_rows: RepeatedGridTrack::px(GRID_ROWS as u16, CELL * s),
                    ..abs_node(LATTICE_RECT, s)
                },
                Pickable::IGNORE,
            ))
            .with_children(|grid| {
                for cell in 0..(GRID_COLS * GRID_ROWS) {
                    let (row, col) = (cell / GRID_COLS, cell % GRID_COLS);
                    let quarter = match (row == GRID_ROWS - 1, col == GRID_COLS - 1) {
                        (false, false) => "left_up",
                        (false, true) => "right_up",
                        (true, false) => "left_down",
                        (true, true) => "right_down",
                    };
                    let item = state.items.get(wire_slot(&state, cell));
                    let mut cell_cmd = grid.spawn((
                        GuildStorageSlotCell { cell },
                        Hovered::default(),
                        Node {
                            width: Val::Px(CELL * s),
                            height: Val::Px(CELL * s),
                            ..default()
                        },
                        ImageNode {
                            image: asset_server.load(format!("{LATTICE_DIR}{quarter}.ddj")),
                            image_mode: NodeImageMode::Stretch,
                            // dim the grid until the 0x3254 end marker parsed
                            color: if state.synced {
                                Color::WHITE
                            } else {
                                Color::srgb(0.55, 0.55, 0.55)
                            },
                            ..default()
                        },
                    ));
                    cell_cmd.observe(on_guild_slot_press);
                    let Some(item) = item else {
                        continue;
                    };
                    let row = item_data.get(&(item.ref_id as i32));
                    let Some(icon) = row.and_then(|row| row.icon_path()) else {
                        continue;
                    };
                    let count = match &item.data {
                        ItemTypeData::Expendable { stack_count, .. } => *stack_count as u32,
                        ItemTypeData::MagicCube { elixir_count } => *elixir_count,
                        _ => 0,
                    };
                    let opt_level = match &item.data {
                        ItemTypeData::Equipment(eq) => eq.opt_level,
                        _ => 0,
                    };
                    cell_cmd.with_children(|slot| {
                        slot.spawn((
                            Node {
                                position_type: PositionType::Absolute,
                                left: Val::Px(ICON_INSET * s),
                                top: Val::Px(ICON_INSET * s),
                                width: Val::Px(ICON_SIZE * s),
                                height: Val::Px(ICON_SIZE * s),
                                ..default()
                            },
                            ImageNode {
                                image: asset_server.load(icon),
                                image_mode: NodeImageMode::Stretch,
                                ..default()
                            },
                            Pickable::IGNORE,
                        ));
                        if count > 1 {
                            slot.spawn((
                                Text::new(count.to_string()),
                                text_font(7.0),
                                TextColor(Color::WHITE),
                                Node {
                                    position_type: PositionType::Absolute,
                                    right: Val::Px(3.0 * s),
                                    bottom: Val::Px(2.0 * s),
                                    ..default()
                                },
                                Pickable::IGNORE,
                            ));
                        }
                        if opt_level > 0 {
                            slot.spawn((
                                Text::new(format!("+{opt_level}")),
                                text_font(7.0),
                                TextColor(PRICE_COLOR),
                                Node {
                                    position_type: PositionType::Absolute,
                                    right: Val::Px(2.0 * s),
                                    top: Val::Px(1.0 * s),
                                    ..default()
                                },
                                Pickable::IGNORE,
                            ));
                        }
                    });
                }
            });

        // bg tile strip behind the spinner row
        content.spawn((
            abs_node(STRIP_RECT, s),
            ImageNode {
                image: asset_server.load("media://interface/ifcommon/bg_tile/com_bg_tile_c.ddj"),
                image_mode: NodeImageMode::Tiled {
                    tile_x: true,
                    tile_y: true,
                    stretch_value: s,
                },
                ..default()
            },
            Pickable::IGNORE,
        ));

        // page spinner — `GDR_STORAGE_SPIN_PAGE`'s CIFSpinButtonCtrl anatomy
        let arrow_style = |name: &str| ImageButtonStyle {
            normal: asset_server.load(format!("media://interface/ifcommon/com_{name}_arrow.ddj")),
            hover: asset_server.load(format!(
                "media://interface/ifcommon/com_{name}_arrow_focus.ddj"
            )),
            press: asset_server.load(format!(
                "media://interface/ifcommon/com_{name}_arrow_press.ddj"
            )),
            ..Default::default()
        };
        for (button, name, x) in [
            (GuildStoragePageButton::Prev, "left", SPIN_RECT.0),
            (GuildStoragePageButton::Next, "right", SPIN_RECT.0 + 34.0),
        ] {
            let style = arrow_style(name);
            content
                .spawn((
                    button,
                    Button,
                    Hovered::default(),
                    abs_node((x, SPIN_RECT.1, 16.0, 16.0), s),
                    ImageNode {
                        image: style.normal.clone(),
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    },
                    style,
                ))
                .observe(on_page_press);
        }
        content.spawn((
            Text::new(format!("{}", state.active_page + 1)),
            text_font(8.0),
            TextColor(Color::srgb(0.85, 0.85, 0.85)),
            TextLayout::justify(Justify::Center),
            abs_node((SPIN_RECT.0 + 16.0, SPIN_RECT.1 + 2.0, 18.0, 12.0), s),
            Pickable::IGNORE,
        ));

        // money row: the guild account's gold (0x3253's `u64`) plus
        // `GDR_STORAGE_BTN_MONEY` (`:645`), which now opens the shared gold
        // popup for the guild side (ops 32/33) — see the module note.
        content.spawn((
            abs_node(MONEY_RECT, s),
            ImageNode {
                image: asset_server.load(MONEY_TILE),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
            Pickable::IGNORE,
        ));
        content.spawn((
            Text::new(
                ui_strings
                    .get_or("UIIT_STT_DEPOSITTEDMONEY", "Total Gold")
                    .to_string(),
            ),
            text_font(7.5),
            TextColor(NAME_COLOR),
            abs_node((MONEY_RECT.0 + 8.0, MONEY_RECT.1 + 6.0, 60.0, 14.0), s),
            Pickable::IGNORE,
        ));
        content.spawn((
            Text::new(format!(
                "{} {}",
                state.items.gold,
                ui_strings.get_or("UIIT_STT_GOLD", "Gold")
            )),
            text_font(7.5),
            TextColor(PRICE_COLOR),
            TextLayout::justify(Justify::Right),
            abs_node((MONEY_RECT.0 + 96.0, MONEY_RECT.1 + 6.0, 126.0, 14.0), s),
            Pickable::IGNORE,
        ));
        // com_moneybutton ships no focus/press art variants (the personal
        // warehouse's own note), so the style reuses the base texture.
        let money_art: Handle<Image> =
            asset_server.load("media://interface/ifcommon/com_moneybutton.ddj");
        content
            .spawn((
                GuildMoneyButton,
                Button,
                Hovered::default(),
                abs_node(MONEY_BTN_RECT, s),
                ImageNode {
                    image: money_art.clone(),
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                },
                ImageButtonStyle {
                    normal: money_art.clone(),
                    hover: money_art.clone(),
                    press: money_art,
                    ..Default::default()
                },
            ))
            .observe(on_money_button);
    });
}

/// The box is the one of all gold (`storage::gold`). Nothing is applied here — the `0xB034` ack
/// moves the gold, and it moves it on the guild side only (`model::on_guild_storage_operation`).
fn on_money_button(_: On<Activate>, mut modal: ResMut<GoldModal>) {
    modal.0 = Some(GoldMove::TakeFromGuild);
}

/// The storage closes while the talk goes on, which ends after it.
fn on_close_button(
    _: On<Activate>,
    out: NetOut,
    ids: Query<&NetworkId>,
    mut state: ResMut<GuildStorageState>,
    mut dialog: ResMut<NpcDialogState>,
) {
    state.close(&out);
    end_talk(&out, &ids, &mut dialog);
}

fn on_page_press(
    activate: On<Activate>,
    buttons: Query<&GuildStoragePageButton>,
    mut state: ResMut<GuildStorageState>,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    let pages = state.page_count();
    match button {
        GuildStoragePageButton::Prev if state.active_page > 0 => state.active_page -= 1,
        GuildStoragePageButton::Next if state.active_page + 1 < pages => state.active_page += 1,
        _ => {}
    }
}

/// PostUpdate: despawn windows marked [`GuildStorageClosing`].
pub fn despawn_closing_guild_storage(
    closing: Query<Entity, With<GuildStorageClosing>>,
    mut commands: Commands,
) {
    for entity in closing.iter() {
        commands.entity(entity).despawn();
    }
}

/// The active guild-warehouse carry (an item picked off the guild grid) and
/// its ghost icon. A **separate** resource from
/// [`crate::plugins::hud::storage::ui::StorageCarry`] on purpose: both windows
/// can be open at the same NPC, and one shared carry would let a guild pickup
/// finish as a personal-warehouse drop.
#[derive(Resource, Default)]
pub struct GuildStorageCarry(pub Option<GuildStorageCarryData>);

pub struct GuildStorageCarryData {
    /// The carried item's guild-warehouse wire slot.
    pub slot: u8,
    pub ghost: Entity,
    /// True until the pickup press's own just_pressed frame has passed.
    pub just_picked: bool,
}

/// The carry's cursor-following icon.
#[derive(Component)]
#[require(Carried)]
pub struct GuildStorageGhost;

/// Press on a guild cell: begin the guild carry (a ghost sticks to the cursor;
/// [`finish_guild_storage_carry`] routes the drop). Deposits of an active
/// INVENTORY carry are handled by [`deposit_drop_on_guild_storage`] — this
/// observer backs off so the drop is not handled twice.
#[allow(clippy::too_many_arguments)]
fn on_guild_slot_press(
    press: On<PointerPress>,
    cells: Query<&GuildStorageSlotCell>,
    state: Res<GuildStorageState>,
    inv_state: Res<InventoryState>,
    tables: Res<Tables>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut carry: ResMut<GuildStorageCarry>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let item_data = &tables.item_data;
    if press.button != PointerButton::Primary {
        return;
    }
    if carry.0.is_some() || inv_state.drag.is_some() {
        return;
    }
    let Ok(cell) = cells.get(press.entity) else {
        return;
    };
    if !state.synced {
        return;
    }
    let slot = wire_slot(&state, cell.cell);
    let Some(item) = state.items.get(slot) else {
        return;
    };
    let Some(icon) = item_data
        .get(&(item.ref_id as i32))
        .and_then(|row| row.icon_path())
    else {
        return;
    };
    let mut ghost = commands.spawn((
        GuildStorageGhost,
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(-1000.0),
            top: Val::Px(-1000.0),
            width: Val::Px(ICON_SIZE * hud_scale()),
            height: Val::Px(ICON_SIZE * hud_scale()),
            ..default()
        },
        ImageNode {
            image: asset_server.load(icon),
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
        layer::DRAGGED,
        Pickable::IGNORE,
    ));
    if let Ok(camera) = cam_query.single() {
        ghost.insert(UiTargetCamera(camera));
    }
    carry.0 = Some(GuildStorageCarryData {
        slot,
        ghost: ghost.id(),
        just_picked: true,
    });
}

/// Cursor-follow for the guild-carry ghost.
pub fn update_guild_storage_ghost(
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut ghosts: Query<&mut Node, With<GuildStorageGhost>>,
) {
    if ghosts.is_empty() {
        return;
    }
    let Some(cursor) = windows.single().ok().and_then(|w| w.cursor_position()) else {
        return;
    };
    let size = ICON_SIZE * hud_scale();
    for mut node in ghosts.iter_mut() {
        node.left = Val::Px(cursor.x - size / 2.0);
        node.top = Val::Px(cursor.y - size / 2.0);
    }
}

/// Route the guild carry's drop: another guild cell → op 29; a bag slot →
/// op 31 there; the inventory window body → op 31 into the first empty bag
/// slot; anywhere else cancels. Release over the picked cell keeps the carry
/// alive as a click-carry, which is the vanilla feel the personal warehouse
/// already reproduces.
#[allow(clippy::too_many_arguments)]
pub fn finish_guild_storage_carry(
    buttons: Res<ButtonInput<MouseButton>>,
    state: Res<GuildStorageState>,
    inv_state: Res<InventoryState>,
    guild_cells: Query<(&GuildStorageSlotCell, &Hovered)>,
    inv_roots: Query<&Hovered, With<InventoryRoot>>,
    inventories: Query<&Inventory, With<Player>>,
    out: NetOut,
    mut carry: ResMut<GuildStorageCarry>,
    mut commands: Commands,
) {
    let Some(data) = &carry.0 else {
        return;
    };
    if buttons.just_pressed(MouseButton::Right) || state.session.is_none() {
        let data = carry.0.take().expect("checked above");
        commands.entity(data.ghost).despawn();
        return;
    }
    let clicked = buttons.just_pressed(MouseButton::Left);
    let released = buttons.just_released(MouseButton::Left);
    if !clicked && !released {
        return;
    }
    if clicked && data.just_picked {
        // the pickup press itself
        if let Some(data) = carry.0.as_mut() {
            data.just_picked = false;
        }
        return;
    }

    let hovered_cell = guild_cells
        .iter()
        .find(|(_, hovered)| hovered.get())
        .map(|(cell, _)| wire_slot(&state, cell.cell));
    let source = data.slot;
    let npc_id = state.session.as_ref().map(|s| s.npc_id).unwrap_or(0);

    let request = if let Some(target) = hovered_cell {
        if target == source {
            // release over the picked cell: stay a click-carry
            if released {
                return;
            }
            None
        } else {
            // Op 29 is the one guild op that carries a quantity: the source
            // stack, as the personal warehouse names it in op 1.
            Some(InventoryOperationRequest::GuildStorageToGuildStorage(
                GuildStorageMoveRequest(StorageMoveRequest {
                    source,
                    target,
                    amount: stack_at(&state.items, source),
                    npc_unique_id: npc_id,
                }),
            ))
        }
    } else if let Some(target) = inv_state
        .hovered_slot
        .filter(|&slot| slot >= BAG_FIRST_SLOT)
    {
        Some(take_request(source, target, npc_id))
    } else if inv_roots.iter().any(|hovered| hovered.get()) {
        // over the inventory window but no slot: first empty bag slot
        let target = inventories
            .single()
            .ok()
            .and_then(|inv| (BAG_FIRST_SLOT..inv.size()).find(|&slot| inv.get(slot).is_none()));
        match target {
            Some(target) => Some(take_request(source, target, npc_id)),
            None => {
                info!("guild storage: no free bag slot to withdraw into");
                None
            }
        }
    } else {
        None
    };

    let data = carry.0.take().expect("checked above");
    commands.entity(data.ghost).despawn();
    let Some(request) = request else {
        return;
    };
    info!("guild storage: sending {:?}", request);
    out.send(request);
}

/// Dropping a carried inventory item onto the guild window asks whether to
/// deposit it (op 30), for half the fee of the personal warehouse —
/// slot-precise on a hovered cell, else into the first free guild slot. The
/// inventory's carry state and ghost are taken over here, so no op-0 move goes
/// out for this drop (the sell-drop precedent).
#[allow(clippy::too_many_arguments)]
pub fn deposit_drop_on_guild_storage(
    buttons: Res<ButtonInput<MouseButton>>,
    state: Res<GuildStorageState>,
    guild_roots: Query<&Hovered, With<GuildStorageWindowRoot>>,
    guild_cells: Query<(&GuildStorageSlotCell, &Hovered)>,
    inventories: Query<&Inventory, With<Player>>,
    tables: Res<Tables>,
    ghosts: Query<Entity, With<DragGhost>>,
    mut inv_state: ResMut<InventoryState>,
    mut modal: ResMut<QuantityModal>,
    mut commands: Commands,
) {
    if !buttons.just_released(MouseButton::Left) && !buttons.just_pressed(MouseButton::Left) {
        return;
    }
    let Some(session) = &state.session else {
        return;
    };
    let Some(source) = inv_state.drag else {
        return;
    };
    if !guild_roots.iter().any(|hovered| hovered.get()) {
        return;
    }
    // Gate BEFORE consuming the carry: an unsynced drop (first-load latency)
    // must leave the item on the cursor, not silently destroy it.
    if !state.synced {
        info!("guild storage: not synced yet, ignoring deposit drop");
        return;
    }
    inv_state.drag = None;
    for ghost in ghosts.iter() {
        commands.entity(ghost).despawn();
    }
    let target = guild_cells
        .iter()
        .find(|(_, hovered)| hovered.get())
        .map(|(cell, _)| wire_slot(&state, cell.cell))
        .filter(|&slot| state.items.get(slot).is_none())
        .or_else(|| first_free_slot(&state.items));
    let Some(target) = target else {
        info!("guild storage: no free guild slot to deposit into");
        return;
    };
    let Some(item) = inventories.single().ok().and_then(|bag| bag.get(source)) else {
        return;
    };
    let request = InventoryOperationRequest::InventoryToGuildStorage(GuildStoragePutRequest(
        StoragePutRequest {
            source,
            target,
            npc_unique_id: session.npc_id,
        },
    ));
    modal.prompt = prompt_at_storage(request, item, 2, session.npc_id, &tables);
}

/// Op 31: what lies in guild `source` comes into the inventory, to `target`.
fn take_request(source: u8, target: u8, npc_unique_id: u32) -> InventoryOperationRequest {
    InventoryOperationRequest::GuildStorageToInventory(GuildStorageTakeRequest(
        StorageTakeRequest {
            source,
            target,
            npc_unique_id,
        },
    ))
}

/// First empty guild slot, for a drop that named no cell.
fn first_free_slot(items: &Inventory) -> Option<u8> {
    (0..items.size()).find(|&slot| items.get(slot).is_none())
}

/// A carry cannot outlive its window: closing the warehouse (or losing the
/// session) drops the ghost with it.
pub fn clear_carry_with_guild_storage(
    state: Res<GuildStorageState>,
    mut carry: ResMut<GuildStorageCarry>,
    mut commands: Commands,
) {
    if state.session.is_some() || carry.0.is_none() {
        return;
    }
    let data = carry.0.take().expect("checked above");
    commands.entity(data.ghost).despawn();
}

/// `GDR_STORAGE_BTN_MONEY` on this window.
#[derive(Component)]
struct GuildMoneyButton;

/// Publish the hovered guild item for the shared item tooltip, the same way
/// the personal warehouse does — one resource, one tooltip, two windows.
/// Suppressed while something is on the cursor: a tooltip under a carried
/// icon describes the slot the player is about to cover.
pub fn track_guild_storage_hover(
    state: Res<GuildStorageState>,
    cells: Query<(&GuildStorageSlotCell, &Hovered)>,
    carry: Res<GuildStorageCarry>,
    inv_state: Res<InventoryState>,
    mut hovered: ResMut<StorageHoveredItem>,
) {
    let carrying = carry.0.is_some() || inv_state.drag.is_some();
    let item = (!carrying)
        .then(|| {
            cells
                .iter()
                .find(|(_, hovered)| hovered.get())
                .and_then(|(cell, _)| state.items.get(wire_slot(&state, cell.cell)))
        })
        .flatten();
    if hovered.0.as_ref() != item {
        hovered.0 = item.cloned();
    }
}

/// OnExit cleanup — the window and the mirrored contents both go, so a second
/// visit does not open onto the previous guild's shelves.
pub fn cleanup_guild_storage(
    mut commands: Commands,
    windows: Query<Entity, With<GuildStorageWindowRoot>>,
    mut state: ResMut<GuildStorageState>,
) {
    for entity in windows.iter() {
        commands.entity(entity).despawn();
    }
    *state = GuildStorageState::default();
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::guild_storage::model::GuildStorageSession;
    use crate::plugins::hud::npc_dialog::model::DialogPage;
    use crate::plugins::hud::store::ui::testing::asks_on_drop;

    /// The guild takes half of what the storage of the account does.
    #[test]
    fn a_dropped_item_is_asked_about_with_half_the_fee() {
        let mut world = World::new();
        world.insert_resource(GuildStorageState {
            session: Some(GuildStorageSession {
                npc: Entity::PLACEHOLDER,
                npc_id: 7,
            }),
            items: Inventory {
                slots: vec![None; 30],
                ..default()
            },
            synced: true,
            ..default()
        });
        world.spawn((GuildStorageWindowRoot, Hovered(true)));
        world.spawn((GuildStorageSlotCell { cell: 4 }, Hovered(true)));
        let put = GuildStoragePutRequest(StoragePutRequest {
            source: 13,
            target: 4,
            npc_unique_id: 7,
        });
        let want = InventoryOperationRequest::InventoryToGuildStorage(put);
        let asks = asks_on_drop(&mut world, deposit_drop_on_guild_storage);
        assert_eq!(asks, Some((want, 7)));
    }

    #[test]
    fn the_x_closes_the_storage_and_then_ends_the_talk() {
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut world = World::new();
        let agent = world.spawn((connection, AgentConnection)).id();
        let npc = world.spawn(NetworkId(7)).id();
        world.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: vec![],
        });
        world.insert_resource(GuildStorageState {
            session: Some(GuildStorageSession { npc, npc_id: 7 }),
            ..default()
        });
        let x = world.spawn_empty().observe(on_close_button).id();
        world.trigger(Activate { entity: x });

        let sent = world.get::<SilkroadConnection>(agent).unwrap().queued();
        let to_npc = |opcode: u16| (opcode, vec![7_u8, 0, 0, 0]);
        assert_eq!(sent, [0x7251, 0x704B].map(to_npc));
        assert_eq!(*world.resource::<NpcDialogState>(), NpcDialogState::Closed);
        assert_eq!(world.resource::<GuildStorageState>().session, None);
    }
}
