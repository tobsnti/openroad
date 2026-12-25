//! Storage (warehouse) window layout + deposit/withdraw interaction.
//!
//! Idea: transcribed from `resinfo/ifstorageroom.txt` + ginterface's
//! `GDR_STORAGEROOM` (a 254x317 mframe window): a 6x5 com_lattice slot grid
//! (32px slots on a 36px pitch — the store/inventory lattice anatomy), a page
//! spinner, and the money row ("Total Gold" tile + stored gold + the
//! com_moneybutton opening the gold deposit/withdraw popup). The window is
//! rebuilt from `StorageState` on every change (open, close, page, every
//! applied ack; a dragged position survives) inside the shared `game_window`
//! chrome. Items move with the vanilla carries: dropping an inventory carry
//! on the window deposits (slot-precise on a cell, else first free slot,
//! fee applied silently server-side), picking a storage item up and dropping
//! it on the inventory withdraws, dropping it on another storage cell moves
//! within storage. All of it is sent as 0x7034 storage ops and applied
//! server-confirmed only (model.rs).

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{EditableText, EditableTextFilter, TextCursorStyle};
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::{Activate, Button, SelectAllOnFocus, TextInput};

use packets::agent::character_data::ItemTypeData;
use packets::agent::prelude::{
    CloseTalkRequest, InventoryOperationRequest, StorageGoldPutRequest, StorageGoldTakeRequest,
    StorageMoveRequest, StoragePutRequest, StorageTakeRequest,
};

use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::cursor::Carried;
use crate::plugins::hud::exchange::model::{ExchangeSession, ExchangeState};
use crate::plugins::hud::exchange::offer;
use crate::plugins::hud::game_window::{self, abs_node};
use crate::plugins::hud::guild_storage::model::GuildStorageState;
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::inventory::ui::{DragGhost, InventoryRoot};
use crate::plugins::hud::layer;
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::storage::model::{
    PendingStorageOp, StorageHoveredItem, StorageOp, StorageState, STORAGE_SLOTS_PER_PAGE,
};
use crate::plugins::hud::window_positions::{PersistedWindow, Stand};
use crate::plugins::net::inventory::{Inventory, BAG_FIRST_SLOT};
use crate::plugins::player::Player;
use crate::plugins::settings::window_positions::WndPosSlot;
use crate::plugins::textdata::Tables;
use crate::plugins::ui_v2::style::ImageButtonStyle;

/// `GDR_STORAGEROOM` (`ginterface.txt:569`, id 19), the vanilla outer window.
const VANILLA_OUTER: (f32, f32) = (254.0, 317.0);

/// Content-space origin, taken from the shell's own exports rather than
/// re-derived. A hand-derived `(12, 26)` used to live here and put every
/// element 10px low while making `CONTENT_H` 26px too tall; three windows
/// independently produced that same wrong `26`, so the rule is to import the
/// pair, never to subtract a fresh number (#313).
const ORIGIN_X: f32 = game_window::FRAME_VIS_SIDE + game_window::CHROME_PAD;
const ORIGIN_Y: f32 = game_window::CONTENT_TOP;

/// An `ifstorageroom.txt` window-space rect in content space. Keeping the
/// vanilla numbers at the call sites means every constant below is checkable
/// against the data file by eye.
const fn content_rect(rect: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    (rect.0 - ORIGIN_X, rect.1 - ORIGIN_Y, rect.2, rect.3)
}

// The inverse of `game_window::outer_size`; the test below pins the two
// together against `VANILLA_OUTER`.
const CONTENT_W: f32 = VANILLA_OUTER.0 - 2.0 * ORIGIN_X;
const CONTENT_H: f32 = VANILLA_OUTER.1
    - game_window::CONTENT_TOP
    - game_window::CHROME_PAD
    - game_window::FRAME_VIS_BOTTOM;

const GRID_COLS: usize = 6;
const GRID_ROWS: usize = 5;
const CELL: f32 = 36.0;
const ICON_INSET: f32 = 2.0;
const ICON_SIZE: f32 = 32.0;
/// `GDR_STORAGE_LAT` (`ifstorageroom.txt:740`).
const LATTICE_RECT: (f32, f32, f32, f32) = content_rect((21.0, 71.0, 216.0, 180.0));
/// `GDR_STORAGE_SPIN_PAGE` (`:721`).
const SPIN_RECT: (f32, f32, f32, f32) = content_rect((102.0, 254.0, 50.0, 16.0));
/// `GDR_STORAGE_BGTILE` (`:798`).
const STRIP_RECT: (f32, f32, f32, f32) = content_rect((25.0, 250.0, 204.0, 13.0));
/// The money row — `GDR_STORAGE_STA_GOLD` and `_STA_MONEY` share the rect
/// `9,283,236,24`, whose content-space x is -3. This one keeps the pre-existing
/// clamp to `(0, CONTENT_W)` and only takes the corrected y. Not because
/// anything would clip — the shell's content node is auto-sized with default
/// `Overflow`, so children may overhang, and both this row and the vanilla
/// original do reach past the content box into the frame's bottom band. It is
/// clamped because the gold readout below is placed at a hand-chosen
/// `MONEY_RECT.0 + 96`, with no data-verified target of its own, so moving the
/// row's origin would shift text that has nothing to be verified against.
const MONEY_RECT: (f32, f32, f32, f32) = (
    0.0,
    content_rect((9.0, 283.0, 236.0, 24.0)).1,
    CONTENT_W,
    24.0,
);
/// `GDR_STORAGE_BTN_MONEY` (`:645`).
const MONEY_BTN_RECT: (f32, f32, f32, f32) = content_rect((78.0, 286.0, 20.0, 20.0));

const LATTICE_DIR: &str = "media://interface/ifcommon/lattice_window/com_lattice_";
const MONEY_TILE: &str = "media://interface/store/str_slot_01.ddj";

const NAME_COLOR: Color = Color::srgb_u8(255, 226, 123);
const PRICE_COLOR: Color = Color::srgb_u8(255, 217, 83);

#[derive(Component)]
pub struct StorageWindowRoot;

/// Deferred despawn marker, same trick as the store window.
#[derive(Component)]
pub struct StorageClosing;

#[derive(Component)]
pub struct StorageSlotCell {
    /// Index within the visible page grid.
    cell: usize,
}

#[derive(Component)]
enum StoragePageButton {
    Prev,
    Next,
}

#[derive(Component)]
struct MoneyButton;

/// The active storage carry (an item picked up from the storage grid) and
/// its ghost icon. Lives outside [`StorageState`] so cursor bookkeeping never
/// rebuilds the window (the store-carry precedent).
#[derive(Resource, Default)]
pub struct StorageCarry(pub Option<StorageCarryData>);

pub struct StorageCarryData {
    /// The carried item's storage wire slot.
    pub slot: u8,
    pub ghost: Entity,
    /// True until the pickup press's own just_pressed frame has passed.
    pub just_picked: bool,
}

/// The carry's cursor-following icon.
#[derive(Component)]
#[require(Carried)]
pub struct StorageGhost;

/// Which window the gold popup is acting for.
///
/// One popup rather than a copy per window: the two warehouses differ only in
/// which state holds the stored total and which pair of `0x7034` ops the
/// buttons send (11/12 against 32/33), and a trade has one op, 13.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GoldTarget {
    #[default]
    Storage,
    GuildStorage,
    /// Our side of a trade.
    Exchange,
}

/// The gold deposit/withdraw popup behind the money button.
#[derive(Resource, Default)]
pub struct GoldModal {
    pub open: bool,
    pub target: GoldTarget,
}

impl GoldModal {
    /// Open the popup for one window. The target is set together with the
    /// flag so a popup can never be open against the window that did not ask
    /// for it.
    pub fn open_for(&mut self, target: GoldTarget) {
        self.open = true;
        self.target = target;
    }
}

/// The typed amount, parsed from the input every frame (empty = 0).
#[derive(Resource, Default)]
pub struct GoldAmount(pub u64);

#[derive(Component)]
pub struct GoldModalRoot;

#[derive(Component)]
pub struct GoldAmountInput;

#[derive(Component, Clone, Copy)]
enum GoldModalButton {
    Deposit,
    Withdraw,
    /// All the gold we offer in a trade.
    Offer,
    Cancel,
}

/// The storage wire slot a page-grid cell shows.
fn wire_slot(state: &StorageState, cell: usize) -> u8 {
    state.active_page * STORAGE_SLOTS_PER_PAGE + cell as u8
}

/// Rebuild the storage window whenever the state changes.
#[allow(clippy::too_many_arguments)]
pub fn sync_storage_window(
    state: Res<StorageState>,
    existing: Query<(Entity, &Node), With<StorageWindowRoot>>,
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
    // page flips + applied acks rebuild the window — keep a dragged position
    let mut anchor = None;
    for (entity, node) in existing.iter() {
        anchor = game_window::anchor_of(node);
        commands.entity(entity).insert(StorageClosing);
    }
    if state.session.is_none() {
        return;
    }
    let Ok(camera) = cam_query.single() else {
        warn!("storage: no 2d camera to attach to");
        return;
    };
    let s = hud_scale();

    let window = game_window::spawn_game_window(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        ui_strings.get_or("UIIT_STT_STORAGEROOM", "Storage"),
        (CONTENT_W, CONTENT_H),
        anchor.unwrap_or_default(),
        s,
    );
    commands
        .entity(window.root)
        // Hovered so deposit-drops can test "is the pointer over the storage"
        .insert((
            StorageWindowRoot,
            layer::FRONT_WINDOW,
            Hovered::default(),
            PersistedWindow(WndPosSlot::StorageRoom),
        ));
    if anchor.is_none() {
        commands.entity(window.root).insert(Stand::LeftMiddle);
    }
    commands
        .entity(window.expect_close_button())
        .observe(on_close_button);

    let text_font = |size: f32| TextFont {
        font: fonts.two.clone().into(),
        font_size: FontSize::Px(text_px(size, s)),
        ..default()
    };

    commands.entity(window.content).with_children(|content| {
        // brighter backdrop across the whole pane (store-window precedent)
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

        // "Deposit Items" caption over the grid (vanilla's sframe caption)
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

        // storage grid (com_lattice anatomy, same as the store/inventory)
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
                        StorageSlotCell { cell },
                        Hovered::default(),
                        Node {
                            width: Val::Px(CELL * s),
                            height: Val::Px(CELL * s),
                            ..default()
                        },
                        ImageNode {
                            image: asset_server.load(format!("{LATTICE_DIR}{quarter}.ddj")),
                            image_mode: NodeImageMode::Stretch,
                            // dim the grid until the 0x3049 list arrived
                            color: if state.synced {
                                Color::WHITE
                            } else {
                                Color::srgb(0.55, 0.55, 0.55)
                            },
                            ..default()
                        },
                    ));
                    cell_cmd.observe(on_storage_slot_press);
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

        // page spinner — CIFSpinButtonCtrl anatomy (store-window twin)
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
            (StoragePageButton::Prev, "left", SPIN_RECT.0),
            (StoragePageButton::Next, "right", SPIN_RECT.0 + 34.0),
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
                .observe(on_storage_page_press);
        }
        content.spawn((
            Text::new(format!("{}", state.active_page + 1)),
            text_font(8.0),
            TextColor(Color::srgb(0.85, 0.85, 0.85)),
            TextLayout::justify(Justify::Center),
            abs_node((SPIN_RECT.0 + 16.0, SPIN_RECT.1 + 2.0, 18.0, 12.0), s),
            Pickable::IGNORE,
        ));

        // money row: "Total Gold" tile, the stored gold, the money button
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
        // GDR_STORAGE_BTN_MONEY — no focus/press art variants exist for
        // com_moneybutton, so the style reuses the base texture
        let money_art: Handle<Image> =
            asset_server.load("media://interface/ifcommon/com_moneybutton.ddj");
        content
            .spawn((
                MoneyButton,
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

/// The storage's X ends the whole conversation, like the shop's: the storage
/// session lives inside the talk session, so this sends the 0x704B close and
/// takes the NPC dialog down with it.
fn on_close_button(
    _: On<Activate>,
    out: NetOut,
    mut state: ResMut<StorageState>,
    mut dialog: ResMut<crate::plugins::hud::npc_dialog::model::NpcDialogState>,
) {
    if let Some(session) = state.session.take() {
        out.send(CloseTalkRequest {
            unique_id: session.npc_id,
        });
    }
    *dialog = crate::plugins::hud::npc_dialog::model::NpcDialogState::Closed;
}

fn on_storage_page_press(
    activate: On<Activate>,
    buttons: Query<&StoragePageButton>,
    mut state: ResMut<StorageState>,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    let pages = state.page_count();
    match button {
        StoragePageButton::Prev if state.active_page > 0 => state.active_page -= 1,
        StoragePageButton::Next if state.active_page + 1 < pages => state.active_page += 1,
        _ => {}
    }
}

fn on_money_button(_: On<Activate>, mut modal: ResMut<GoldModal>) {
    modal.open_for(GoldTarget::Storage);
}

/// Publish the hovered storage item for the shared item tooltip
/// (`inventory::tooltip`). Storage cells carry no Over/Out observers — hover
/// is polled from their `Hovered` components — and the result deliberately
/// lands in its own resource rather than in [`StorageState`], which would
/// rebuild the window on every mouse move. Suppressed mid-carry, matching the
/// inventory tooltip's drag behaviour.
pub fn track_storage_hover(
    state: Res<StorageState>,
    cells: Query<(&StorageSlotCell, &Hovered)>,
    carry: Res<StorageCarry>,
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

/// Press on a storage cell: begin the storage carry (a ghost sticks to the
/// cursor; [`finish_storage_carry`] routes the drop). Deposits of an active
/// INVENTORY carry are handled by the [`deposit_drop_on_storage`] poll — this
/// observer backs off so the drop isn't double-handled.
#[allow(clippy::too_many_arguments)]
fn on_storage_slot_press(
    press: On<PointerPress>,
    cells: Query<&StorageSlotCell>,
    state: Res<StorageState>,
    inv_state: Res<InventoryState>,
    tables: Res<Tables>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut carry: ResMut<StorageCarry>,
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
        StorageGhost,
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
    carry.0 = Some(StorageCarryData {
        slot,
        ghost: ghost.id(),
        just_picked: true,
    });
}

/// Cursor-follow for the storage-carry ghost.
pub fn update_storage_ghost(
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut ghosts: Query<&mut Node, With<StorageGhost>>,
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

/// Route the storage carry's drop: another storage cell → within-storage
/// move; a bag slot → withdraw there; the inventory window body → withdraw
/// into the first empty bag slot; anywhere else cancels. Release over the
/// picked cell keeps the carry alive as a click-carry (vanilla feel).
#[allow(clippy::too_many_arguments)]
pub fn finish_storage_carry(
    buttons: Res<ButtonInput<MouseButton>>,
    state: Res<StorageState>,
    inv_state: Res<InventoryState>,
    storage_cells: Query<(&StorageSlotCell, &Hovered)>,
    inv_roots: Query<&Hovered, With<InventoryRoot>>,
    inventories: Query<&Inventory, With<Player>>,
    out: NetOut,
    mut carry: ResMut<StorageCarry>,
    mut pending: ResMut<PendingStorageOp>,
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

    let hovered_cell = storage_cells
        .iter()
        .find(|(_, hovered)| hovered.get())
        .map(|(cell, _)| wire_slot(&state, cell.cell));
    let source = data.slot;
    let npc_id = state.session.as_ref().map(|s| s.npc_id).unwrap_or(0);

    // the request this drop maps to, if any; None = no valid target here
    let request = if let Some(target) = hovered_cell {
        if target == source {
            // release over the picked cell: stay a click-carry; a click
            // there cancels
            if released {
                return;
            }
            None
        } else {
            pending.0 = Some(StorageOp::MoveInStorage);
            Some(InventoryOperationRequest::StorageToStorage(
                StorageMoveRequest {
                    source,
                    target,
                    amount: stack_at(&state.items, source),
                    npc_unique_id: npc_id,
                },
            ))
        }
    } else if let Some(target) = inv_state
        .hovered_slot
        .filter(|&slot| slot >= BAG_FIRST_SLOT)
    {
        pending.0 = Some(StorageOp::Withdraw);
        Some(InventoryOperationRequest::StorageToInventory(
            StorageTakeRequest {
                source,
                target,
                npc_unique_id: npc_id,
            },
        ))
    } else if inv_roots.iter().any(|hovered| hovered.get()) {
        // over the inventory window but no slot: first empty bag slot
        let target = inventories
            .single()
            .ok()
            .and_then(|inv| (BAG_FIRST_SLOT..inv.size()).find(|&slot| inv.get(slot).is_none()));
        match target {
            Some(target) => {
                pending.0 = Some(StorageOp::Withdraw);
                Some(InventoryOperationRequest::StorageToInventory(
                    StorageTakeRequest {
                        source,
                        target,
                        npc_unique_id: npc_id,
                    },
                ))
            }
            None => {
                info!("storage: no free bag slot to withdraw into");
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
    info!("storage: sending {:?}", request);
    if !out.send(request) {
        pending.0 = None;
    }
}

/// Dropping a carried inventory item onto the storage window deposits it —
/// slot-precise on a hovered cell, else into the first free storage slot.
/// The inventory's carry state and ghost are taken over here, so no 0x7034
/// op-0 move goes out for this drop (the sell-drop precedent).
#[allow(clippy::too_many_arguments)]
pub fn deposit_drop_on_storage(
    buttons: Res<ButtonInput<MouseButton>>,
    state: Res<StorageState>,
    storage_roots: Query<&Hovered, With<StorageWindowRoot>>,
    storage_cells: Query<(&StorageSlotCell, &Hovered)>,
    out: NetOut,
    ghosts: Query<Entity, With<DragGhost>>,
    mut inv_state: ResMut<InventoryState>,
    mut pending: ResMut<PendingStorageOp>,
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
    if !storage_roots.iter().any(|hovered| hovered.get()) {
        return;
    }
    // Gate BEFORE consuming the carry: an unsynced drop (first-load latency)
    // must leave the item on the cursor, not silently destroy it.
    if !state.synced {
        info!("storage: not synced yet, ignoring deposit drop");
        return;
    }
    inv_state.drag = None;
    for ghost in ghosts.iter() {
        commands.entity(ghost).despawn();
    }
    let target = storage_cells
        .iter()
        .find(|(_, hovered)| hovered.get())
        .map(|(cell, _)| wire_slot(&state, cell.cell))
        .filter(|&slot| state.items.get(slot).is_none())
        .or_else(|| state.first_free_slot());
    let Some(target) = target else {
        info!("storage: no free storage slot to deposit into");
        return;
    };
    let request = InventoryOperationRequest::InventoryToStorage(StoragePutRequest {
        source,
        target,
        npc_unique_id: session.npc_id,
    });
    info!("storage: sending {:?}", request);
    if out.send(request) {
        pending.0 = Some(StorageOp::Deposit);
    }
}

/// The amount a move of the whole stack in `slot` names, here and in the guild
/// warehouse. Equipment and pets are single records and count as 1; only an
/// expendable carries a count.
pub fn stack_at(items: &Inventory, slot: u8) -> u16 {
    match items.get(slot).map(|item| &item.data) {
        Some(ItemTypeData::Expendable { stack_count, .. }) => *stack_count,
        _ => 1,
    }
}

/// Rebuild the gold deposit/withdraw popup when it opens/closes.
#[allow(clippy::too_many_arguments)]
pub fn sync_gold_modal(
    modal: Res<GoldModal>,
    state: Res<StorageState>,
    guild: Res<GuildStorageState>,
    existing: Query<Entity, With<GoldModalRoot>>,
    inventories: Query<&Inventory, With<Player>>,
    tables: Res<Tables>,
    fonts: Res<FontAssets>,
    asset_server: Res<AssetServer>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut focus: ResMut<InputFocus>,
    mut amount: ResMut<GoldAmount>,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    if !modal.is_changed() {
        return;
    }
    for entity in existing.iter() {
        commands.entity(entity).insert(StorageClosing);
    }
    if !modal.open {
        if !existing.is_empty() {
            focus.clear();
        }
        return;
    }
    let Ok(camera) = cam_query.single() else {
        return;
    };
    amount.0 = 0;
    let player_gold = inventories.single().map(|inv| inv.gold).unwrap_or(0);
    let stored = match modal.target {
        GoldTarget::Storage => Some(("Storage", state.items.gold)),
        GoldTarget::GuildStorage => Some(("Guild", guild.items.gold)),
        GoldTarget::Exchange => None,
    };
    // the trade's box is the original's: one amount, "1" to type over
    let (caption, initial): (_, &str) = match modal.target {
        GoldTarget::Exchange => (("UIIT_STT_AMOUNT_MONEY", "Amount"), "1"),
        _ => (("UIIT_STT_DEPOSITMONEY", "Deposit Amount"), ""),
    };
    let buttons: &[_] = match modal.target {
        GoldTarget::Exchange => &[
            (GoldModalButton::Offer, "UIIT_CTL_CONFIRM", "Confirm", 47.0),
            (GoldModalButton::Cancel, "UIIT_CTL_CANCEL", "Cancel", 123.0),
        ],
        _ => &[
            (GoldModalButton::Deposit, "UIIT_STT_DEPOSIT", "Store", 10.0),
            (GoldModalButton::Withdraw, "UIIT_STT_WITHDRAW", "Take", 85.0),
            (GoldModalButton::Cancel, "UIIT_CTL_CANCEL", "Cancel", 160.0),
        ],
    };
    let s = hud_scale();
    let text_font = |size: f32| TextFont {
        font: fonts.two.clone().into(),
        font_size: FontSize::Px(text_px(size, s)),
        ..default()
    };
    let button_style = ImageButtonStyle {
        normal: asset_server.load("media://interface/ifcommon/com_button.ddj"),
        hover: asset_server.load("media://interface/ifcommon/com_button_focus.ddj"),
        press: asset_server.load("media://interface/ifcommon/com_button_press.ddj"),
        ..Default::default()
    };

    let mut input_entity = None;
    commands
        .spawn((
            GoldModalRoot,
            Name::from("Gold Modal"),
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.6)),
            layer::QUESTION,
            UiTargetCamera(camera),
        ))
        .with_children(|scrim| {
            scrim
                .spawn((
                    Node {
                        width: Val::Px(240.0 * s),
                        height: Val::Px(120.0 * s),
                        ..default()
                    },
                    BackgroundColor(Color::srgb(0.09, 0.08, 0.06)),
                    Outline {
                        width: Val::Px(1.0),
                        color: Color::srgb(0.55, 0.45, 0.25),
                        ..default()
                    },
                ))
                .with_children(|panel| {
                    panel.spawn((
                        Text::new(ui_strings.get_or(caption.0, caption.1).to_string()),
                        text_font(8.5),
                        TextColor(NAME_COLOR),
                        TextLayout::justify(Justify::Center),
                        abs_node((0.0, 10.0, 240.0, 14.0), s),
                        Pickable::IGNORE,
                    ));
                    if let Some((place, gold)) = stored {
                        panel.spawn((
                            Text::new(format!("Inventory: {player_gold}   {place}: {gold}")),
                            text_font(7.5),
                            TextColor(PRICE_COLOR),
                            TextLayout::justify(Justify::Center),
                            abs_node((0.0, 28.0, 240.0, 12.0), s),
                            Pickable::IGNORE,
                        ));
                    }
                    let mut input_box = abs_node((60.0, 44.0, 120.0, 18.0), s);
                    input_box.padding = UiRect::top(Val::Px(2.0 * s));
                    input_entity = Some(
                        panel
                            .spawn((
                                GoldAmountInput,
                                TextInput,
                                SelectAllOnFocus,
                                EditableText {
                                    visible_lines: Some(1.0),
                                    allow_newlines: false,
                                    max_characters: Some(12),
                                    ..EditableText::new(initial)
                                },
                                EditableTextFilter::new(|c: char| c.is_ascii_digit()),
                                input_box,
                                text_font(9.0),
                                TextColor(Color::WHITE),
                                TextLayout::justify(Justify::Center),
                                TextCursorStyle {
                                    color: Color::WHITE,
                                    ..default()
                                },
                                BackgroundColor(Color::srgb(0.16, 0.14, 0.1)),
                            ))
                            .id(),
                    );
                    for &(button, key, fallback, x) in buttons {
                        panel
                            .spawn((
                                button,
                                Button,
                                Hovered::default(),
                                abs_node((x, 76.0, 70.0, 24.0), s),
                                ImageNode {
                                    image: button_style.normal.clone(),
                                    image_mode: NodeImageMode::Stretch,
                                    ..default()
                                },
                                button_style.clone(),
                            ))
                            .observe(on_gold_modal_button)
                            .with_children(|b| {
                                b.spawn((
                                    Text::new(ui_strings.get_or(key, fallback).to_string()),
                                    text_font(8.0),
                                    TextColor(Color::WHITE),
                                    TextLayout::justify(Justify::Center),
                                    Node {
                                        position_type: PositionType::Absolute,
                                        top: Val::Px(6.0 * s),
                                        width: Val::Percent(100.0),
                                        ..default()
                                    },
                                    Pickable::IGNORE,
                                ));
                            });
                    }
                });
        });
    if let Some(input) = input_entity {
        focus.set(input, FocusCause::Navigated);
    }
}

/// Parse the typed gold amount into [`GoldAmount`] (empty = 0).
pub fn sync_gold_amount(
    modal: Res<GoldModal>,
    inputs: Query<&EditableText, With<GoldAmountInput>>,
    mut amount: ResMut<GoldAmount>,
) {
    if !modal.open {
        return;
    }
    let Ok(editable) = inputs.single() else {
        return;
    };
    let parsed = editable
        .value()
        .to_string()
        .trim()
        .parse::<u64>()
        .unwrap_or(0);
    if amount.0 != parsed {
        amount.0 = parsed;
    }
}

/// Store/Take send the 0x7034 gold ops (clamped to what the
/// respective side actually holds); Cancel just closes.
#[allow(clippy::too_many_arguments)]
fn on_gold_modal_button(
    activate: On<Activate>,
    buttons: Query<&GoldModalButton>,
    state: Res<StorageState>,
    guild: Res<GuildStorageState>,
    exchange: Res<ExchangeState>,
    inventories: Query<&Inventory, With<Player>>,
    out: NetOut,
    amount: Res<GoldAmount>,
    mut modal: ResMut<GoldModal>,
    mut pending: ResMut<PendingStorageOp>,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    let player_gold = inventories.single().map(|inv| inv.gold).unwrap_or(0);
    if matches!(button, GoldModalButton::Offer) {
        let session = exchange.session.as_ref();
        let request = session.and_then(|session| offer::gold(session, amount.0, player_gold));
        if let Some(request) = request {
            out.send(request);
        }
    }
    if matches!(button, GoldModalButton::Offer | GoldModalButton::Cancel) {
        modal.open = false;
        return;
    }
    // The gold ops carry no NPC id, but they still need an open session: the
    // server books them against the one 0x703C (or 0x7250) opened.
    let (has_session, stored_gold) = match modal.target {
        GoldTarget::Storage => (state.session.is_some(), state.items.gold),
        GoldTarget::GuildStorage => (guild.session.is_some(), guild.items.gold),
        GoldTarget::Exchange => return,
    };
    if !has_session {
        modal.open = false;
        return;
    }
    let (amount, request) = match (button, modal.target) {
        (GoldModalButton::Deposit, GoldTarget::Storage) => {
            let amount = amount.0.min(player_gold);
            (
                amount,
                // No NPC id on the wire: the server books the gold against
                // the session 0x703C opened (measured, see the type).
                InventoryOperationRequest::InventoryGoldToStorage(StorageGoldPutRequest { amount }),
            )
        }
        (GoldModalButton::Withdraw, GoldTarget::Storage) => {
            let amount = amount.0.min(stored_gold);
            (
                amount,
                InventoryOperationRequest::StorageGoldToInventory(StorageGoldTakeRequest {
                    amount,
                }),
            )
        }
        // The guild pair, ops 32/33 — same arm as 11/12 and likewise without
        // an NPC id.
        (GoldModalButton::Deposit, GoldTarget::GuildStorage) => {
            let amount = amount.0.min(player_gold);
            (
                amount,
                InventoryOperationRequest::InventoryGoldToGuildStorage { amount },
            )
        }
        (GoldModalButton::Withdraw, GoldTarget::GuildStorage) => {
            let amount = amount.0.min(stored_gold);
            (
                amount,
                InventoryOperationRequest::GuildStorageGoldToInventory { amount },
            )
        }
        (GoldModalButton::Offer | GoldModalButton::Cancel, _) | (_, GoldTarget::Exchange) => return,
    };
    if amount == 0 {
        info!("storage: gold amount is 0, nothing to send");
        return;
    }
    modal.open = false;
    info!("storage: sending {:?}", request);
    // `PendingStorageOp` guards the PERSONAL warehouse's ack application; the
    // guild side has no such guard and applies its own acks, so arming it for
    // a guild request would make the personal window swallow the next ack it
    // did not cause.
    if out.send(request) && modal.target == GoldTarget::Storage {
        pending.0 = Some(match button {
            GoldModalButton::Deposit => StorageOp::GoldDeposit,
            _ => StorageOp::GoldWithdraw,
        });
    }
}

/// The gold popup goes with the window that asked for it, and with the lock of
/// our offer.
pub fn close_gold_modal_with_its_window(
    state: Res<StorageState>,
    guild: Res<GuildStorageState>,
    exchange: Res<ExchangeState>,
    mut modal: ResMut<GoldModal>,
) {
    let trade = exchange.session.as_ref();
    let asked = match modal.target {
        GoldTarget::Storage => state.session.is_some(),
        GoldTarget::GuildStorage => guild.session.is_some(),
        GoldTarget::Exchange => trade.is_some_and(ExchangeSession::offer_open),
    };
    if modal.open && !asked {
        modal.open = false;
    }
}

/// The carry is bound to the storage session.
pub fn end_carry_with_storage(
    state: Res<StorageState>,
    mut carry: ResMut<StorageCarry>,
    mut commands: Commands,
) {
    if state.session.is_none() {
        if let Some(data) = carry.0.take() {
            commands.entity(data.ghost).despawn();
        }
    }
}

/// PostUpdate: despawn windows/modals marked [`StorageClosing`].
pub fn despawn_closing_storage(
    closing: Query<Entity, With<StorageClosing>>,
    mut commands: Commands,
) {
    for entity in closing.iter() {
        commands.entity(entity).despawn();
    }
}

/// OnExit cleanup.
#[allow(clippy::type_complexity)]
pub fn cleanup_storage(
    mut commands: Commands,
    windows: Query<
        Entity,
        Or<(
            With<StorageWindowRoot>,
            With<GoldModalRoot>,
            With<StorageGhost>,
        )>,
    >,
    mut state: ResMut<StorageState>,
    mut modal: ResMut<GoldModal>,
    mut carry: ResMut<StorageCarry>,
) {
    for entity in windows.iter() {
        commands.entity(entity).despawn();
    }
    state.session = None;
    state.items = Inventory::default();
    state.synced = false;
    modal.open = false;
    carry.0 = None;
}

#[cfg(test)]
mod test {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::plugins::hud::guild_storage::model::GuildStorageSession;
    use crate::plugins::hud::storage::model::StorageSession;

    /// Three windows independently hand-derived the content origin and all
    /// three landed on the same wrong `y = 26`, so the guard is not "is 36
    /// right" but "is this window still derived from the shell at all" (#313).
    #[test]
    fn outer_window_matches_the_vanilla_registry_rect() {
        assert_eq!(
            game_window::outer_size((CONTENT_W, CONTENT_H)),
            VANILLA_OUTER
        );
    }

    /// Whether some other window is open says nothing about the popup.
    #[test]
    fn the_gold_popup_closes_with_the_window_that_asked_for_it() {
        let (npc, npc_id) = (Entity::PLACEHOLDER, 1);
        let storage = StorageSession {
            npc,
            npc_id,
            title: String::new(),
        };
        let guild = GuildStorageSession { npc, npc_id };
        let trade = |own_confirmed| ExchangeSession {
            own_confirmed,
            ..default()
        };
        let (at_storage, at_guild) = (Some(storage), Some(guild));
        for (target, storage, guild, trade, stays) in [
            (GoldTarget::Storage, at_storage.clone(), None, None, true),
            (GoldTarget::Storage, None, at_guild.clone(), None, false),
            (GoldTarget::GuildStorage, None, at_guild, None, true),
            (GoldTarget::GuildStorage, at_storage, None, None, false),
            (GoldTarget::Exchange, None, None, Some(trade(false)), true),
            (GoldTarget::Exchange, None, None, Some(trade(true)), false),
            (GoldTarget::Exchange, None, None, None, false),
        ] {
            let mut world = World::new();
            world.insert_resource(StorageState {
                session: storage,
                ..default()
            });
            world.insert_resource(GuildStorageState {
                session: guild,
                ..default()
            });
            world.insert_resource(ExchangeState { session: trade });
            world.insert_resource(GoldModal { open: true, target });
            world
                .run_system_once(close_gold_modal_with_its_window)
                .expect("the system runs");
            assert_eq!(world.resource::<GoldModal>().open, stays, "{target:?}");
        }
    }

    /// Every interior rect must be its `ifstorageroom.txt` rect minus the
    /// shell's content origin — computed here from `game_window`'s own exports
    /// rather than restated, so a change over there fails this test instead of
    /// silently desyncing the window.
    #[test]
    fn interior_rects_sit_on_the_shells_content_origin() {
        // (vanilla x, vanilla y, ours) — GDR_STORAGE_LAT :740,
        // GDR_STORAGE_SPIN_PAGE :721, GDR_STORAGE_BGTILE :798,
        // GDR_STORAGE_BTN_MONEY :645.
        let cases = [
            (21.0, 71.0, LATTICE_RECT),
            (102.0, 254.0, SPIN_RECT),
            (25.0, 250.0, STRIP_RECT),
            (78.0, 286.0, MONEY_BTN_RECT),
        ];
        for (vanilla_x, vanilla_y, ours) in cases {
            assert_eq!(
                ours.0,
                vanilla_x - (game_window::FRAME_VIS_SIDE + game_window::CHROME_PAD),
                "x of vanilla {vanilla_x}"
            );
            assert_eq!(
                ours.1,
                vanilla_y - game_window::CONTENT_TOP,
                "y of vanilla {vanilla_y}"
            );
        }
    }

    /// The money row is the one clamped rect: `GDR_STORAGE_STA_GOLD`'s
    /// `9,283,236,24` sits at content x -3, and the gold readout is placed
    /// relative to it with a hand-chosen offset, so only its y is data-exact.
    #[test]
    fn the_money_row_keeps_the_data_y_and_clamps_only_x() {
        assert_eq!(MONEY_RECT.1, 283.0 - game_window::CONTENT_TOP);
        assert_eq!((MONEY_RECT.0, MONEY_RECT.2), (0.0, CONTENT_W));
    }
}
