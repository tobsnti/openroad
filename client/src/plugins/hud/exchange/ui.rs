//! Exchange (player trade) window layout + the confirm/approve interaction.
//!
//! Idea: transcribed 1:1 from the user's `resinfo/ifexchange.txt` and
//! `ginterface.txt:514` (`GDR_EXCHANGE`, `mframe_wnd_`, `UIIT_STT_EXCHANGE`),
//! under the branch that is actually compiled — `APPLY_EXCHANGE_UPDATE_1TH`
//! and `UI_UPDATE_2009_FIRST` are both listed in `config/define.txt:17,18`, so
//! the live shell is `ginterface.txt:525`'s **254x361**. That rect is
//! byte-identical to the unguarded fallback at `:530`, so the variant cannot
//! be told apart by size — only by the 12 elements that exist because the two
//! flags are set (see the anti-scam note below).
//!
//! The window is two identical panes stacked vertically. The **partner's** is
//! on top (`GDR_EXCHANGE_OTHER_*`, slot ids 100-111 at y 72/108) and **ours**
//! below (`GDR_EXCHANGE_MY_*`, ids 200-211 at y 215/251); each is a 6x2
//! `com_lattice_` grid of 32x32 slots on a 36px pitch over a gold row, and one
//! button pair sits at the bottom. The side split is taken from the element
//! symbols themselves (`..._OTHER_SLOT_1xx`, `ifexchange.txt:341` /
//! `..._MY_SLOT_2xx`, `:89`). `docs/re/ui/exchange-window.md:37` used to have
//! the two ranges swapped — following it would have rendered our own goods in
//! the partner's pane — but that doc agrees with this code since 2281556.
//!
//! Rects are consumed in **window** space and hung off the shell root rather
//! than the chrome's content container, so the outer window measures the
//! vanilla 254x361 exactly and none of the `-(12,26)` content-offset drift
//! (#310/#313) applies here.
//!
//! Not built, deliberately, and each for a stated reason:
//! - the 11 anti-scam overlay elements at `x=9999` (portrait panes, the
//!   `ch_red.ddj` 9-frame warning flipbook, the floating message box). 9999 is
//!   a "positioned by code" sentinel — several are also wider than the window
//!   itself — so the original's placement is not in the data we hold. [U]
//! - `GDR_EXCHANGE_USER_NAME` (`:68`), the only guarded element with a real
//!   rect. The warning about the partner is told in words ([`super::words`]).
//! - the top and bottom spans of the two `com_lattice_outline_` frames: that
//!   directory ships only six pieces (four corners + two sides, all 4x4 and
//!   all distinct art), with no `mid_up`/`mid_down`, so which piece the
//!   original stretches across those spans is [U]. The six that do exist are
//!   drawn where the data places them unambiguously.

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui_widgets::{Activate, Button};

use packets::agent::character_data::{InventoryItem, ItemTypeData};
use packets::agent::exchange::{
    ExchangeApproveRequest, ExchangeConfirmRequest, ExchangeExitRequest,
};
use packets::agent::spawn_reader::GuildTag;

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::hud::exchange::carry::on_offered_press;
use crate::plugins::hud::exchange::model::{ExchangeSession, ExchangeState};
use crate::plugins::hud::game_window::{self, abs_node, art_piece, tiles};
use crate::plugins::hud::gold_amount::{format_thousands, gold_color};
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::slot::{over_slot, StackCount, SLOT_SIZE};
use crate::plugins::hud::storage::gold::{GoldModal, GoldMove};
use crate::plugins::hud::storage::model::HoverTeller;
use crate::plugins::net::entities::{DisplayName, NetworkEntities};
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::player::Player;
use crate::plugins::textdata::{ClientItemData, ClientUiStrings, Tables};
use crate::plugins::ui_v2::style::ImageButtonStyle;

/// `ginterface.txt:525` — `Rect="200,200,254,361"`, read as (x, y, w, h).
/// The (l, t, r, b) reading is falsified elsewhere in the same file:
/// `GDR_EXCHANGE_NORMALTILE_BG` (`:1185`, `"40,179,174,3"`) would have a
/// negative height.
const VANILLA_W: f32 = 254.0;
const VANILLA_H: f32 = 361.0;

/// Content box chosen so the chrome's own `outer_size` lands back on the
/// vanilla 254x361 rather than growing past it.
const CONTENT_W: f32 = VANILLA_W - 2.0 * (game_window::FRAME_VIS_SIDE + game_window::CHROME_PAD);
const CONTENT_H: f32 = VANILLA_H
    - (game_window::CONTENT_TOP + game_window::CHROME_PAD + game_window::FRAME_VIS_BOTTOM);

/// Opening anchor, in physical px from the viewport's right/top edge, like
/// every other HUD window (inventory 24, store 300, storage 560, character
/// info 620). This is a **placement choice, not a transcribed constant**:
/// `ginterface.txt:525`'s `Rect="200,200,…"` is a top-LEFT origin in the
/// 1024x768 space the layout is authored for, and neither the anchor corner
/// nor the resolution carries over to a right-anchored HUD at the configured
/// 1920x1080. Picked to clear the windows above; the position is draggable and
/// survives a rebuild either way.
const WINDOW_RIGHT: f32 = 900.0;
const WINDOW_TOP: f32 = 60.0;

// --- element rects, all (x, y, w, h) in window space, ifexchange.txt --------

/// `:1043` id 14 — partner pane container.
const OTHER_SUBFRAME: (f32, f32, f32, f32) = (9.0, 38.0, 236.0, 141.0);
/// `:1066` id 13 — own pane container.
const MY_SUBFRAME: (f32, f32, f32, f32) = (9.0, 182.0, 236.0, 141.0);
/// `:857` id 22 / `:837` id 23 — the lattice outlines.
const OTHER_OUTLINE: (f32, f32, f32, f32) = (18.0, 69.0, 218.0, 74.0);
const MY_OUTLINE: (f32, f32, f32, f32) = (18.0, 213.0, 218.0, 74.0);
/// `:818` id 24 / `:799` id 25 — the 6x2 slot grids.
const OTHER_LATTICE: (f32, f32, f32, f32) = (21.0, 72.0, 216.0, 72.0);
const MY_LATTICE: (f32, f32, f32, f32) = (21.0, 216.0, 216.0, 72.0);
/// `:1112` id 20 / `:1089` id 21 — gold-row backdrops.
const OTHER_GOLD_BG: (f32, f32, f32, f32) = (25.0, 143.0, 204.0, 20.0);
const MY_GOLD_BG: (f32, f32, f32, f32) = (25.0, 287.0, 204.0, 20.0);
/// `:780` id 26 / `:761` id 27 — grid/gold dividers.
const OTHER_LINE: (f32, f32, f32, f32) = (14.0, 146.0, 226.0, 4.0);
const MY_LINE: (f32, f32, f32, f32) = (14.0, 290.0, 226.0, 4.0);
/// `:612` id 16 (disabled art) / `:593` id 15 (live button).
const OTHER_MONEY_BTN: (f32, f32, f32, f32) = (40.0, 152.0, 20.0, 20.0);
const MY_MONEY_BTN: (f32, f32, f32, f32) = (40.0, 296.0, 20.0, 20.0);
/// `:650` id 18 / `:631` id 19 — `exc_box.ddj`. Their resinfo rect carries
/// `w=h=0`, i.e. "take the art's own extent"; the DDS header of
/// `interface/exchange/exc_box.ddj` reads 108x20, which is exactly the gap
/// between the money button and the "Gold" label at x=181.
const EXC_BOX_W: f32 = 108.0;
const EXC_BOX_H: f32 = 20.0;
const OTHER_MONEY_BOX: (f32, f32) = (71.0, 152.0);
const MY_MONEY_BOX: (f32, f32) = (71.0, 296.0);
/// `:688` id 13 / `:669` id 14 — the "Gold" captions.
const OTHER_GOLD_LABEL: (f32, f32, f32, f32) = (181.0, 156.0, 24.0, 12.0);
const MY_GOLD_LABEL: (f32, f32, f32, f32) = (181.0, 300.0, 24.0, 12.0);
/// `:1175` id 28 — the seam between the two panes.
const SEAM: (f32, f32, f32, f32) = (40.0, 179.0, 174.0, 3.0);
/// `:745` id 11 / `:718` id 12 — the live branch's button pair. The dead
/// branch puts them at x 96 / 193, which is how the 363-wide variant is told
/// apart from this one.
const BTN_ACTION: (f32, f32, f32, f32) = (50.0, 328.0, 76.0, 24.0);
const BTN_CANCEL: (f32, f32, f32, f32) = (130.0, 328.0, 76.0, 24.0);

/// Slot grid: 12 per pane, 32x32 art on a 36px pitch from x=21.
const SLOT_COLS: usize = 6;
const SLOT_ROWS: usize = 2;
const SLOT_PITCH: f32 = 36.0;
const SLOT_X0: f32 = 21.0;
/// Row origins, straight from the slot blocks. Note the panes are NOT
/// symmetric: the partner's rows sit exactly on its lattice top (y=72,
/// `:572`), while ours sit one pixel above ours (y=215 against a lattice at
/// y=216, `:320` vs `:799`). That one pixel is in the data, so it is kept.
const OTHER_ROW_Y: [f32; SLOT_ROWS] = [72.0, 108.0];
const MY_ROW_Y: [f32; SLOT_ROWS] = [215.0, 251.0];

/// `sframe_wnd_` piece extents, from the DDS headers: 16px corners, a 36px top
/// band and a 16px bottom band.
const SFRAME_SIDE: f32 = 16.0;
const SFRAME_TOP: f32 = 36.0;
const SFRAME_BOTTOM: f32 = 16.0;
/// `com_lattice_outline_` pieces are 4x4.
const OUTLINE_PIECE: f32 = 4.0;

const SFRAME_DIR: &str = "media://interface/frame/sframe_wnd_";
const LATTICE_DIR: &str = "media://interface/ifcommon/lattice_window/com_lattice_";
const OUTLINE_DIR: &str = "media://interface/ifcommon/lattice_window/com_lattice_outline_";
const EXC_BOX_DDJ: &str = "media://interface/exchange/exc_box.ddj";
const EXC_LINE_DDJ: &str = "media://interface/exchange/exc_sub_window_line.ddj";
const MONEY_BTN_DDJ: &str = "media://interface/ifcommon/com_moneybutton.ddj";
const MONEY_BTN_DISABLED_DDJ: &str = "media://interface/ifcommon/com_moneybutton_disable.ddj";
const BG_TILE_A: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_a.ddj";
const BG_TILE_B: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_b.ddj";

/// `FontColor="255,255,255,255"` on both gold captions (`:673`, `:692`);
/// resinfo COLOR is A,R,G,B.
const GOLD_TEXT: Color = Color::srgb_u8(255, 255, 255);
/// `FontColor="255,254,251,216"` on both buttons (`:739`, `:712`).
const BUTTON_TEXT: Color = Color::srgb_u8(254, 251, 216);

#[derive(Component)]
pub struct ExchangeWindowRoot;

/// Marks the previous window for despawn after the rebuild, so the old and new
/// trees never both answer a query in the same frame.
#[derive(Component)]
pub struct ExchangeClosing;

/// Which pane a slot belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExchangeSide {
    /// `GDR_EXCHANGE_OTHER_*`, ids 100-111 — the trade partner, top pane.
    Partner,
    /// `GDR_EXCHANGE_MY_*`, ids 200-211 — us, bottom pane.
    Own,
}

impl ExchangeSide {
    /// The vanilla slot id for this pane's `index`, i.e. 100+i / 200+i.
    fn slot_id(self, index: usize) -> u16 {
        let base = match self {
            ExchangeSide::Partner => 100,
            ExchangeSide::Own => 200,
        };
        base + index as u16
    }

    fn row_origins(self) -> [f32; SLOT_ROWS] {
        match self {
            ExchangeSide::Partner => OTHER_ROW_Y,
            ExchangeSide::Own => MY_ROW_Y,
        }
    }
}

#[derive(Component)]
pub struct ExchangeSlotCell {
    /// Whose offer it is in.
    side: ExchangeSide,
    /// The number in the offer of the item it shows.
    pub index: usize,
}

/// Tell the tooltip which item of the two offers is under the pointer: a slot is a
/// `CIFSlotWithHelp` [F OpenVSRO, e404152d5: CIFExchange].
pub fn track_exchange_hover(
    state: Res<ExchangeState>,
    cells: Query<(&ExchangeSlotCell, &Hovered)>,
    mut tooltip: HoverTeller,
) {
    let pointed = cells.iter().find(|(_, hovered)| hovered.get());
    let pointed = pointed.zip(state.session.as_ref());
    tooltip.tell(pointed.and_then(|((cell, _), session)| {
        let is_here = |item: &&InventoryItem| usize::from(item.slot) == cell.index;
        match cell.side {
            ExchangeSide::Partner => session.partner_items.iter().find(is_here),
            ExchangeSide::Own => session.own_items.iter().map(|own| &own.item).find(is_here),
        }
    }));
}

/// The single action button — confirm while our offer is open, approve once
/// both sides are locked.
#[derive(Component)]
struct ExchangeActionButton;

#[derive(Component)]
struct ExchangeCancelButton;

/// The vanilla slot rect for `index` within a pane, in window space.
fn slot_rect(side: ExchangeSide, index: usize) -> (f32, f32, f32, f32) {
    let (row, col) = (index / SLOT_COLS, index % SLOT_COLS);
    (
        SLOT_X0 + col as f32 * SLOT_PITCH,
        side.row_origins()[row],
        SLOT_SIZE,
        SLOT_SIZE,
    )
}

/// The two who trade.
#[derive(SystemParam)]
pub struct Traders<'w, 's> {
    entities: Res<'w, NetworkEntities>,
    near: Query<'w, 's, (&'static DisplayName, Option<&'static GuildTag>)>,
    own: Query<'w, 's, &'static DisplayName, With<Player>>,
    roster: Res<'w, GuildRoster>,
}

impl Traders<'_, '_> {
    /// Whose things lie in a pane. No words for one who is not there.
    fn line(&self, side: ExchangeSide, partner: u32, ui_strings: &ClientUiStrings) -> String {
        let (name, guild) = match side {
            ExchangeSide::Own => {
                let guild = self.roster.data.as_ref();
                (self.own.single().ok(), guild.map(|guild| &*guild.name))
            }
            ExchangeSide::Partner => {
                let there = self.entities.get(partner);
                let there = there.and_then(|entity| self.near.get(entity).ok());
                let guild = there.and_then(|(_, tag)| tag);
                (there.map(|(name, _)| name), guild.map(|tag| &*tag.name))
            }
        };
        name.map_or_else(String::new, |name| owner_line(&name.0, guild, ui_strings))
    }
}

/// Where the title of a `CIFSubFrame` lies: 10 in from both sides, 7 down, one line high.
fn title_of((x, y, w, _): (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    (x + 10.0, y + 7.0, w - 20.0, font_index_px(0))
}

/// `[F OpenVSRO, e404152d5: CIFExchange::BuildNameLine]`
fn owner_line(name: &str, guild: Option<&str>, ui_strings: &ClientUiStrings) -> String {
    let none = ui_strings.get_or("UIIT_STT_WITH_OUT_GUILD", "Did not join any guild");
    ui_strings
        .get_or("UIIT_STT_SOMEONESITEM_GUILD", "[%s - %s]'s item")
        .replacen("%s", name, 1)
        .replacen("%s", guild.unwrap_or(none), 1)
}

/// Rebuild the window whenever the trade state changes.
pub fn sync_exchange_window(
    state: Res<ExchangeState>,
    traders: Traders,
    existing: Query<(Entity, &Node), With<ExchangeWindowRoot>>,
    (tables, fonts): (Res<Tables>, Res<FontAssets>),
    asset_server: Res<AssetServer>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    let item_data = &tables.item_data;
    if !state.is_changed() {
        return;
    }
    // a dragged position survives the rebuild, as in the storage window
    let mut anchor = (WINDOW_RIGHT, WINDOW_TOP);
    for (entity, node) in existing.iter() {
        if let (Val::Px(right), Val::Px(top)) = (node.right, node.top) {
            anchor = (right, top);
        }
        commands.entity(entity).insert(ExchangeClosing);
    }
    let Some(session) = state.session.as_ref() else {
        return;
    };
    let Ok(camera) = cam_query.single() else {
        warn!("exchange: no 2d camera to attach to");
        return;
    };
    let s = hud_scale();

    let window = game_window::spawn_game_window(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        ui_strings.get_or("UIIT_STT_EXCHANGE", "Exchange"),
        (CONTENT_W, CONTENT_H),
        anchor,
        s,
    );
    commands.entity(window.root).insert(ExchangeWindowRoot);
    // The X is a protocol act, not a hide: it sends 0x7084 like Cancel does.
    commands
        .entity(window.expect_close_button())
        .observe(on_exit_button);

    let text_font = |size: f32| TextFont {
        font: fonts.two.clone().into(),
        font_size: FontSize::Px(text_px(size, s)),
        ..default()
    };

    commands.entity(window.root).with_children(|root| {
        // Body spans the whole window so `ifexchange` rects can be used
        // verbatim. IGNORE so it cannot swallow the title bar's drag/close
        // picking underneath it; the interactive children opt back in.
        root.spawn((
            abs_node((0.0, 0.0, VANILLA_W, VANILLA_H), s),
            Pickable::IGNORE,
            Name::from("Exchange Body"),
        ))
        .with_children(|body| {
            let own_items = session.own_items.iter().map(|own| &own.item).collect();
            for (side, items, gold) in [
                (
                    ExchangeSide::Partner,
                    session.partner_items.iter().collect(),
                    session.partner_gold,
                ),
                (ExchangeSide::Own, own_items, session.own_gold),
            ] {
                spawn_pane(
                    body,
                    &asset_server,
                    &item_data,
                    &ui_strings,
                    &text_font,
                    session,
                    side,
                    items,
                    gold,
                    s,
                );
                let subframe = match side {
                    ExchangeSide::Partner => OTHER_SUBFRAME,
                    ExchangeSide::Own => MY_SUBFRAME,
                };
                let line = font_index_px(0);
                body.spawn((
                    Text(traders.line(side, session.partner_unique_id, ui_strings)),
                    text_font(line),
                    LineHeight::Px(text_px(line, s)),
                    TextColor(Color::WHITE),
                    TextLayout::justify(Justify::Center).with_no_wrap(),
                    abs_node(title_of(subframe), s),
                    Pickable::IGNORE,
                ));
            }

            // seam between the two panes (`:1175` id 28)
            body.spawn(tiles(&asset_server, SEAM, s, BG_TILE_A));

            let button_style = ImageButtonStyle {
                normal: asset_server.load("media://interface/ifcommon/com_button.ddj"),
                hover: asset_server.load("media://interface/ifcommon/com_button_focus.ddj"),
                press: asset_server.load("media://interface/ifcommon/com_button_press.ddj"),
                disable: asset_server.load("media://interface/ifcommon/com_button_disable.ddj"),
            };

            // The one action button. `ifexchange.txt:754` labels it
            // UIIT_CTL_CONFIRM statically and textdata ships no "approve"
            // caption at all, so the text does not change between the two
            // phases — only which opcode the press sends, and whether it is
            // enabled.
            let action_enabled = session.can_confirm() || session.can_approve();
            let mut action = body.spawn((
                ExchangeActionButton,
                Button,
                Hovered::default(),
                abs_node(BTN_ACTION, s),
                ImageNode {
                    image: button_style.normal.clone(),
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                },
                button_style.clone(),
            ));
            action.observe(on_action_button);
            if !action_enabled {
                action.insert(bevy::ui::InteractionDisabled);
            }
            action.with_children(|button| {
                button.spawn((
                    Text::new(ui_strings.get_or("UIIT_CTL_CONFIRM", "Confirm").to_string()),
                    text_font(8.0),
                    TextColor(BUTTON_TEXT),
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

            let mut cancel = body.spawn((
                ExchangeCancelButton,
                Button,
                Hovered::default(),
                abs_node(BTN_CANCEL, s),
                ImageNode {
                    image: button_style.normal.clone(),
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                },
                button_style,
            ));
            cancel.observe(on_exit_button);
            cancel.with_children(|button| {
                button.spawn((
                    Text::new(ui_strings.get_or("UIIT_CTL_CANCEL", "Cancel").to_string()),
                    text_font(8.0),
                    TextColor(BUTTON_TEXT),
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

            // Waiting state: our side is locked and the trade has not
            // completed, so the only thing left is the peer
            // (UIIT_MSG_EXCHANGE_AGREEMENT_WAIT).
            if session.awaiting_approve() {
                body.spawn((
                    Text::new(ui_strings.get_plain_or(
                        "UIIT_MSG_EXCHANGE_AGREEMENT_WAIT",
                        "Waiting for other player's approval.",
                    )),
                    text_font(7.0),
                    TextColor(GOLD_TEXT),
                    TextLayout::justify(Justify::Center),
                    abs_node((9.0, 312.0, 236.0, 12.0), s),
                    Pickable::IGNORE,
                ));
            }
        });
    });
}

/// One pane: sub-frame, outline, slot grid, gold row.
#[allow(clippy::too_many_arguments)]
fn spawn_pane(
    body: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    item_data: &ClientItemData,
    ui_strings: &ClientUiStrings,
    text_font: &impl Fn(f32) -> TextFont,
    session: &ExchangeSession,
    side: ExchangeSide,
    items: Vec<&InventoryItem>,
    gold: u64,
    s: f32,
) {
    let partner = side == ExchangeSide::Partner;
    let subframe = if partner { OTHER_SUBFRAME } else { MY_SUBFRAME };
    let outline = if partner { OTHER_OUTLINE } else { MY_OUTLINE };
    let lattice = if partner { OTHER_LATTICE } else { MY_LATTICE };
    let gold_bg = if partner { OTHER_GOLD_BG } else { MY_GOLD_BG };
    let line = if partner { OTHER_LINE } else { MY_LINE };
    let money_btn = if partner {
        OTHER_MONEY_BTN
    } else {
        MY_MONEY_BTN
    };
    let money_box = if partner {
        OTHER_MONEY_BOX
    } else {
        MY_MONEY_BOX
    };
    let gold_label = if partner {
        OTHER_GOLD_LABEL
    } else {
        MY_GOLD_LABEL
    };

    spawn_subframe(body, asset_server, subframe, s);
    spawn_lattice(body, asset_server, lattice, s);
    spawn_lattice_outline(body, asset_server, outline, s);

    // slots at their exact vanilla rects, over the lattice chrome
    for index in 0..(SLOT_COLS * SLOT_ROWS) {
        let mut cell = body.spawn((
            ExchangeSlotCell { side, index },
            Hovered::default(),
            abs_node(slot_rect(side, index), s),
            // the vanilla control id, so the two panes stay tellable apart in
            // an entity inspector
            Name::from(format!("Exchange Slot {}", side.slot_id(index))),
        ));
        if !partner {
            cell.observe(on_offered_press);
        }
        // in the cell of its number in the offer
        let Some(item) = items.iter().find(|item| usize::from(item.slot) == index) else {
            continue;
        };
        let Some(icon) = item_data
            .get(&(item.ref_id as i32))
            .and_then(|row| row.icon_path())
        else {
            continue;
        };
        let opt_level = match &item.data {
            ItemTypeData::Equipment(equipment) => equipment.opt_level,
            _ => 0,
        };
        cell.with_children(|slot| {
            slot.spawn((
                over_slot(),
                ImageNode {
                    image: asset_server.load(icon),
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                },
                Pickable::IGNORE,
            ));
            slot.spawn(StackCount::of(Some(item), item_data));
            if opt_level > 0 {
                slot.spawn((
                    Text::new(format!("+{opt_level}")),
                    text_font(7.0),
                    TextColor(BUTTON_TEXT),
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

    // gold row: backdrop, divider, money button, amount box, "Gold" caption
    body.spawn(tiles(asset_server, gold_bg, s, BG_TILE_B));
    body.spawn((
        abs_node(line, s),
        ImageNode {
            image: asset_server.load(EXC_LINE_DDJ),
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
        Pickable::IGNORE,
    ));
    // The partner's money control is a CIFStatic wearing the *disabled* art
    // (`:612`), not a button — you can never edit the other side's gold.
    // Ours is a real CIFButton (`:593`), until we lock our offer.
    let editable = !partner && session.offer_open();
    let money_art = asset_server.load(if editable {
        MONEY_BTN_DDJ
    } else {
        MONEY_BTN_DISABLED_DDJ
    });
    let mut money = body.spawn((
        abs_node(money_btn, s),
        ImageNode {
            image: money_art,
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
    ));
    if editable {
        money
            .insert((Button, Hovered::default()))
            .observe(on_money_button);
    } else {
        money.insert(Pickable::IGNORE);
    }
    body.spawn(art_piece(
        asset_server.load(EXC_BOX_DDJ),
        NodeImageMode::Stretch,
        (money_box.0, money_box.1, EXC_BOX_W, EXC_BOX_H),
        s,
    ))
    .with_children(|box_node| {
        // HAlign=2 on both amount statics (`:637`, `:656`) — right aligned.
        box_node.spawn((
            Text::new(format_thousands(gold)),
            text_font(8.0),
            TextColor(gold_color(gold)),
            TextLayout::justify(Justify::Right),
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(6.0 * s),
                top: Val::Px(4.0 * s),
                ..default()
            },
            Pickable::IGNORE,
        ));
    });
    body.spawn((
        Text::new(ui_strings.get_or("UIIT_STT_GOLD", "Gold").to_string()),
        text_font(8.0),
        TextColor(GOLD_TEXT),
        abs_node(gold_label, s),
        Pickable::IGNORE,
    ));
}

/// The 8-piece `sframe_wnd_` sub-panel frame as a 3x3 grid. Border extents are
/// the pieces' own DDS dimensions: 16px sides, a 36px top band, a 16px bottom.
pub(crate) fn spawn_subframe(
    parent: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    rect: (f32, f32, f32, f32),
    s: f32,
) {
    let piece = |name: &str| asset_server.load::<Image>(format!("{SFRAME_DIR}{name}.ddj"));
    parent
        .spawn((
            Node {
                display: Display::Grid,
                grid_template_columns: vec![
                    RepeatedGridTrack::px(1, SFRAME_SIDE * s),
                    RepeatedGridTrack::flex(1, 1.0),
                    RepeatedGridTrack::px(1, SFRAME_SIDE * s),
                ],
                grid_template_rows: vec![
                    RepeatedGridTrack::px(1, SFRAME_TOP * s),
                    RepeatedGridTrack::flex(1, 1.0),
                    RepeatedGridTrack::px(1, SFRAME_BOTTOM * s),
                ],
                ..abs_node(rect, s)
            },
            Pickable::IGNORE,
        ))
        .with_children(|grid| {
            // row-major; the centre stays empty (the panes draw their own)
            for name in [
                Some("left_up"),
                Some("mid_up"),
                Some("right_up"),
                Some("left_side"),
                None,
                Some("right_side"),
                Some("left_down"),
                Some("mid_down"),
                Some("right_down"),
            ] {
                let cell = Node {
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                };
                match name {
                    Some(name) => {
                        grid.spawn((
                            cell,
                            ImageNode {
                                image: piece(name),
                                image_mode: NodeImageMode::Stretch,
                                ..default()
                            },
                            Pickable::IGNORE,
                        ));
                    }
                    None => {
                        grid.spawn((cell, Pickable::IGNORE));
                    }
                }
            }
        });
}

/// The 6x2 `com_lattice_` cell chrome. The quarters are 36x36 and are picked
/// by position exactly as the inventory/storage grids do.
fn spawn_lattice(
    parent: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    rect: (f32, f32, f32, f32),
    s: f32,
) {
    parent
        .spawn((
            Node {
                display: Display::Grid,
                grid_template_columns: RepeatedGridTrack::px(SLOT_COLS as u16, SLOT_PITCH * s),
                grid_template_rows: RepeatedGridTrack::px(SLOT_ROWS as u16, SLOT_PITCH * s),
                ..abs_node(rect, s)
            },
            Pickable::IGNORE,
        ))
        .with_children(|grid| {
            for cell in 0..(SLOT_COLS * SLOT_ROWS) {
                let (row, col) = (cell / SLOT_COLS, cell % SLOT_COLS);
                let quarter = match (row == SLOT_ROWS - 1, col == SLOT_COLS - 1) {
                    (false, false) => "left_up",
                    (false, true) => "right_up",
                    (true, false) => "left_down",
                    (true, true) => "right_down",
                };
                grid.spawn((
                    Node {
                        width: Val::Px(SLOT_PITCH * s),
                        height: Val::Px(SLOT_PITCH * s),
                        ..default()
                    },
                    ImageNode {
                        image: asset_server.load(format!("{LATTICE_DIR}{quarter}.ddj")),
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    },
                    Pickable::IGNORE,
                ));
            }
        });
}

/// `com_lattice_outline_`: four 4x4 corners plus the two vertically stretched
/// sides. The directory ships no `mid_up`/`mid_down`, and the six pieces are
/// all distinct art, so nothing here can stand in for the missing top/bottom
/// spans — they stay undrawn rather than guessed. [U]
fn spawn_lattice_outline(
    parent: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    rect: (f32, f32, f32, f32),
    s: f32,
) {
    let (x, y, w, h) = rect;
    let c = OUTLINE_PIECE;
    for (name, piece_rect) in [
        ("left_up", (x, y, c, c)),
        ("right_up", (x + w - c, y, c, c)),
        ("left_down", (x, y + h - c, c, c)),
        ("right_down", (x + w - c, y + h - c, c, c)),
        ("left_side", (x, y + c, c, h - 2.0 * c)),
        ("right_side", (x + w - c, y + c, c, h - 2.0 * c)),
    ] {
        parent.spawn((
            abs_node(piece_rect, s),
            ImageNode {
                image: asset_server.load(format!("{OUTLINE_DIR}{name}.ddj")),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
            Pickable::IGNORE,
        ));
    }
}

/// The action button sends confirm while our offer is open and approve once
/// both sides are locked — the two-stage lock, from one control.
fn on_action_button(_: On<Activate>, state: Res<ExchangeState>, out: NetOut) {
    let Some(session) = state.session.as_ref() else {
        return;
    };
    if session.can_confirm() {
        out.send(ExchangeConfirmRequest);
    } else if session.can_approve() {
        out.send(ExchangeApproveRequest);
    }
}

fn on_money_button(_: On<Activate>, mut modal: ResMut<GoldModal>) {
    modal.0 = Some(GoldMove::Offer);
}

/// Cancel and the title bar's X both back out of the trade. Neither clears the
/// session: that happens on the 0xB084 ack, so a refused exit cannot leave us
/// showing no window for a trade the server still has open.
fn on_exit_button(_: On<Activate>, out: NetOut) {
    out.send(ExchangeExitRequest);
}

/// Despawn the previous window one frame after the rebuild.
pub fn despawn_closing_exchange(
    closing: Query<Entity, With<ExchangeClosing>>,
    mut commands: Commands,
) {
    for entity in closing.iter() {
        commands.entity(entity).despawn();
    }
}

/// Drop the window and the trade when the world scene is left.
pub fn cleanup_exchange(
    roots: Query<Entity, With<ExchangeWindowRoot>>,
    mut state: ResMut<ExchangeState>,
    mut commands: Commands,
) {
    for entity in roots.iter() {
        commands.entity(entity).despawn();
    }
    state.session = None;
}

#[cfg(test)]
mod test {
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::exchange::StagedItem;

    use super::super::model::test::item;
    use super::*;
    use crate::plugins::hud::storage::model::StorageHoveredItem;

    #[test]
    fn the_tooltip_is_about_the_offered_item_under_the_pointer() {
        for (side, index, told) in [
            (ExchangeSide::Partner, 2, Some(7)),
            (ExchangeSide::Own, 1, Some(8)),
            (ExchangeSide::Own, 2, None),
        ] {
            let mut world = World::new();
            world.init_resource::<StorageHoveredItem>();
            world.insert_resource(ExchangeState {
                session: Some(ExchangeSession {
                    partner_items: vec![item(2, 7)],
                    own_items: vec![StagedItem {
                        bag_slot: 20,
                        item: item(1, 8),
                    }],
                    ..default()
                }),
            });
            world.spawn((ExchangeSlotCell { side, index }, Hovered(true)));
            world
                .run_system_once(track_exchange_hover)
                .expect("the system runs");
            let shown = world.resource::<StorageHoveredItem>().0.as_ref();
            assert_eq!(shown.map(|item| item.ref_id), told, "{side:?} {index}");
        }
    }

    #[test]
    fn a_pane_names_its_owner_and_the_guild() {
        let strings = ClientUiStrings::default();
        let ann = |guild| owner_line("Ann", guild, &strings);
        assert_eq!(ann(Some("Foxes")), "[Ann - Foxes]'s item");
        assert_eq!(ann(None), "[Ann - Did not join any guild]'s item");
    }

    /// The window must measure the vanilla `ginterface.txt:525` 254x361. The
    /// content box is derived from the chrome's own margins for exactly this
    /// reason — the storage/store windows hardcode a `-(12,26)` offset that
    /// #310/#313 show is really `CONTENT_TOP = 36`, which is why they come out
    /// 26 too tall and 10 low.
    #[test]
    fn the_outer_window_measures_the_vanilla_rect() {
        assert_eq!(
            game_window::outer_size((CONTENT_W, CONTENT_H)),
            (VANILLA_W, VANILLA_H)
        );
    }

    /// Slot geometry is the load-bearing part of this window: the partner's
    /// twelve slots must land on ids 100-111 in the TOP pane and ours on
    /// 200-211 BELOW — getting it backwards would show our own goods as the
    /// partner's offer. `docs/re/ui/exchange-window.md:37` stated the opposite
    /// until 2281556; it agrees with this test now, so this is a regression
    /// guard, no longer a documented disagreement.
    #[test]
    fn the_partner_pane_is_the_hundreds_range_and_sits_above_ours() {
        assert_eq!(ExchangeSide::Partner.slot_id(0), 100);
        assert_eq!(ExchangeSide::Partner.slot_id(11), 111);
        assert_eq!(ExchangeSide::Own.slot_id(0), 200);
        assert_eq!(ExchangeSide::Own.slot_id(11), 211);

        // every partner slot is above every own slot
        let lowest_partner = (0..12)
            .map(|i| slot_rect(ExchangeSide::Partner, i).1)
            .fold(f32::MIN, f32::max);
        let highest_own = (0..12)
            .map(|i| slot_rect(ExchangeSide::Own, i).1)
            .fold(f32::MAX, f32::min);
        assert!(
            lowest_partner < highest_own,
            "partner pane must render above the own pane"
        );
    }

    /// Transcribed corners, against `ifexchange.txt:572/341/320/89`. A 36px
    /// pitch from x=21 with 32px art, and the two panes' row origins are NOT
    /// symmetric — ours sit one pixel above their own lattice, which is what
    /// the data says.
    #[test]
    fn slot_rects_match_the_resinfo_corners() {
        assert_eq!(
            slot_rect(ExchangeSide::Partner, 0),
            (21.0, 72.0, 32.0, 32.0)
        );
        assert_eq!(
            slot_rect(ExchangeSide::Partner, 11),
            (201.0, 108.0, 32.0, 32.0)
        );
        assert_eq!(slot_rect(ExchangeSide::Own, 0), (21.0, 215.0, 32.0, 32.0));
        assert_eq!(slot_rect(ExchangeSide::Own, 11), (201.0, 251.0, 32.0, 32.0));

        // the grids sit inside their lattice rects (216 wide = 6 * 36)
        assert_eq!(OTHER_LATTICE.2, SLOT_COLS as f32 * SLOT_PITCH);
        assert_eq!(OTHER_LATTICE.3, SLOT_ROWS as f32 * SLOT_PITCH);
    }

    /// The gold amount box takes its extent from `exc_box.ddj` (108x20 in the
    /// DDS header) because its resinfo rect carries w=h=0. That width is what
    /// makes the row add up: button ends at x=60, box spans 71..179, caption
    /// starts at 181.
    #[test]
    fn the_money_row_tiles_without_overlap() {
        for (btn, boxx, label) in [
            (OTHER_MONEY_BTN, OTHER_MONEY_BOX, OTHER_GOLD_LABEL),
            (MY_MONEY_BTN, MY_MONEY_BOX, MY_GOLD_LABEL),
        ] {
            assert!(btn.0 + btn.2 <= boxx.0, "money button overlaps the box");
            assert!(
                boxx.0 + EXC_BOX_W <= label.0,
                "gold box overlaps the caption"
            );
            assert_eq!(btn.1, boxx.1, "button and box share a baseline");
        }
    }
}
