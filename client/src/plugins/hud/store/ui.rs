//! NPC store window layout + buy/sell interaction.
//!
//! Idea: transcribed from `resinfo/ifstore.txt` + ginterface's `GDR_STORE`
//! (a 254x370 mframe window): a 4-tab strip, a 6x5 com_lattice goods grid
//! (32px slots on a 36px pitch, exactly the inventory's lattice anatomy), a
//! page spinner and the repurchase strip on a board of its own. What a good is
//! and what it costs is said by the item tooltip, as in the original's help
//! bubble `[F OpenVSRO, e404152d5]`.
//! The window is rebuilt from `StoreState` on every session change (open,
//! close, tab, page; a dragged position survives the rebuild) — inside the
//! shared `game_window` chrome. The spinner pages through (tab group,
//! 30-slot chunk) entries — e.g. the armor shop's male/female tab groups; no
//! tab in this media overflows a chunk. Buying is the vanilla carry:
//! pressing a good sticks its ghost to the cursor, dropping it on the open
//! inventory's grid asks how many, and OK sends the 0x7034 op-8. Dragging a
//! bag item onto the store window asks the same for a sale (op-9).
//! Application of both is server-confirmed only (model.rs). The question is
//! the original's own box, drawn from the player's copy of its layout file. Both
//! storages ask with it before an item goes in.
//!
//! The repurchase ("buy back") strip is live in this media
//! (`RESTORE_SOLDITEM_INSHOP` is defined) and shows what can be bought back, the
//! last sale on the left. A click on it asks the same question for the whole
//! stack, and OK sends the 0x7168. The original wants the item dragged out of the
//! strip for that `[F OpenVSRO, e404152d5]`.

use bevy::ecs::system::SystemParam;
use bevy::input_focus::{FocusCause, InputFocus};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::{Activate, Button};

use packets::agent::character_data::{InventoryItem, ItemClassResolver};
use packets::agent::pet::{TransportSellRequest, SELLS_TRANSPORT};
use packets::agent::prelude::{
    CloseTalkRequest, InventoryOperationRequest, StoreBuyBackRequest, StoreBuyRequest,
    StoreSellRequest, TokenBuyRequest,
};

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::textdata::shops::{ShopCurrency, ShopGood};
use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::cursor::Carried;
use crate::plugins::hud::focus::{HudDialog, HudWindow};
use crate::plugins::hud::game_window::{self, abs_node, text_line};
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::layer;
use crate::plugins::hud::message_box::{read_number, write_number, MessageBoxes};
use crate::plugins::hud::npc_dialog::model::{NpcDialogState, REPAIR};
use crate::plugins::hud::npc_dialog::taxes::{with_tax, TownTax};
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::slot::{over_slot, SlotEdge, StackCount, SLOT_SIZE};
use crate::plugins::hud::store::for_good::SaleForGood;
use crate::plugins::hud::store::goods::GoodsPrices;
use crate::plugins::hud::store::model::{PendingStoreOp, StoreHover, StoreOp, StoreState};
use crate::plugins::hud::store::quick::{QuickHand, QuickTrade};
use crate::plugins::hud::window_positions::{PersistedWindow, Stand};
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::inventory::{stack_count, Inventory};
use crate::plugins::player::Player;
use crate::plugins::settings::window_positions::WndPosSlot;
use crate::plugins::textdata::{ClientItemData, ClientTextNames, ClientUiStrings, Tables};
use crate::plugins::ui_v2::style::ImageButtonStyle;

/// The live `GDR_STORE` block: `ginterface.txt:590`, id 15,
/// `CIFStoreForPackage`, `Rect="0,0,254,370"`. Four `GDR_STORE` blocks exist
/// (370 / 317 / 360 / 317); this one is gated on `RENEWAL_SHOP_SYSTEM` **and**
/// `RESTORE_SOLDITEM_INSHOP`, and the user's `config/define.txt` defines both
/// (lines 6 and 8), so 370 is the height and the repurchase strip is live.
const VANILLA_OUTER: (f32, f32) = (254.0, 370.0);

/// Content-space origin, taken from the shell's own exports rather than
/// re-derived. A hand-derived `(12, 26)` used to live here and put every
/// element 10px low while making `CONTENT_H` 16px too tall; three windows
/// independently produced that same wrong `26`, so the rule is to import the
/// pair, never to subtract a fresh number (#314).
const ORIGIN_X: f32 = game_window::FRAME_VIS_SIDE + game_window::CHROME_PAD;
const ORIGIN_Y: f32 = game_window::CONTENT_TOP;

/// An `ifstore.txt` window-space rect in content space. Keeping the vanilla
/// numbers at the call sites means every constant below is checkable against
/// the data file by eye.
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
pub const SLOTS_PER_PAGE: usize = GRID_COLS * GRID_ROWS;
const CELL: f32 = 36.0;
/// `GDR_STORE_LAT` (`ifstore.txt:1479`).
const LATTICE_RECT: (f32, f32, f32, f32) = content_rect((21.0, 71.0, 216.0, 180.0));
// The tab strip is exe-built (no resinfo row). We draw it with the shared
// `com_short_tab_on/off.ddj` (56x24); the store's own `interface/store/str_*_
// tab_*` art measures the same 56x24, so the size is right either way — 4 tabs
// on a 56 pitch, bottom-flush with the frame top.
const TAB_Y: f32 = 10.0;
const TAB_W: f32 = 56.0;
const TAB_H: f32 = 24.0;
/// `GDR_STORE_SPIN_PAGE` (`:1424`): ◄ 16x16, an 18x12 current-page label,
/// ► 16x16 (ifspincontrol.txt anatomy).
const SPIN_RECT: (f32, f32, f32, f32) = content_rect((102.0, 254.0, 50.0, 16.0));
/// `GDR_STORE_DETAIL_BGTILE` (`:1540`).
const DETAIL_RECT: (f32, f32, f32, f32) = content_rect((40.0, 279.0, 174.0, 54.0));
/// `GDR_STORE_BTN_REPAIR` (`:1462`) / `_REPAIRALL` (`:1443`).
const REPAIR_RECT: (f32, f32, f32, f32) = content_rect((86.0, 332.0, 76.0, 24.0));
const REPAIR_ALL_RECT: (f32, f32, f32, f32) = content_rect((166.0, 332.0, 76.0, 24.0));

// The repurchase ("buy back") strip, live because `RESTORE_SOLDITEM_INSHOP` is
// defined.
/// `GDR_STORE_STRETCH_REDEEM` (`:1403`), `com_redeem_window.ddj`; the art's own
/// 188x40 matches the rect exactly.
const BUYBACK_REDEEM_RECT: (f32, f32, f32, f32) = content_rect((57.0, 285.0, 188.0, 40.0));
/// `GDR_STORE_CHARGY_STATIC` (`:1279`), the strip's label. Its content-space x
/// is -5: vanilla x 7 sits inside the frame's own visible margin
/// (`FRAME_VIS_SIDE` 8), left of where the content container starts.
const BUYBACK_LABEL_RECT: (f32, f32, f32, f32) = content_rect((7.0, 300.0, 43.0, 16.0));
/// `GDR_STORE_ICON_SLOT_01..05` (`:1384`, `:1363`, `:1342`, `:1321`, `:1300`):
/// 32x32 slots at x 61/96/131/166/201, y 289. The pitch is **35**, not the main
/// grid's 36 — at 36 the fifth slot would overrun the 188px redeem art.
const BUYBACK_SLOT_Y: f32 = content_rect((0.0, 289.0, 0.0, 0.0)).1;
const BUYBACK_SLOT_XS: [f32; 5] = [
    content_rect((61.0, 0.0, 0.0, 0.0)).0,
    content_rect((96.0, 0.0, 0.0, 0.0)).0,
    content_rect((131.0, 0.0, 0.0, 0.0)).0,
    content_rect((166.0, 0.0, 0.0, 0.0)).0,
    content_rect((201.0, 0.0, 0.0, 0.0)).0,
];
const BUYBACK_SLOT_SIZE: f32 = 32.0;

const LATTICE_DIR: &str = "media://interface/ifcommon/lattice_window/com_lattice_";
const REDEEM_WINDOW_DDJ: &str = "media://interface/ifcommon/com_redeem_window.ddj";
const TAB_ON_DDJ: &str = "media://interface/ifcommon/com_short_tab_on.ddj";
const TAB_OFF_DDJ: &str = "media://interface/ifcommon/com_short_tab_off.ddj";
// _b like the tab/grid backdrop — the resinfo-suggested _a reads too dark
// next to it (playtest feedback)
const DETAIL_TILE: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_b.ddj";

const PRICE_COLOR: Color = Color::srgb_u8(255, 217, 83);
const NAME_COLOR: Color = Color::srgb_u8(255, 226, 123);

#[derive(Component)]
pub struct StoreWindowRoot;

/// Deferred despawn marker, same trick as the NPC dialog.
#[derive(Component)]
pub struct StoreClosing;

#[derive(Component)]
pub struct StoreTabCell {
    tab: usize,
}

#[derive(Component)]
pub struct StoreSlotCell {
    /// Index within the visible page grid.
    cell: usize,
}

#[derive(Component)]
enum PageButton {
    Prev,
    Next,
}

/// A filled repurchase slot (one of `GDR_STORE_ICON_SLOT_01..05`), with the
/// place of its item in the buyback list.
#[derive(Component)]
pub struct BuybackSlot(u8);

/// The blacksmith repair buttons (GDR_STORE_BTN_REPAIR / _REPAIRALL).
#[derive(Component, Clone, Copy)]
pub enum RepairButton {
    /// Arms single-repair mode: the next inventory-slot click repairs it.
    One,
    /// Repairs every damaged equipment item at once.
    All,
}

/// The quantity/confirm modal (rebuilds only when the prompt changes — the
/// amount lives in the [`ModalAmount`] resource + the text input, so typing
/// never fights the rebuild).
#[derive(Resource, Default)]
pub struct QuantityModal {
    pub prompt: Option<QuantityPrompt>,
}

/// The currently entered amount, parsed+clamped from the modal's text input
/// every frame (empty input counts as 1).
#[derive(Resource)]
pub struct ModalAmount(pub u16);

impl Default for ModalAmount {
    fn default() -> Self {
        Self(1)
    }
}

#[derive(Clone, Debug)]
pub struct QuantityPrompt {
    pub trade: Trade,
    pub ref_id: i32,
    pub name: String,
    /// What one costs, all of it due. An NPC buys and sells back for gold alone
    /// ([`GoodsPrices::paid`]); its goods follow their price policy. The fee of a
    /// storage is for all of them together.
    pub prices: Vec<(ShopCurrency, u64)>,
    /// The percent of the gold that goes on top for the town, or off.
    pub tax: i16,
    pub max: u16,
    pub npc_id: u32,
}

/// What so many pieces come to at the `price` of one, with the tax of the town on gold alone. It is
/// on the sum, as the server takes it, and not on each piece as in the original, where a cheap
/// good seems to cost no tax.
fn due((currency, price): (ShopCurrency, u64), pieces: u64, tax: i16) -> u64 {
    match currency {
        ShopCurrency::Gold => with_tax(price * pieces, tax),
        _ => price * pieces,
    }
}

/// What the modal's OK asks for, as the wire names it.
#[derive(Clone, Debug)]
pub enum Trade {
    /// A good of the shop. The tab counts across its flattened tab groups.
    Buy { tab: u8, slot: u8, opt_level: u8 },
    /// Some of what lies in this inventory slot.
    Sell { slot: u8 },
    /// All that lies at this place of the buyback list.
    BuyBack { index: u8 },
    /// All that lies in an inventory slot goes into a storage, by its request.
    Deposit(InventoryOperationRequest),
    /// The player's transport, of which it has one at most.
    Transport,
}

/// The active buy carry (a good picked up from the grid) and its ghost icon.
#[derive(Resource, Default)]
pub struct StoreCarry(pub Option<StoreCarryData>);

pub struct StoreCarryData {
    pub prompt: QuantityPrompt,
    pub ghost: Entity,
    /// True until the pickup press's own just_pressed frame has passed, so
    /// the click-carry logic doesn't instantly cancel itself.
    pub just_picked: bool,
}

/// The buy-carry's cursor-following icon.
#[derive(Component)]
#[require(Carried)]
pub struct StoreGhost;

#[derive(Component)]
pub struct ModalRoot;

/// The digits-only amount input inside the modal.
#[derive(Component)]
pub struct ModalAmountInput;

/// The amount in a line of price, repainted as the number of pieces changes: what one of them
/// costs.
#[derive(Component)]
pub struct ModalTotalText((ShopCurrency, u64));

#[derive(Component)]
enum ModalButton {
    Minus,
    Plus,
    Ok,
    Cancel,
}

/// The spinner's page list: for each tab group, one entry per 30-slot chunk
/// (chunk count = max over the group's tabs). Flipping pages walks groups AND
/// chunks with one control, matching vanilla (e.g. armor shop page 1 = male
/// tabs, page 2 = female tabs).
///
/// No tab in the v1.188 media actually overflows a page — the slot histogram
/// over all 1,166 `refshopgoods` rows is min 0, max 29 — so the chunking
/// always yields exactly one chunk here. It is kept because the wire format
/// allows higher slots, and it degenerates correctly.
pub fn page_entries(layout: &crate::assets::textdata::shops::ShopLayout) -> Vec<(usize, usize)> {
    let mut entries = Vec::new();
    for (group_index, group) in layout.pages.iter().enumerate() {
        let max_slot = group
            .tabs
            .iter()
            .flat_map(|tab| tab.goods.iter().map(|good| good.slot as usize))
            .max()
            .unwrap_or(0);
        for chunk in 0..=(max_slot / SLOTS_PER_PAGE) {
            entries.push((group_index, chunk));
        }
    }
    entries
}

/// The (tab group, slot chunk) the session's spinner page points at.
fn current_entry(session: &crate::plugins::hud::store::model::StoreSession) -> (usize, usize) {
    page_entries(&session.layout)
        .get(session.page)
        .copied()
        .unwrap_or((0, 0))
}

/// The good shown in a grid cell on the current page/tab, if any.
fn good_at<'a>(
    session: &'a crate::plugins::hud::store::model::StoreSession,
    cell: usize,
) -> Option<&'a ShopGood> {
    let (group, chunk) = current_entry(session);
    let tab = session.layout.pages.get(group)?.tabs.get(session.tab)?;
    let wanted = (chunk * SLOTS_PER_PAGE + cell) as u8;
    tab.goods.iter().find(|good| good.slot == wanted)
}

/// A price with its currency — or bare, while the currency flag is still
/// UNKNOWN, since printing the wrong unit is worse than printing none.
pub fn priced((currency, price): &(ShopCurrency, u64)) -> String {
    match currency.label() {
        Some(unit) => format!("{price} {unit}"),
        None => price.to_string(),
    }
}

/// Tab name keys resolve in either string table depending on the shop: the
/// NPC stores' `SN_TAB_*` keys live in textuisystem (NOT textdataname — the
/// SN_ prefix lies), the mall tabs use `UIIT_*` keys.
fn tab_label(name_key: &str, names: &ClientTextNames, ui_strings: &ClientUiStrings) -> String {
    names
        .name(name_key)
        .or_else(|| ui_strings.get(name_key))
        .unwrap_or(name_key)
        .to_string()
}

/// What one repurchase slot draws.
#[derive(Debug, PartialEq)]
struct BuybackSlotArt {
    /// `None` when itemdata does not know the sold ref id — the slot can still
    /// be clicked, it just has no picture.
    icon: Option<String>,
    edge: SlotEdge,
    count: StackCount,
}

/// The filled slots of the strip from the left, each with the place of its item
/// in the buyback list: the last sale comes first [F OpenVSRO, e404152d5].
fn buyback_strip(list: &[InventoryItem], item_data: &ClientItemData) -> Vec<(u8, BuybackSlotArt)> {
    let newest_first = list.iter().enumerate().rev();
    newest_first
        .map(|(index, item)| {
            let row = item_data.get(&(item.ref_id as i32));
            let art = BuybackSlotArt {
                icon: row.and_then(|row| row.icon_path()),
                edge: SlotEdge::of(row, Some(item)),
                count: StackCount::of(Some(item), item_data),
            };
            (index as u8, art)
        })
        .collect()
}

/// Rebuild the store window whenever the session changes.
#[allow(clippy::too_many_arguments)]
pub fn sync_store_window(
    state: Res<StoreState>,
    dialog: Res<NpcDialogState>,
    existing: Query<Entity, With<StoreWindowRoot>>,
    tables: Res<Tables>,
    inventories: Query<&Inventory, With<Player>>,
    fonts: Res<FontAssets>,
    asset_server: Res<AssetServer>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    let item_index = &tables.item_index;
    let item_data = &tables.item_data;
    let names = &tables.text_names;
    let magic_options = &tables.magic_options;
    if !state.is_changed() {
        return;
    }
    for entity in &existing {
        commands.entity(entity).insert(StoreClosing);
    }
    let Some(session) = &state.session else {
        return;
    };
    let Ok(camera) = cam_query.single() else {
        warn!("store: no 2d camera to attach to");
        return;
    };
    let s = hud_scale();

    let window = game_window::spawn_game_window(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        &session.title,
        (CONTENT_W, CONTENT_H),
        default(),
        s,
    );
    commands.entity(window.root).insert((
        StoreWindowRoot,
        PersistedWindow(WndPosSlot::Store),
        Stand::LeftMiddle,
    ));
    commands
        .entity(window.expect_close_button())
        .observe(on_close_button);

    let text_font = |size: f32| TextFont {
        font: fonts.two.clone().into(),
        font_size: FontSize::Px(text_px(size, s)),
        ..default()
    };

    commands.entity(window.content).with_children(|content| {
        // brighter backdrop across the WHOLE content area (first child, so
        // everything draws above) — vanilla tiles the full pane, not just
        // the tab strip + grid: the spinner row, detail board surround and
        // margins sit on it too (playtest screenshot 2026-08-07)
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

        // tab strip
        let (group, _) = current_entry(session);
        let group_tabs = session
            .layout
            .pages
            .get(group)
            .map(|page| page.tabs.as_slice())
            .unwrap_or(&[]);
        for (tab_index, tab) in group_tabs.iter().take(4).enumerate() {
            let on = tab_index == session.tab;
            content
                .spawn((
                    StoreTabCell { tab: tab_index },
                    Button,
                    Hovered::default(),
                    Node {
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        // pitch = art width, no gap: the tab art carries its
                        // own bevel
                        ..abs_node((9.0 + tab_index as f32 * TAB_W, TAB_Y, TAB_W, TAB_H), s)
                    },
                    ImageNode {
                        image: asset_server.load(if on { TAB_ON_DDJ } else { TAB_OFF_DDJ }),
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    },
                ))
                .observe(on_tab_press)
                .with_children(|cell| {
                    cell.spawn((
                        Text::new(tab_label(&tab.name_key, &names, &ui_strings)),
                        // the original's 12 would not fit: our font is wider
                        text_font(font_index_px(1)),
                        TextColor(if on {
                            Color::srgb(0.95, 0.9, 0.75)
                        } else {
                            Color::srgb(0.6, 0.6, 0.6)
                        }),
                        TextLayout::no_wrap(),
                        Pickable::IGNORE,
                    ));
                });
        }

        // goods grid (com_lattice anatomy, same as the inventory bag)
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
                for cell in 0..SLOTS_PER_PAGE {
                    let (row, col) = (cell / GRID_COLS, cell % GRID_COLS);
                    let quarter = match (row == GRID_ROWS - 1, col == GRID_COLS - 1) {
                        (false, false) => "left_up",
                        (false, true) => "right_up",
                        (true, false) => "left_down",
                        (true, true) => "right_down",
                    };
                    let good = good_at(session, cell);
                    let mut cell_cmd = grid.spawn((
                        StoreSlotCell { cell },
                        Hovered::default(),
                        Node {
                            width: Val::Px(CELL * s),
                            height: Val::Px(CELL * s),
                            ..default()
                        },
                        ImageNode {
                            image: asset_server.load(format!("{LATTICE_DIR}{quarter}.ddj")),
                            image_mode: NodeImageMode::Stretch,
                            ..default()
                        },
                    ));
                    cell_cmd.observe(on_good_press);
                    if let Some(good) = good {
                        let row = item_index
                            .id(&good.item_codename)
                            .and_then(|id| item_data.get(&id));
                        let icon = row.and_then(|row| row.icon_path());
                        if let Some(icon) = icon {
                            cell_cmd.with_children(|slot| {
                                slot.spawn((
                                    over_slot(),
                                    ImageNode {
                                        image: asset_server.load(icon),
                                        image_mode: NodeImageMode::Stretch,
                                        ..default()
                                    },
                                    Pickable::IGNORE,
                                ));
                                slot.spawn(SlotEdge::of(row, None));
                                if good.opt_level > 0 {
                                    slot.spawn((
                                        Text::new(format!("+{}", good.opt_level)),
                                        text_font(font_index_px(1)),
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
                    }
                }
            });

        // page spinner — vanilla CIFSpinButtonCtrl anatomy: ◄ 16x16, the
        // CURRENT page number only (18x12, centered), ► 16x16, with the
        // com_*_arrow normal/_focus/_press art triples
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
            (PageButton::Prev, "left", SPIN_RECT.0),
            (PageButton::Next, "right", SPIN_RECT.0 + 34.0),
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
            Text::new(format!("{}", session.page + 1)),
            TextColor(Color::srgb(0.85, 0.85, 0.85)),
            text_line(
                &fonts,
                0,
                Justify::Center,
                (SPIN_RECT.0 + 16.0, SPIN_RECT.1 + 2.0, 18.0, 12.0),
            ),
        ));

        // the board behind the repurchase strip
        content.spawn((
            abs_node(DETAIL_RECT, s),
            ImageNode {
                image: asset_server.load(DETAIL_TILE),
                image_mode: NodeImageMode::Tiled {
                    tile_x: true,
                    tile_y: true,
                    stretch_value: s,
                },
                ..default()
            },
            Pickable::IGNORE,
        ));

        // The smiths of Samarkand and Constantinople have nothing to sell in the
        // user's data, and repair like the others.
        if dialog.listed_offers().contains(&REPAIR) {
            // enabled state is a snapshot at open/rebuild — a stale enable
            // is harmless (the server arbitrates)
            let nothing_damaged = inventories
                .single()
                .map(|inv| inv.damaged_slots(&item_data, &magic_options).is_empty())
                .unwrap_or(true);
            let repair_style = ImageButtonStyle {
                normal: asset_server.load("media://interface/ifcommon/com_button.ddj"),
                hover: asset_server.load("media://interface/ifcommon/com_button_focus.ddj"),
                press: asset_server.load("media://interface/ifcommon/com_button_press.ddj"),
                disable: asset_server.load("media://interface/ifcommon/com_button_disable.ddj"),
            };
            for (button, rect, key, fallback) in [
                (RepairButton::One, REPAIR_RECT, "UIIT_CTL_REPAIR", "Repair"),
                (
                    RepairButton::All,
                    REPAIR_ALL_RECT,
                    "UIIT_CTL_REPAIR_ALL",
                    "Repair all",
                ),
            ] {
                let mut cmd = content.spawn((
                    button,
                    Button,
                    Hovered::default(),
                    abs_node(rect, s),
                    ImageNode {
                        image: repair_style.normal.clone(),
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    },
                    repair_style.clone(),
                ));
                cmd.observe(on_repair_button);
                if nothing_damaged {
                    cmd.insert(bevy::ui::InteractionDisabled);
                }
                cmd.with_children(|b| {
                    b.spawn((
                        Text::new(ui_strings.get_or(key, fallback).to_string()),
                        text_font(font_index_px(0)),
                        TextColor(Color::srgb_u8(254, 251, 216)),
                        TextLayout::justify(Justify::Center),
                        Node {
                            position_type: PositionType::Absolute,
                            top: Val::Px(5.0 * s),
                            width: Val::Percent(100.0),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ));
                });
            }
        }

        // The repurchase ("buy back") strip: the redeem frame, its label and
        // the slots of what was sold.
        content.spawn((
            abs_node(BUYBACK_REDEEM_RECT, s),
            ImageNode {
                image: asset_server.load(REDEEM_WINDOW_DDJ),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
            Pickable::IGNORE,
        ));
        content.spawn((
            Text::new(
                ui_strings
                    .get_or("UIIT_STT_RE_BUY_OBJECT", "Buy back")
                    .to_string(),
            ),
            // GDR_STORE_CHARGY_STATIC FontColor="255,255,255,255" (ARGB).
            TextColor(Color::srgb_u8(255, 255, 255)),
            text_line(&fonts, 0, Justify::Left, BUYBACK_LABEL_RECT),
        ));
        let strip = buyback_strip(&state.buyback, &item_data);
        for (x, (index, art)) in BUYBACK_SLOT_XS.into_iter().zip(strip) {
            let mut slot = content.spawn((
                BuybackSlot(index),
                Button,
                Hovered::default(),
                abs_node((x, BUYBACK_SLOT_Y, BUYBACK_SLOT_SIZE, BUYBACK_SLOT_SIZE), s),
            ));
            slot.observe(on_buyback_slot);
            slot.with_children(|slot| {
                if let Some(icon) = &art.icon {
                    slot.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            width: Val::Percent(100.0),
                            height: Val::Percent(100.0),
                            ..default()
                        },
                        ImageNode {
                            image: asset_server.load(icon),
                            image_mode: NodeImageMode::Stretch,
                            ..default()
                        },
                        Pickable::IGNORE,
                    ));
                }
                slot.spawn(art.edge);
                slot.spawn(art.count);
            });
        }
    });
}

/// "Repair" arms the single-repair mode (next inventory-slot click brings up
/// the confirm dialog for that item); "Repair all" opens the vanilla
/// confirmation msgbox directly — repairing costs gold, nothing is sent
/// until Confirm.
fn on_repair_button(
    activate: On<Activate>,
    buttons: Query<&RepairButton>,
    state: Res<crate::plugins::hud::store::model::StoreState>,
    inventories: Query<&Inventory, With<Player>>,
    tables: Res<Tables>,
    mut repair_mode: ResMut<crate::plugins::hud::store::model::RepairMode>,
    mut confirm: ResMut<crate::plugins::hud::store::model::RepairConfirm>,
) {
    let ui_strings = &tables.ui_strings;
    let item_data = &tables.item_data;
    let magic_options = &tables.magic_options;
    use crate::plugins::hud::store::model::{repair_cost_estimate, RepairOp, RepairPrompt};
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    if state.session.is_none() {
        return;
    }
    match button {
        RepairButton::One => {
            repair_mode.0 = !repair_mode.0;
            info!(
                "store: single-repair mode {}",
                if repair_mode.0 {
                    "armed — click the inventory item to repair"
                } else {
                    "disarmed"
                }
            );
        }
        RepairButton::All => {
            let cost = inventories
                .single()
                .map(|inv| repair_cost_estimate(inv, &item_data, &magic_options, RepairOp::All))
                .unwrap_or(0);
            confirm.prompt = Some(RepairPrompt {
                op: RepairOp::All,
                message: ui_strings.get_plain_or(
                    "UIIT_MSG_MSGBOX_REPAIR_ITEM",
                    "Repair all equipment in the inventory and weaponry slots.",
                ),
                cost,
            });
        }
    }
}

/// Marker + buttons of the repair confirmation msgbox.
#[derive(Component)]
pub struct RepairConfirmRoot;

#[derive(Component, Clone, Copy)]
enum RepairConfirmButton {
    Ok,
    Cancel,
}

/// Rebuild the repair confirmation msgbox on prompt changes — the quantity
/// modal's scrim + panel chrome, with the vanilla message and the prorated
/// cost estimate (server authoritative).
pub fn sync_repair_confirm(
    confirm: Res<crate::plugins::hud::store::model::RepairConfirm>,
    existing: Query<Entity, With<RepairConfirmRoot>>,
    tables: Res<Tables>,
    fonts: Res<FontAssets>,
    asset_server: Res<AssetServer>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    if !confirm.is_changed() {
        return;
    }
    for entity in existing.iter() {
        commands.entity(entity).insert(StoreClosing);
    }
    let Some(prompt) = &confirm.prompt else {
        return;
    };
    let Ok(camera) = cam_query.single() else {
        return;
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
    let cost_line = format!(
        "{}: {} Gold",
        ui_strings.get_or("PARAM_REPAIRING_CHARGES", "Repairing cost"),
        prompt.cost
    );
    // Captured out of the button loop so the root can point Enter and Escape at
    // them.
    let mut confirm_button = None;
    let mut close_button = None;
    let root = commands
        .spawn((
            RepairConfirmRoot,
            Name::from("Repair Confirm"),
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
                        height: Val::Px(110.0 * s),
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
                        Text::new(prompt.message.clone()),
                        text_font(font_index_px(0)),
                        TextColor(NAME_COLOR),
                        TextLayout::justify(Justify::Center),
                        abs_node((10.0, 10.0, 220.0, 34.0), s),
                        Pickable::IGNORE,
                    ));
                    panel.spawn((
                        Text::new(cost_line),
                        text_font(font_index_px(0)),
                        TextColor(PRICE_COLOR),
                        TextLayout::justify(Justify::Center),
                        abs_node((10.0, 48.0, 220.0, 14.0), s),
                        Pickable::IGNORE,
                    ));
                    for (button, key, fallback, x) in [
                        (RepairConfirmButton::Ok, "UIIT_CTL_CONFIRM", "Confirm", 35.0),
                        (
                            RepairConfirmButton::Cancel,
                            "UIIT_CTL_CANCEL",
                            "Cancel",
                            125.0,
                        ),
                    ] {
                        let is_ok = matches!(button, RepairConfirmButton::Ok);
                        let mut spawned = panel.spawn((
                            button,
                            Button,
                            Hovered::default(),
                            abs_node((x, 66.0, 80.0, 24.0), s),
                            ImageNode {
                                image: button_style.normal.clone(),
                                image_mode: NodeImageMode::Stretch,
                                ..default()
                            },
                            button_style.clone(),
                        ));
                        spawned.observe(on_repair_confirm_button);
                        if is_ok {
                            confirm_button = Some(spawned.id());
                        } else {
                            close_button = Some(spawned.id());
                        }
                        spawned.with_children(|b| {
                            b.spawn((
                                Text::new(ui_strings.get_or(key, fallback).to_string()),
                                text_font(font_index_px(0)),
                                TextColor(Color::WHITE),
                                TextLayout::justify(Justify::Center),
                                Node {
                                    position_type: PositionType::Absolute,
                                    top: Val::Px(5.0 * s),
                                    width: Val::Percent(100.0),
                                    ..default()
                                },
                                Pickable::IGNORE,
                            ));
                        });
                    }
                });
        })
        .id();
    if let Some((confirm_button, close_button)) = confirm_button.zip(close_button) {
        commands
            .entity(root)
            .insert((HudDialog { confirm_button }, HudWindow { close_button }));
    }
}

/// Confirm sends the EXPERIMENTAL 0x703E request; Cancel just closes.
fn on_repair_confirm_button(
    activate: On<Activate>,
    buttons: Query<&RepairConfirmButton>,
    state: Res<crate::plugins::hud::store::model::StoreState>,
    out: NetOut,
    mut confirm: ResMut<crate::plugins::hud::store::model::RepairConfirm>,
) {
    use crate::plugins::hud::store::model::RepairOp;
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    let Some(prompt) = confirm.prompt.take() else {
        return;
    };
    if matches!(button, RepairConfirmButton::Cancel) {
        return;
    }
    let Some(session) = &state.session else {
        return;
    };
    let request = match prompt.op {
        RepairOp::One(slot) => packets::agent::inventory::ItemRepairRequest::One {
            slot,
            npc_unique_id: session.npc_id,
        },
        RepairOp::All => packets::agent::inventory::ItemRepairRequest::All {
            npc_unique_id: session.npc_id,
        },
    };
    info!("store: sending {:?} (experimental 0x703E v2)", request);
    out.send(request);
}

/// The shop's X ends the whole conversation: the store session lives inside
/// the talk session, so closing it sends the 0x704B close and takes the NPC
/// dialog down with it (rather than falling back to the dialog, which would
/// leave the client showing a conversation the server has ended).
fn on_close_button(
    _: On<Activate>,
    out: NetOut,
    mut state: ResMut<StoreState>,
    mut dialog: ResMut<crate::plugins::hud::npc_dialog::model::NpcDialogState>,
    mut sale: ResMut<super::closing::BargainSale>,
) {
    if !sale.may_leave() {
        return;
    }
    if let Some(session) = state.session.take() {
        out.send(CloseTalkRequest {
            unique_id: session.npc_id,
        });
    }
    *dialog = crate::plugins::hud::npc_dialog::model::NpcDialogState::Closed;
}

fn on_tab_press(activate: On<Activate>, tabs: Query<&StoreTabCell>, mut state: ResMut<StoreState>) {
    let Ok(cell) = tabs.get(activate.entity) else {
        return;
    };
    if let Some(session) = &mut state.session {
        if session.tab != cell.tab {
            session.tab = cell.tab;
        }
    }
}

fn on_page_press(
    activate: On<Activate>,
    buttons: Query<&PageButton>,
    mut state: ResMut<StoreState>,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    let Some(session) = &mut state.session else {
        return;
    };
    let entries = page_entries(&session.layout);
    let old_group = current_entry(session).0;
    match button {
        PageButton::Prev if session.page > 0 => session.page -= 1,
        PageButton::Next if session.page + 1 < entries.len() => session.page += 1,
        _ => return,
    }
    // switching to another tab group resets the tab selection
    if entries.get(session.page).map(|entry| entry.0) != Some(old_group) {
        session.tab = 0;
    }
}

/// Publish what is under the cursor for the shared item tooltip
/// (`inventory::tooltip`), the way the storage window publishes its hovered
/// item — polled from the cells' `Hovered` components, since neither the goods
/// grid nor the repurchase strip carries Over/Out observers.
///
/// Suppressed mid-carry, matching the inventory and storage tooltips.
pub fn track_store_hover(
    state: Res<StoreState>,
    goods: Query<(&StoreSlotCell, &Hovered)>,
    sold: Query<(&BuybackSlot, &Hovered)>,
    carry: Res<StoreCarry>,
    inv_state: Res<InventoryState>,
    tables: Res<Tables>,
    tax: TownTax,
    mut hover: ResMut<StoreHover>,
) {
    let item_index = &tables.item_index;
    if carry.0.is_some() || inv_state.drag.is_some() {
        hover.set_if_neq(StoreHover::Nothing);
        return;
    }
    let good = goods.iter().find(|(_, hovered)| hovered.get());
    let good = good.and_then(|(cell, _)| {
        let good = good_at(state.session.as_ref()?, cell.cell)?;
        let prices = good.prices().into_iter();
        Some(StoreHover::Good {
            ref_id: item_index.id(&good.item_codename)? as u32,
            prices: prices
                .map(|one| (one.0, due(one, 1, tax.percent())))
                .collect(),
        })
    });
    let sold = sold.iter().find(|(_, hovered)| hovered.get());
    let sold = sold.and_then(|(slot, _)| state.buyback.get(usize::from(slot.0)));
    let sold = sold.map(|item| StoreHover::Sold(item.clone()));
    hover.set_if_neq(good.or(sold).unwrap_or_default());
}

/// Press on a good: start the vanilla buy carry — a ghost icon sticks to the
/// cursor; dropping it on the (open) inventory grid opens the quantity
/// modal, releasing anywhere else cancels.
fn on_good_press(
    press: On<PointerPress>,
    cells: Query<&StoreSlotCell>,
    state: Res<StoreState>,
    tables: Res<Tables>,
    tax: TownTax,
    cam_query: Query<Entity, With<Camera2d>>,
    mut carry: ResMut<StoreCarry>,
    asset_server: Res<AssetServer>,
    mut quick: QuickHand,
    mut commands: Commands,
) {
    let item_index = &tables.item_index;
    let item_data = &tables.item_data;
    let names = &tables.text_names;
    if press.button != PointerButton::Primary {
        return;
    }
    if carry.0.is_some() {
        return;
    }
    let Ok(cell) = cells.get(press.entity) else {
        return;
    };
    let Some(session) = &state.session else {
        return;
    };
    let Some(good) = good_at(session, cell.cell) else {
        return;
    };
    let Some(ref_id) = item_index.id(&good.item_codename) else {
        return;
    };
    let row = item_data.get(&ref_id);
    let name = row
        .and_then(|row| row.name_key())
        .and_then(|key| names.name(key))
        .unwrap_or(&good.item_codename)
        .to_string();
    let per_piece = good.per_piece(item_data.item_class(ref_id as u32));
    let max = match per_piece {
        true => ShopGood::MOST_PIECES,
        false => row
            .and_then(|row| row.max_stack())
            .unwrap_or(1)
            .clamp(1, u16::MAX as u32) as u16,
    };
    let (group, _) = current_entry(session);
    let prompt = QuantityPrompt {
        trade: Trade::Buy {
            tab: session.layout.wire_tab_index(group, session.tab),
            slot: good.slot,
            opt_level: good.opt_level,
        },
        ref_id,
        name,
        prices: good.prices(),
        tax: tax.percent(),
        max,
        npc_id: session.npc_id,
    };
    let singly = per_piece || row.is_some_and(|row| row.is_cash());
    let at_once = QuantityPrompt {
        max: if singly { 1 } else { max },
        ..prompt.clone()
    };
    if quick.takes(QuickTrade::Buy(at_once)) {
        return;
    }

    let mut ghost = commands.spawn((
        StoreGhost,
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(-1000.0),
            top: Val::Px(-1000.0),
            width: Val::Px(SLOT_SIZE * hud_scale()),
            height: Val::Px(SLOT_SIZE * hud_scale()),
            ..default()
        },
        layer::DRAGGED,
        Pickable::IGNORE,
    ));
    if let Some(icon) = row.and_then(|row| row.icon_path()) {
        ghost.insert(ImageNode {
            image: asset_server.load(icon),
            image_mode: NodeImageMode::Stretch,
            ..default()
        });
    }
    if let Ok(camera) = cam_query.single() {
        ghost.insert(UiTargetCamera(camera));
    }
    carry.0 = Some(StoreCarryData {
        prompt,
        ghost: ghost.id(),
        just_picked: true,
    });
}

/// Cursor-follow for the buy-carry ghost (same as the inventory's).
pub fn update_store_ghost(
    screen: sro_ui::screen::UiScreen,
    mut ghosts: Query<&mut Node, With<StoreGhost>>,
) {
    if ghosts.is_empty() {
        return;
    }
    let Some(cursor) = screen.cursor() else {
        return;
    };
    let size = SLOT_SIZE * hud_scale();
    for mut node in ghosts.iter_mut() {
        node.left = Val::Px(cursor.x - size / 2.0);
        node.top = Val::Px(cursor.y - size / 2.0);
    }
}

/// Finish the buy carry with the inventory's dual semantics: a hold-drag
/// released over the open inventory's grid drops (quantity modal), releasing
/// while still over the store keeps carrying (vanilla click-carry), and a
/// later click either drops (over the grid) or cancels.
pub fn finish_store_carry(
    buttons: Res<ButtonInput<MouseButton>>,
    inv_state: Res<InventoryState>,
    store_cells: Query<&Hovered, With<StoreSlotCell>>,
    mut carry: ResMut<StoreCarry>,
    mut modal: ResMut<QuantityModal>,
    mut commands: Commands,
) {
    if carry.0.is_none() {
        return;
    }
    let over_inventory = inv_state.hovered_slot.is_some();
    let over_store_cell = store_cells.iter().any(|hovered| hovered.get());
    let mut finish = |carry: &mut StoreCarry, drop: bool, modal: &mut QuantityModal| {
        let Some(data) = carry.0.take() else {
            return;
        };
        commands.entity(data.ghost).despawn();
        if drop {
            modal.prompt = Some(data.prompt);
        }
    };

    if buttons.just_pressed(MouseButton::Left) {
        let data = carry.0.as_mut().expect("checked above");
        if data.just_picked {
            // the pickup press itself
            data.just_picked = false;
        } else {
            finish(&mut carry, over_inventory, &mut modal);
            return;
        }
    }
    if buttons.just_released(MouseButton::Left) {
        if over_inventory {
            finish(&mut carry, true, &mut modal);
        } else if !over_store_cell {
            // released off both the store cells and the bag: cancel; over a
            // store cell the carry survives as a click-carry
            finish(&mut carry, false, &mut modal);
        }
    }
}

/// Dropping a carried bag item onto the store window (hold-drag release OR
/// the click-carry's second click) opens the sell quantity modal. The
/// inventory's own carry state (`InventoryState.drag`) and ghost are taken
/// over here — no move request is sent for this drop.
pub fn sell_drop_on_store(
    buttons: Res<ButtonInput<MouseButton>>,
    till: Till,
    store_roots: Query<&Hovered, With<StoreWindowRoot>>,
    ghosts: Query<Entity, With<crate::plugins::hud::inventory::ui::DragGhost>>,
    mut inv_state: ResMut<InventoryState>,
    (mut modal, mut sale): (ResMut<QuantityModal>, ResMut<SaleForGood>),
    mut commands: Commands,
) {
    if !buttons.just_released(MouseButton::Left) && !buttons.just_pressed(MouseButton::Left) {
        return;
    }
    if till.store.session.is_none() {
        return;
    }
    let Some(slot) = inv_state.drag else {
        return;
    };
    if !store_roots.iter().any(|hovered| hovered.get()) {
        return;
    }
    inv_state.drag = None;
    for ghost in ghosts.iter() {
        commands.entity(ghost).despawn();
    }
    let Some(item) = till.item(slot) else {
        return;
    };
    let Some(prompt) = till.sale(item) else {
        info!("store: ref {} cannot be sold to NPCs", item.ref_id);
        return;
    };
    if till.gives_back(item) {
        modal.prompt = Some(prompt);
    } else {
        *sale = SaleForGood {
            prompt: Some(prompt),
            at_once: false,
        };
    }
}

/// What the open store takes from the player's own bag.
#[derive(SystemParam)]
pub struct Till<'w, 's> {
    store: Res<'w, StoreState>,
    inventories: Query<'w, 's, &'static Inventory, With<Player>>,
    prices: Res<'w, GoodsPrices>,
    tax: TownTax<'w>,
    pub(super) tables: Res<'w, Tables>,
}

impl Till<'_, '_> {
    pub(super) fn item(&self, slot: u8) -> Option<&InventoryItem> {
        self.inventories.single().ok()?.get(slot)
    }

    /// The sale of `item`, or `None` if no NPC buys it.
    pub(super) fn sale(&self, item: &InventoryItem) -> Option<QuantityPrompt> {
        let npc_id = self.store.session.as_ref()?.npc_id;
        let trade = Trade::Sell { slot: item.slot };
        let prompt = prompt_at_npc_price(trade, item, &self.prices, npc_id, &self.tables)?;
        Some(QuantityPrompt {
            tax: -self.tax.percent(),
            ..prompt
        })
    }

    /// Whether the player can buy `item` back.
    pub(super) fn gives_back(&self, item: &InventoryItem) -> bool {
        let row = self.tables.item_data.get(&(item.ref_id as i32));
        row.is_some_and(|row| row.can_be_bought_back()) && item.rent.rent_type == 0
    }
}

/// The prompt for an item at the price the NPC pays, which is also what it takes to give the item
/// back, free of the tax. `None` for an item no NPC buys (quest/mall).
fn prompt_at_npc_price(
    trade: Trade,
    item: &InventoryItem,
    prices: &GoodsPrices,
    npc_id: u32,
    tables: &Tables,
) -> Option<QuantityPrompt> {
    let price = prices.paid(&tables.item_data, item.ref_id)?;
    prompt_for_gold(trade, item, price, npc_id, tables)
}

/// The prompt before all of `item` goes into a storage, here and in the one of a
/// guild, which takes `share` of the KeepingFee: 1 for all of it, 2 for half. No
/// deposit is free, and that is what the player reads. The original has 0 for
/// an item without a fee in the storage of the account
/// `[F OpenVSRO, e404152d5]`.
pub fn prompt_at_storage(
    request: InventoryOperationRequest,
    item: &InventoryItem,
    share: u64,
    npc_id: u32,
    tables: &Tables,
) -> Option<QuantityPrompt> {
    let each = tables.item_data.get(&(item.ref_id as i32))?.keeping_fee();
    let fee = u64::from(pieces(item)) * each / share;
    prompt_for_gold(Trade::Deposit(request), item, fee.max(1), npc_id, tables)
}

fn prompt_for_gold(
    trade: Trade,
    item: &InventoryItem,
    price: u64,
    npc_id: u32,
    tables: &Tables,
) -> Option<QuantityPrompt> {
    let ref_id = item.ref_id as i32;
    let key = tables.item_data.get(&ref_id)?.name_key();
    let name = key.and_then(|key| tables.text_names.name(key));
    Some(QuantityPrompt {
        trade,
        ref_id,
        name: name.unwrap_or("?").to_string(),
        prices: vec![(ShopCurrency::Gold, price)],
        tax: 0,
        max: pieces(item),
        npc_id,
    })
}

fn pieces(item: &InventoryItem) -> u16 {
    stack_count(item).unwrap_or(1).max(1)
}

/// A click on a repurchase slot asks whether to buy its item back.
fn on_buyback_slot(
    activate: On<Activate>,
    slots: Query<&BuybackSlot>,
    store: Res<StoreState>,
    tables: Res<Tables>,
    prices: Res<GoodsPrices>,
    mut modal: ResMut<QuantityModal>,
) {
    let (Ok(&BuybackSlot(index)), Some(session)) = (slots.get(activate.entity), &store.session)
    else {
        return;
    };
    let Some(item) = store.buyback.get(usize::from(index)) else {
        return;
    };
    let trade = Trade::BuyBack { index };
    modal.prompt = prompt_at_npc_price(trade, item, &prices, session.npc_id, &tables);
}

/// The section of the original's box for the question of a sale.
const QUESTION_SECTION: &str = "MsgBoxStoreConfirm";
/// Its size with one line of price, and how far below it every further line lies
/// `[F OpenVSRO, e404152d5: CIFMessageBox::SetMessageType, CItemMallConfirmBuy::LayoutPriceRows]`.
const QUESTION_SIZE: (f32, f32) = (327.0, 175.0);
const PRICE_PITCH: f32 = 22.0;

// The controls of the section, by their `ID`.
const GROUND: i32 = 70;
const ICON: i32 = 73;
const NAME: i32 = 79;
const COUNT: i32 = 80;
const UP: i32 = 81;
const DOWN: i32 = 82;
const OK: i32 = 83;
const CANCEL: i32 = 84;
const PRICE: i32 = 85;
const PRICE_LABEL: i32 = 86;
const PRICE_UNIT: i32 = 87;
/// A line of price, with the frame and the ground of its amount.
const PRICE_LINE: [i32; 5] = [PRICE, PRICE_LABEL, PRICE_UNIT, 88, 1];

/// Those the code works with.
const NEEDED: [i32; 10] = [
    ICON,
    NAME,
    COUNT,
    UP,
    DOWN,
    OK,
    CANCEL,
    PRICE,
    PRICE_LABEL,
    PRICE_UNIT,
];

/// What stands before and behind the amount of a line of price: the key and its English. `None`
/// for a currency nobody has named, whose amount stands alone.
/// `[F OpenVSRO, e404152d5: CIFItemMallConfirmSlot::SetRow]`
fn price_words(currency: ShopCurrency) -> Option<[(&'static str, &'static str); 2]> {
    let pieces = ("UIIT_STT_UNIT", "Unit");
    Some(match currency {
        ShopCurrency::Gold => [
            ("UIIT_CTL_WARENETWORK_RESULT_PRICE", "Price"),
            ("UIIT_STT_GOLD", "Gold"),
        ],
        ShopCurrency::Silk => [
            ("UIIT_STT_SILKMALL_SILK", "Silk"),
            ("UIIT_STT_ROLL_OF_CLOTH", "Silk"),
        ],
        ShopCurrency::GuildPoints => [
            ("UIIT_STT_GUILD_POINT", "Guild point (GP)"),
            ("UIIT_STT_GUILD_POINT_GP", "GP"),
        ],
        ShopCurrency::HonorPoints => [
            ("UIIT_STT_TC_HONOR_POINT", "Honor Point"),
            ("UIIT_STT_SILKMALL_P_POINT", "AP"),
        ],
        ShopCurrency::CopperCoins => [("SN_ITEM_ETC_SD_TOKEN_01", "Copper Coin"), pieces],
        ShopCurrency::IronCoins => [("SN_ITEM_ETC_SD_TOKEN_02", "Iron Coin"), pieces],
        ShopCurrency::SilverCoins => [("SN_ITEM_ETC_SD_TOKEN_03", "Silver Coin"), pieces],
        ShopCurrency::GoldCoins => [("SN_ITEM_ETC_SD_TOKEN_04", "Gold Coin"), pieces],
        ShopCurrency::ArenaCoins => [("UIIT_MSG_ARENA_HONORMEDAL", "Arena Coin"), pieces],
        ShopCurrency::Other(_) => return None,
    })
}

/// Draw the question of a sale when there is a new one. On its first opening the file of its
/// layout may still be loading, so a question that is not drawn yet is tried again each frame.
pub fn sync_quantity_modal(
    modal: Res<QuantityModal>,
    existing: Query<Entity, With<ModalRoot>>,
    mut boxes: MessageBoxes,
    mut focus: ResMut<InputFocus>,
    mut amount: ResMut<ModalAmount>,
) {
    if modal.is_changed() {
        for entity in existing.iter() {
            boxes.commands.entity(entity).insert(StoreClosing);
        }
        if modal.prompt.is_none() && !existing.is_empty() {
            focus.clear();
        }
    } else if !existing.is_empty() {
        return;
    }
    let Some(prompt) = &modal.prompt else {
        return;
    };
    let Some(controls) = boxes.controls(QUESTION_SECTION, &NEEDED) else {
        return;
    };
    let further = PRICE_PITCH * prompt.prices.len().saturating_sub(1) as f32;
    let size = (QUESTION_SIZE.0, QUESTION_SIZE.1 + further);
    let root = (ModalRoot, Name::from("Store Quantity Modal"));
    let title = ("UIIT_STT_CONFIRM_BOX", "Confirmation window");
    let Some(question) = boxes.open(root, size, title) else {
        return;
    };
    // buying starts at one piece and selling at the whole stack; what is bought back or stored goes
    // whole, as a transport does
    let (answer, initial) = match prompt.trade {
        Trade::Buy { .. } => (("UIIT_STT_BUY", "Buy"), 1),
        Trade::Sell { .. } | Trade::Transport => (("UIIT_STT_SELL", "Sell"), prompt.max),
        Trade::BuyBack { .. } => (("UIIT_STT_RE_BUY_OBJECT", "Buy back"), prompt.max),
        Trade::Deposit(_) => (("UIIT_STT_DEPOSIT", "Deposit"), prompt.max),
    };
    let fixed = matches!(
        prompt.trade,
        Trade::BuyBack { .. } | Trade::Deposit(_) | Trade::Transport
    );
    let priced = match prompt.trade {
        Trade::Deposit(_) => 1,
        _ => u64::from(initial),
    };
    amount.0 = initial;

    let answers = boxes.draw(&question, further, &controls, |id| {
        [OK, CANCEL].contains(&id)
    });
    let goods = boxes.draw(&question, 0.0, &controls, |id| match id {
        GROUND | OK | CANCEL => false,
        UP | DOWN => !fixed,
        id => !PRICE_LINE.contains(&id),
    });
    for (line, &one) in prompt.prices.iter().enumerate() {
        let down = PRICE_PITCH * line as f32;
        let drawn = boxes.draw(&question, down, &controls, |id| PRICE_LINE.contains(&id));
        let words = price_words(one.0).map(|words| words.map(|word| boxes.word(word)));
        let [label, unit] = words.unwrap_or_default();
        boxes.write(&drawn, PRICE_LABEL, label);
        boxes.write(&drawn, PRICE_UNIT, unit);
        // The control is narrower than its word, and in its middle the word would touch the amount.
        if let Some(&unit) = drawn.by_id.get(&PRICE_UNIT) {
            let mut unit = boxes.commands.entity(unit);
            unit.entry::<Node>()
                .and_modify(|mut node| node.justify_content = JustifyContent::FlexStart);
        }
        let due = due(one, priced, prompt.tax);
        boxes.write(&drawn, PRICE, due.to_string());
        if let Some(&total) = drawn.text_by_id.get(&PRICE) {
            boxes.commands.entity(total).insert(ModalTotalText(one));
        }
    }
    boxes.write(&goods, NAME, prompt.name.clone());
    let answer = boxes.word(answer);
    boxes.write(&answers, OK, answer);
    let (items, characters) = (&boxes.tables.item_data, &boxes.tables.character_data);
    let ref_id = &prompt.ref_id;
    let icon = match prompt.trade {
        Trade::Transport => characters.get(ref_id).and_then(|row| row.icon_path()),
        _ => items.get(ref_id).and_then(|row| row.icon_path()),
    };
    if let Some(icon) = icon {
        boxes.picture(goods.by_id[&ICON], icon);
    }
    for (button, drawn, id, art) in [
        (ModalButton::Plus, &goods, UP, "outer/server_up"),
        (ModalButton::Minus, &goods, DOWN, "outer/server_down"),
        (ModalButton::Ok, &answers, OK, "ifcommon/com_button"),
        (ModalButton::Cancel, &answers, CANCEL, "ifcommon/com_button"),
    ] {
        if let Some(&control) = drawn.by_id.get(&id) {
            let mut control = boxes.button(control, art);
            control.insert(button).observe(on_modal_button);
        }
    }
    boxes.answers(&question, answers.by_id[&OK], answers.by_id[&CANCEL]);

    let count = goods.by_id[&COUNT];
    if fixed {
        boxes.write(&goods, COUNT, initial.to_string());
        return;
    }
    let mut field = boxes.number_field(count, initial.into(), prompt.max.into());
    let field = field.insert(ModalAmountInput).id();
    // a single piece leaves nothing to type
    if prompt.max > 1 {
        focus.set(field, FocusCause::Navigated);
    }
}

#[allow(clippy::too_many_arguments)]
fn on_modal_button(
    activate: On<Activate>,
    buttons: Query<&ModalButton>,
    out: NetOut,
    amount: Res<ModalAmount>,
    mut inputs: Query<(Entity, &mut EditableText), With<ModalAmountInput>>,
    mut focus: ResMut<InputFocus>,
    mut modal: ResMut<QuantityModal>,
    mut pending: ResMut<PendingStoreOp>,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    let Some(prompt) = modal.prompt.clone() else {
        return;
    };
    // +/- steer the text input; `sync_modal_amount` parses it back. The press on the button took
    // the focus, and the next number is typed all the same.
    let mut set_amount = |value: u16| {
        let Ok((entity, mut field)) = inputs.single_mut() else {
            return;
        };
        write_number(&mut field, value.into());
        focus.set(entity, FocusCause::Navigated);
    };
    match button {
        ModalButton::Minus => {
            set_amount(amount.0.saturating_sub(1).max(1));
        }
        ModalButton::Plus => {
            set_amount((amount.0 + 1).min(prompt.max));
        }
        ModalButton::Cancel => {
            modal.prompt = None;
        }
        ModalButton::Ok => {
            modal.prompt = None;
            trade(prompt, amount.0, &out, &mut pending);
        }
    }
}

/// Asks the NPC for `quantity` pieces of what `prompt` is about.
pub(super) fn trade(
    prompt: QuantityPrompt,
    quantity: u16,
    out: &NetOut,
    pending: &mut PendingStoreOp,
) {
    let npc_unique_id = prompt.npc_id;
    info!("store: sending {:?} x{quantity}", prompt.trade);
    match prompt.trade {
        Trade::Buy {
            tab,
            slot,
            opt_level,
        } => {
            pending.0 = Some(StoreOp::Buy {
                ref_id: prompt.ref_id,
                opt_level,
                quantity,
            });
            let buy = StoreBuyRequest {
                tab,
                slot,
                quantity,
                npc_unique_id,
            };
            let mut prices = prompt.prices.iter();
            let for_tokens = prices.any(|(currency, _)| currency.token().is_some());
            out.send(match for_tokens {
                true => InventoryOperationRequest::BuyForTokens(TokenBuyRequest(buy)),
                false => InventoryOperationRequest::Buy(buy),
            })
        }
        Trade::Sell { slot } => {
            pending.0 = Some(StoreOp::Sell { slot, quantity });
            out.send(InventoryOperationRequest::Sell(StoreSellRequest {
                slot,
                quantity,
                npc_unique_id,
            }))
        }
        Trade::BuyBack { index } => out.send(StoreBuyBackRequest {
            npc_unique_id,
            index,
        }),
        Trade::Deposit(request) => out.send(request),
        Trade::Transport => out.send(TransportSellRequest {
            npc_unique_id,
            kind: SELLS_TRANSPORT,
        }),
    };
}

/// Parse the typed number into [`ModalAmount`] and repaint what is due for it. An empty field
/// counts as 1.
pub fn sync_modal_amount(
    modal: Res<QuantityModal>,
    mut inputs: Query<&mut EditableText, With<ModalAmountInput>>,
    mut amount: ResMut<ModalAmount>,
    mut totals: Query<(&ModalTotalText, &mut Text)>,
) {
    let (Some(prompt), Ok(field)) = (&modal.prompt, inputs.single_mut()) else {
        return;
    };
    let typed = read_number(field, prompt.max.into());
    let count = typed.unwrap_or(1).max(1) as u16;
    if amount.0 != count {
        amount.0 = count;
    }
    for (piece, mut text) in &mut totals {
        let due = due(piece.0, count.into(), prompt.tax).to_string();
        if text.0 != due {
            text.0 = due;
        }
    }
}

/// What the modal asks ends with the talk to its NPC, in the shop as at a
/// storage (walk-away, deselect, another NPC's dialog): the prompt reset lets
/// `sync_quantity_modal` despawn the click-swallowing scrim and clear the input
/// focus.
pub fn clear_modal_with_talk(
    dialog: Res<NpcDialogState>,
    ids: Query<&NetworkId>,
    mut modal: ResMut<QuantityModal>,
    mut sale: ResMut<SaleForGood>,
) {
    let talks_to = dialog.npc().and_then(|npc| ids.get(npc).ok());
    let is_over = |prompt: &Option<QuantityPrompt>| {
        let asks = prompt.as_ref().map(|prompt| prompt.npc_id);
        asks.is_some() && asks != talks_to.map(|id| id.0)
    };
    if is_over(&modal.prompt) {
        modal.prompt = None;
    }
    if is_over(&sale.prompt) {
        sale.prompt = None;
    }
}

/// The buy-carry ends with the store session (parity with the storage window's
/// `end_carry_with_storage`).
pub fn end_carry_with_store(
    state: Res<StoreState>,
    mut carry: ResMut<StoreCarry>,
    mut commands: Commands,
) {
    if state.session.is_none() {
        if let Some(data) = carry.0.take() {
            commands.entity(data.ghost).despawn();
        }
    }
}

/// PostUpdate: despawn store windows/modals marked [`StoreClosing`].
pub fn despawn_closing_store(closing: Query<Entity, With<StoreClosing>>, mut commands: Commands) {
    for entity in closing.iter() {
        commands.entity(entity).despawn();
    }
}

/// OnExit cleanup.
pub fn cleanup_store(
    mut commands: Commands,
    windows: Query<Entity, Or<(With<StoreWindowRoot>, With<ModalRoot>, With<StoreGhost>)>>,
    mut state: ResMut<StoreState>,
    mut modal: ResMut<QuantityModal>,
    mut carry: ResMut<StoreCarry>,
    mut pending: ResMut<PendingStoreOp>,
) {
    for entity in windows.iter() {
        commands.entity(entity).despawn();
    }
    *state = StoreState::default();
    modal.prompt = None;
    carry.0 = None;
    pending.0 = None;
}

/// What the tests of the shop share with those of the storages.
#[cfg(test)]
pub(crate) mod testing {
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::character_data::{ItemTypeData, RentInfo};

    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::shops::{ShopLayout, ShopPage, ShopTab};
    use crate::plugins::hud::store::model::StoreSession;

    /// `pieces` of an item, in slot 13.
    pub(crate) fn stack(ref_id: u32, pieces: u16) -> InventoryItem {
        InventoryItem {
            slot: 13,
            rent: RentInfo::default(),
            ref_id,
            data: ItemTypeData::Expendable {
                stack_count: pieces,
                assimilation_prob: None,
                mag_params: Vec::new(),
            },
        }
    }

    /// A store with these goods, by their code names, for 100 gold each.
    pub(crate) fn store(goods: &[&str]) -> ShopLayout {
        let goods = goods.iter().zip(0..).map(|(code, slot)| ShopGood {
            slot,
            package: format!("PACKAGE_{code}"),
            item_codename: code.to_string(),
            opt_level: 0,
            price: 100,
            currency: ShopCurrency::Gold,
            besides: Vec::new(),
            data: 0,
        });
        let tab = ShopTab {
            name_key: String::new(),
            goods: goods.collect(),
        };
        ShopLayout {
            pages: vec![ShopPage { tabs: vec![tab] }],
        }
    }

    /// The store of this NPC is open.
    pub(crate) fn store_of(npc_id: u32) -> StoreState {
        StoreState {
            session: Some(StoreSession {
                npc: Entity::PLACEHOLDER,
                npc_id,
                title: String::new(),
                layout: default(),
                tab: 0,
                page: 0,
            }),
            ..default()
        }
    }

    /// The tables with item 7, of which one piece costs `fee` to store and is sold for 90.
    pub(crate) fn tables(code_name: &str, fee: u64) -> Tables {
        let mut fields = vec![String::from("0"); 161];
        fields[2] = code_name.to_string();
        fields[17] = String::from("1");
        fields[30] = fee.to_string();
        fields[31] = String::from("90");
        let rows = [(7, crate::assets::textdata::test_row(fields))];
        Tables {
            item_data: ClientItemData::from_data(ItemData(rows.into())),
            ..default()
        }
    }

    /// `drop` has run for a player who lets go of slot 13: 5 pieces of item 7.
    pub(crate) fn drop_slot_13<M>(world: &mut World, drop: impl IntoSystem<(), (), M>) {
        let mut slots = vec![None; 14];
        slots[13] = Some(stack(7, 5));
        world.spawn((Player, Inventory { slots, ..default() }));
        world.insert_resource(InventoryState {
            drag: Some(13),
            ..default()
        });
        let mut buttons = ButtonInput::default();
        buttons.press(MouseButton::Left);
        world.insert_resource(buttons);
        world.init_resource::<QuantityModal>();
        world.run_system_once(drop).expect("the system runs");
        assert_eq!(world.resource::<InventoryState>().drag, None);
    }

    /// What OK sends then and what it costs, at 3 gold a piece.
    pub(crate) fn asks_on_drop<M>(
        world: &mut World,
        drop: impl IntoSystem<(), (), M>,
    ) -> Option<(InventoryOperationRequest, u64)> {
        world.insert_resource(tables("ITEM", 3));
        drop_slot_13(world, drop);
        let prompt = world.resource_mut::<QuantityModal>().prompt.take()?;
        match prompt.trade {
            Trade::Deposit(request) => Some((request, prompt.prices[0].1)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod test {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::text::TextEdit;

    use packets::agent::inventory::StoragePutRequest;

    use super::testing::{stack, store_of, tables};
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::sent_by;
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes};
    use crate::plugins::hud::npc_dialog::model::DialogPage;

    /// Four `GDR_STORE` blocks exist at 370 / 317 / 360 / 317; the 370 one is
    /// gated on `RENEWAL_SHOP_SYSTEM` + `RESTORE_SOLDITEM_INSHOP`, both defined
    /// in the shipped `config/define.txt`. Getting the branch wrong is a 53px
    /// error, so pin the height the shell actually produces.
    #[test]
    fn outer_window_matches_the_live_registry_branch() {
        assert_eq!(
            game_window::outer_size((CONTENT_W, CONTENT_H)),
            VANILLA_OUTER
        );
    }

    /// Every interior rect must be its `ifstore.txt` rect minus the shell's
    /// content origin — computed from `game_window`'s own exports rather than
    /// restated, so a change over there fails here instead of silently
    /// desyncing the window (#314).
    #[test]
    fn interior_rects_sit_on_the_shells_content_origin() {
        // (vanilla x, vanilla y, ours) — GDR_STORE_LAT :1479,
        // _SPIN_PAGE :1424, _DETAIL_BGTILE :1540, _BTN_REPAIR :1462,
        // _BTN_REPAIRALL :1443, _STRETCH_REDEEM :1403, _CHARGY_STATIC :1279.
        let cases = [
            (21.0, 71.0, LATTICE_RECT),
            (102.0, 254.0, SPIN_RECT),
            (40.0, 279.0, DETAIL_RECT),
            (86.0, 332.0, REPAIR_RECT),
            (166.0, 332.0, REPAIR_ALL_RECT),
            (57.0, 285.0, BUYBACK_REDEEM_RECT),
            (7.0, 300.0, BUYBACK_LABEL_RECT),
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

    /// The repurchase slots run on a 35px pitch, not the main grid's 36. At 36
    /// the fifth slot's right edge would land past the 188px width of
    /// `com_redeem_window.ddj`, i.e. art overrunning its own frame.
    #[test]
    fn buyback_slots_use_a_35px_pitch_inside_the_redeem_frame() {
        for pair in BUYBACK_SLOT_XS.windows(2) {
            assert_eq!(pair[1] - pair[0], 35.0);
        }
        let first = BUYBACK_SLOT_XS[0];
        let last_right = BUYBACK_SLOT_XS[4] + BUYBACK_SLOT_SIZE;
        assert!(
            first >= BUYBACK_REDEEM_RECT.0,
            "first slot inside the frame"
        );
        assert!(
            last_right <= BUYBACK_REDEEM_RECT.0 + BUYBACK_REDEEM_RECT.2,
            "fifth slot inside the frame"
        );
        // GDR_STORE_ICON_SLOT_* are all y 289.
        assert_eq!(BUYBACK_SLOT_Y, 289.0 - game_window::CONTENT_TOP);
    }

    const BUY: Trade = Trade::Buy {
        tab: 0,
        slot: 0,
        opt_level: 0,
    };

    /// The question of a trade of up to `max` pieces with NPC 7.
    fn question(trade: Trade, max: u16, prices: &[(ShopCurrency, u64)]) -> QuantityModal {
        QuantityModal {
            prompt: Some(QuantityPrompt {
                trade,
                ref_id: 4,
                name: String::from("HP Recovery potion"),
                prices: prices.to_vec(),
                tax: 0,
                max,
                npc_id: 7,
            }),
        }
    }

    /// That question in its box.
    fn asked(trade: Trade, max: u16, prices: &[(ShopCurrency, u64)]) -> App {
        let mut app = box_app();
        app.init_resource::<ModalAmount>()
            .insert_resource(question(trade, max, prices))
            .add_systems(Update, (sync_quantity_modal, sync_modal_amount).chain());
        app.update();
        file_comes(&mut app, QUESTION_SECTION, ICON..=PRICE_UNIT);
        app
    }

    /// What stores the whole of slot 13.
    fn deposit() -> InventoryOperationRequest {
        InventoryOperationRequest::InventoryToStorage(StoragePutRequest {
            source: 13,
            target: 4,
            npc_unique_id: 7,
        })
    }

    /// Buying starts at one piece, selling at the whole stack; what is bought back or stored goes
    /// whole, and nobody types there. A single piece leaves nothing to type either.
    /// `[F OpenVSRO, e404152d5: CItemMallConfirmBuy::InitializePurchaseDetails,
    /// CIFInventory::OpenSellDialog, CIFInventory::OpenBuybackDialog,
    /// CIFInventory::OpenStorageDepositDialog]`
    #[test]
    fn a_question_opens_with_the_amount_of_its_trade() {
        let sell = Trade::Sell { slot: 13 };
        let back = Trade::BuyBack { index: 0 };
        // the trade and its most; then the amount, the field and whether one types into it, and
        // how many buttons there are
        for (trade, max, amount, typed, focused, buttons) in [
            (BUY, 50, 1, Some("1"), true, 4),
            (sell.clone(), 50, 50, Some("50"), true, 4),
            (sell, 1, 1, Some("1"), false, 4),
            (back, 50, 50, None, false, 2),
            (Trade::Deposit(deposit()), 50, 50, None, false, 2),
            (Trade::Transport, 1, 1, None, false, 2),
        ] {
            let mut app = asked(trade.clone(), max, &[(ShopCurrency::Gold, 30)]);
            let world = app.world_mut();
            assert_eq!(world.resource::<ModalAmount>().0, amount, "{trade:?}");
            let field = world
                .query_filtered::<(Entity, &EditableText), With<ModalAmountInput>>()
                .single(world)
                .ok();
            let text = field.map(|(_, field)| field.value().to_string());
            assert_eq!(text.as_deref(), typed, "{trade:?}");
            let focus = world.resource::<InputFocus>().get();
            assert_eq!(focus, field.map(|(entity, _)| entity).filter(|_| focused));
            let drawn = world.query::<&ModalButton>().iter(world).count();
            assert_eq!(drawn, buttons, "{trade:?}");
        }
    }

    /// The honour blade costs both, and nobody buys one knowing only its gold. The answers make
    /// room for the second line.
    #[test]
    fn every_currency_has_a_line_of_its_own() {
        let prices = [
            (ShopCurrency::Gold, 2700000),
            (ShopCurrency::HonorPoints, 1000),
        ];
        let mut app = asked(BUY, 5, &prices);
        let world = app.world_mut();
        let mut due: Vec<String> = world
            .query_filtered::<&Text, With<ModalTotalText>>()
            .iter(world)
            .map(|text| text.0.clone())
            .collect();
        due.sort();
        assert_eq!(due, ["1000", "2700000"]);

        let mut dialogs = world.query::<&HudDialog>();
        let ok = dialogs.single(world).expect("one question").confirm_button;
        let answers = world.get::<ChildOf>(ok).expect("on the plate").parent();
        let lower = abs_node((0.0, PRICE_PITCH, 0.0, 0.0), hud_scale()).top;
        assert_eq!(world.get::<Node>(answers).map(|node| node.top), Some(lower));
    }

    /// Of an arrow for 3 gold alone there would be no tax.
    #[test]
    fn a_tax_is_on_the_gold_for_all_pieces() {
        let of_all = |currency| [0, 10, -10].map(|tax| due((currency, 3), 250, tax));
        assert_eq!(of_all(ShopCurrency::Gold), [750, 825, 675]);
        assert_eq!(of_all(ShopCurrency::Silk), [750; 3]);
    }

    /// `[F OpenVSRO, e404152d5: CGInterface::SendItemMovePacket]`
    #[test]
    fn what_costs_tokens_is_bought_for_tokens() {
        let buy = StoreBuyRequest {
            tab: 0,
            slot: 0,
            quantity: 2,
            npc_unique_id: 7,
        };
        let for_coins = TokenBuyRequest(buy.clone());
        for (currency, want) in [
            (
                ShopCurrency::HonorPoints,
                InventoryOperationRequest::Buy(buy),
            ),
            (
                ShopCurrency::ArenaCoins,
                InventoryOperationRequest::BuyForTokens(for_coins),
            ),
        ] {
            let prices = [(ShopCurrency::Gold, 30), (currency, 1)];
            let prompt = question(BUY, 5, &prices).prompt.expect("asked");
            let sent = sent_by(move |out: NetOut| {
                trade(prompt.clone(), 2, &out, &mut PendingStoreOp::default());
            });
            let want = sent_by(move |out: NetOut| {
                out.send(want.clone());
            });
            assert_eq!(sent, want, "{currency:?}");
        }
    }

    /// The fee is for the whole stack. The storage hears of it with the answer, once.
    #[test]
    fn a_deposit_costs_its_fee_and_goes_out_with_the_answer() {
        let mut app = asked(Trade::Deposit(deposit()), 50, &[(ShopCurrency::Gold, 75)]);
        app.init_resource::<PendingStoreOp>();
        let (connection, _peer) = SilkroadConnection::loopback();
        let world = app.world_mut();
        world.spawn((connection, AgentConnection));
        let mut due = world.query_filtered::<&Text, With<ModalTotalText>>();
        assert_eq!(due.single(world).expect("one line").0, "75");

        let entity = control(world, OK).expect("the box is drawn");
        for _ in 0..2 {
            world.trigger(Activate { entity });
        }
        let mut servers = world.query::<&SilkroadConnection>();
        let sent = servers.single(world).expect("one server").queued();
        let want = sent_by(|out: NetOut| {
            out.send(deposit());
        });
        assert_eq!(sent, want);
        assert!(world.resource::<QuantityModal>().prompt.is_none());
    }

    /// The fee of a guild's storage is rounded down, and no deposit is free.
    #[test]
    fn a_deposit_costs_the_fee_of_every_piece() {
        for (pieces, each, share, fee) in [(5, 3, 1, 15), (5, 3, 2, 7), (1, 1, 2, 1), (5, 0, 1, 1)]
        {
            let item = stack(7, pieces);
            let prompt = prompt_at_storage(deposit(), &item, share, 7, &tables("ITEM", each));
            let prices = prompt.map(|prompt| prompt.prices);
            let want = vec![(ShopCurrency::Gold, fee)];
            assert_eq!(prices, Some(want), "{pieces} of {each}, share {share}");
        }
    }

    #[test]
    fn a_question_ends_with_the_talk_to_its_npc() {
        for (talks_to, stays) in [(Some(7), true), (Some(8), false), (None, false)] {
            let mut world = World::new();
            let npc = talks_to.map(|id| world.spawn(NetworkId(id)).id());
            world.insert_resource(match npc {
                Some(npc) => NpcDialogState::Open {
                    npc,
                    page: DialogPage::Options,
                    offers: vec![],
                },
                None => NpcDialogState::Closed,
            });
            let asked = question(BUY, 50, &[(ShopCurrency::Gold, 30)]);
            world.insert_resource(SaleForGood {
                prompt: asked.prompt.clone(),
                at_once: false,
            });
            world.insert_resource(asked);
            world.run_system_once(clear_modal_with_talk).unwrap();
            let asks = world.resource::<QuantityModal>().prompt.is_some();
            let asks_first = world.resource::<SaleForGood>().prompt.is_some();
            assert_eq!((asks, asks_first), (stays, stays), "talks to {talks_to:?}");
        }
    }

    #[test]
    fn a_number_above_the_stack_becomes_the_stack() {
        let mut app = asked(BUY, 50, &[(ShopCurrency::Gold, 30)]);
        let world = app.world_mut();
        let mut fields = world.query_filtered::<&mut EditableText, With<ModalAmountInput>>();
        *fields.single_mut(world).expect("one field") = EditableText::new("99");
        app.update();

        let world = app.world_mut();
        assert_eq!(world.resource::<ModalAmount>().0, 50);
        let edits = &fields.single(world).expect("one field").pending_edits;
        let corrected = [TextEdit::SelectAll, TextEdit::Insert("50".into())];
        assert!(edits.ends_with(&corrected), "{edits:?}");
        let mut due = world.query_filtered::<&Text, With<ModalTotalText>>();
        assert_eq!(due.single(world).expect("one line").0, "1500");
    }

    /// The last sale is the leftmost slot and keeps its place in the list, which
    /// is what the request names. What lies in stacks has its number.
    #[test]
    fn the_buyback_strip_starts_with_the_last_sale() {
        use crate::assets::textdata::itemdata::ItemData;

        let mut fields = vec![String::from("0"); 161];
        fields[2] = String::from("ITEM_CH_SPEAR_11_A_RARE");
        fields[54] = String::from("item\\china\\weapon\\icon_spear.ddj");
        fields[57] = String::from("50");
        let rows = [(7, crate::assets::textdata::test_row(fields))];
        let item_data = ClientItemData::from_data(ItemData(rows.into()));

        let strip = buyback_strip(&[stack(7, 1), stack(9, 12)], &item_data);
        let spear = "media://icon/item/china/weapon/icon_spear.ddj";
        let first = BuybackSlotArt {
            icon: Some(spear.to_string()),
            edge: SlotEdge::Rare,
            count: StackCount(Some(1)),
        };
        // ref id 9 is not in itemdata: occupied, but no picture and no number
        let last = BuybackSlotArt {
            icon: None,
            edge: SlotEdge::None,
            count: StackCount(None),
        };
        assert_eq!(strip, [(1, last), (0, first)]);
    }

    /// The buttons go by what the NPC offers, not by its goods: this shop has none.
    #[test]
    fn whoever_offers_to_repair_does_so_without_goods() {
        for (offers, buttons) in [(vec![1, REPAIR], 2), (vec![1], 0)] {
            let mut app = box_app();
            let npc = app.world_mut().spawn_empty().id();
            app.insert_resource(store_of(7))
                .insert_resource(NpcDialogState::Open {
                    npc,
                    page: DialogPage::Options,
                    offers,
                })
                .add_systems(Update, sync_store_window);
            app.update();
            let world = app.world_mut();
            let drawn = world.query::<&RepairButton>().iter(world).count();
            assert_eq!(drawn, buttons);
        }
    }
}
