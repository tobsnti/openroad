//! The action / emote panel (`resinfo/ifaction.txt`) — four sub-frames on one
//! 364x357 MainPopup page.
//!
//! Idea: the panel the under-bar's "Action" row opens is not one window but a
//! page tiled by **four `CIFSubFrame` shells** on `interface\frame\sframe_wnd_`
//! (`ifaction.txt:1387/1349/1330/1368`), each holding a `com_lattice_` grid of
//! 32x32 `CIFSlotWithHelp` slots: 9x2 character controls, two 4x2 pet grids,
//! 9x2 emotes = 52 slots. Like the skill window this is a MainPopup *page*, so
//! page coordinates are our content coordinates and the shell is our own until
//! MainPopup hosting lands (#307).
//!
//! Two things the layout alone gets wrong, and both matter for the build:
//!
//! 1. **`CommandID` is not an action id.** It repeats across panels — the value
//!    `7` sits on slots 207, 307 *and* 407 — so a flat command id would
//!    mis-fire. The identity of a slot is the pair `(group, index)`.
//! 2. **The layout carries no content at all**: all 52 slots have `Text=""`,
//!    `HelpString=""` and `DDJ=""`. The content lives in
//!    `textdata/actionwnddata.txt` ([`Tables::action_commands`]), which binds
//!    `(group, index)` → icon + textuisystem key, and that table is *newer* than
//!    the layout: it assigns 1012/1014-1017 and the COS charm 5000 to slot
//!    indices whose `CommandID=` in `ifaction.txt` is still the bare index
//!    (`10..17`, `7..17`). The table wins; the stale ids are not read here.
//!
//! Geometry is derived, not transcribed, because the data is exactly regular:
//! every lattice is `cols*36 x rows*36` (9x36=324, 4x36=144, 2x36=72) with a
//! 36px pitch and **zero jitter**, and every `com_lattice_outline_` rect is its
//! lattice at `(x-3, y-3, w+2, h+2)` — identically in all four pairs, so the
//! 1px overflow on the right and bottom is authored, uniform, and kept rather
//! than "fixed" into a symmetric inset.
//!
//! The two pet grids are the same widget twice (byte-identical 4x2 blocks that
//! differ only in x), and neither has any row in `actionwnddata.txt`: their
//! content is server-supplied, so they render empty here.

use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};
use sro_ui::tooltip::{TipLine, TipText, Tooltip, TooltipSource};

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::FontAssets;
use crate::core::hands::hands_are_free;
use crate::core::keys::{KeyAction, KeyActionPressed, KeyAppExt};
use packets::agent::prelude::{
    CharacterActionRequest, EmoteRequest, NameFlagsRequest, NAME_FLAG_HELPER,
};
use packets::agent::siege_request::SiegeReturnRequest;
use packets::agent::wait::WaitUpdate;
use sro_textdata::media_path;

use crate::net::out::NetOut;
use crate::plugins::combat::action_slot::drive_action_slot;
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::error_text::Refusal;
use crate::plugins::foes::Strikes;
use crate::plugins::hud::cos_command::CosOrder;
use crate::plugins::hud::exchange::ui::spawn_subframe;
use crate::plugins::hud::focus::FocusSystems;
use crate::plugins::hud::free_pvp::FreePvpState;
use crate::plugins::hud::game_window::{abs_node, box_ground, spawn_game_window};
use crate::plugins::hud::gather::{
    forget_gathering, gather, stop_gathering, stop_gathering_on_esc, GatherOrder, Gathering,
};
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::target_menu::{TargetAction, TargetMenuAction};
use crate::plugins::hud::unavailable::Unavailable;
use crate::plugins::hud::underbar::carry::Carry;
use crate::plugins::hud::underbar::menu_popup::{
    MenuRowTargets, ACADEMY_ROW_ID, ALCHEMY_ROW_ID, AUTO_POTION_ROW_ID, PARTY_MATCH_ROW_ID,
    STALL_ROW_ID,
};
use crate::plugins::hud::underbar::model::SlotAction;
use crate::plugins::nav::ring::Ring;
use crate::plugins::net::entities::RemoteMovement;
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::net::name_flags::NameFlags;
use crate::plugins::net::siege::FortressHolders;
use crate::plugins::player::motion_lock::MoveOrders;
use crate::plugins::player::steer::Bound;
use crate::plugins::player::Player;
use crate::plugins::settings::keymap::KEY_ACTION_PANEL;
use crate::plugins::textdata::Tables;
use crate::scenes::intro_v2::fill_placeholders;

/// The page extent the four sub-frames tile: `0,240,364,117` is the last row,
/// so the page is 364 x (240+117) = 364x357.
const CONTENT_W: f32 = 364.0;
const CONTENT_H: f32 = 357.0;

/// Slot art extent and grid pitch (`32,32` on all 52 blocks; x/y steps of 36
/// with no jitter anywhere in the file).
const SLOT_SIZE: f32 = 32.0;
const SLOT_PITCH: f32 = 36.0;

/// `com_lattice_` quarters are 36x36, `com_lattice_outline_` pieces are 4x4.
const OUTLINE_PIECE: f32 = 4.0;

const LATTICE_DIR: &str = "media://interface/ifcommon/lattice_window/com_lattice_";
const OUTLINE_DIR: &str = "media://interface/ifcommon/lattice_window/com_lattice_outline_";

/// The four `CIFNormalTile` side strips, `3,65` each, flanking the two wide
/// grids only (`ifaction.txt:1254/1273/1292/1311`).
const SIDE_TILES: [(f32, f32, f32, f32); 4] = [
    (16.0, 36.0, 3.0, 65.0),
    (345.0, 36.0, 3.0, 65.0),
    (16.0, 276.0, 3.0, 65.0),
    (345.0, 276.0, 3.0, 65.0),
];

/// Caption band inside a `sframe_wnd_` shell. The 36px top band is the art's;
/// where the caption sits inside it is **ours** — the `CIFSubFrame` blocks carry
/// a `Text=` key but no text rect.
const CAPTION_INSET: (f32, f32, f32) = (10.0, 10.0, 16.0);
/// The four captions are the sub-frames' own text, and the blocks that carry
/// the keys carry the size with them: `GDR_ACTION_BG_{CTRL,SUM,BRU,ACT}`
/// (`ifaction.txt:1330,1349,1368,1387`, indices on `:1336,1355,1374,1393`) are
/// `FontIndex=0` = 9 pt = 12 px ([`font_index_px`]), as are all 68 blocks in
/// the tree. The 9 px here was that legend's *point* value used as pixels.
const CAPTION_FONT: f32 = font_index_px(0);

/// Which of the four sub-frames a slot belongs to. The pair
/// `(ActionPanel, index)` is the slot's identity — `CommandID` is not unique.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionPanel {
    /// `GDR_ACTION_BG_CTRL`, id 1 — 9x2 character controls, slot ids 100-117.
    CharacterControl,
    /// `GDR_ACTION_BG_SUM`, id 3 — 4x2, slot ids 200-207.
    CreatedPet,
    /// `GDR_ACTION_BG_BRU`, id 4 — 4x2, slot ids 300-307.
    SummonedPet,
    /// `GDR_ACTION_BG_ACT`, id 2 — 9x2 emotes, slot ids 400-417.
    Emotes,
}

/// One sub-frame: shell rect, caption key + English fallback, lattice origin,
/// grid size, the `actionwnddata` group that fills it, and the slot-id base.
struct PanelSpec {
    panel: ActionPanel,
    frame: (f32, f32, f32, f32),
    caption_key: &'static str,
    caption_fallback: &'static str,
    origin: (f32, f32),
    cols: usize,
    rows: usize,
    /// `actionwnddata.txt` group column; `None` = server-filled (the pet grids).
    group: Option<u8>,
    slot_id_base: u16,
}

/// The four blocks, in page order. Rects are `ifaction.txt` verbatim; the
/// lattice *sizes* are derived from `cols`/`rows` (see the module note).
const PANELS: [PanelSpec; 4] = [
    PanelSpec {
        panel: ActionPanel::CharacterControl,
        frame: (0.0, 0.0, 364.0, 117.0),
        caption_key: "UIIT_STT_CHARACTER_CONTROL",
        caption_fallback: "Character control",
        origin: (22.0, 36.0),
        cols: 9,
        rows: 2,
        group: Some(1),
        slot_id_base: 100,
    },
    PanelSpec {
        panel: ActionPanel::CreatedPet,
        frame: (0.0, 120.0, 178.0, 117.0),
        caption_key: "UIIT_STT_CONTROL_CREATED_MONSTER",
        caption_fallback: "Created pet",
        origin: (19.0, 156.0),
        cols: 4,
        rows: 2,
        group: None,
        slot_id_base: 200,
    },
    PanelSpec {
        panel: ActionPanel::SummonedPet,
        frame: (186.0, 120.0, 178.0, 117.0),
        caption_key: "UIIT_STT_CONTROL_SUMMONED_MONSTER",
        caption_fallback: "Summoned pet",
        origin: (205.0, 156.0),
        cols: 4,
        rows: 2,
        group: None,
        slot_id_base: 300,
    },
    PanelSpec {
        panel: ActionPanel::Emotes,
        frame: (0.0, 240.0, 364.0, 117.0),
        caption_key: "UIIT_STT_ACTION_EMOTICON",
        caption_fallback: "Emotes",
        origin: (22.0, 276.0),
        cols: 9,
        rows: 2,
        group: Some(4),
        slot_id_base: 400,
    },
];

impl PanelSpec {
    /// `cols*36 x rows*36` at the authored origin — every `CIFLattice` rect in
    /// the file equals exactly this.
    fn lattice(&self) -> (f32, f32, f32, f32) {
        (
            self.origin.0,
            self.origin.1,
            self.cols as f32 * SLOT_PITCH,
            self.rows as f32 * SLOT_PITCH,
        )
    }

    /// The `CIFStretchWnd` outline: the lattice at `(x-3, y-3, w+2, h+2)`.
    fn outline(&self) -> (f32, f32, f32, f32) {
        let (x, y, w, h) = self.lattice();
        (x - 3.0, y - 3.0, w + 2.0, h + 2.0)
    }

    /// Slot `index`, row-major, at its authored 32x32.
    fn slot_rect(&self, index: usize) -> (f32, f32, f32, f32) {
        let (col, row) = (index % self.cols, index / self.cols);
        (
            self.origin.0 + col as f32 * SLOT_PITCH,
            self.origin.1 + row as f32 * SLOT_PITCH,
            SLOT_SIZE,
            SLOT_SIZE,
        )
    }
}

/// Open/closed state of the panel.
#[derive(Resource, Default)]
pub struct ActionWindowState {
    pub open: bool,
}

/// When the character may go back to its guild's fortress again, by [`Time::elapsed`].
#[derive(Resource, Default)]
struct FortressWait(Duration);

impl FortressWait {
    /// For how many seconds more it may not.
    fn seconds(&self, now: Duration) -> u32 {
        self.0.saturating_sub(now).as_secs_f32().ceil() as u32
    }
}

#[derive(Component)]
pub struct ActionWindowRoot;

/// A slot, identified the way the original cannot: by panel and grid index.
#[derive(Component, Clone, Debug)]
pub struct ActionSlot {
    pub panel: ActionPanel,
    pub index: usize,
    /// The action bound to it by `actionwnddata.txt`, if any.
    pub command_id: Option<u32>,
}

pub fn spawn_action_window(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    cameras: Query<Entity, With<Camera2d>>,
    mut state: ResMut<ActionWindowState>,
) {
    let ui_strings = &tables.ui_strings;
    let actions = &tables.action_commands;
    let Ok(camera) = cameras.single() else {
        warn!("action window: no 2d camera to attach to");
        return;
    };
    *state = ActionWindowState::default();
    let s = hud_scale();

    let window = spawn_game_window(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        // The page has no title of its own (MainPopup hosting is #307); the
        // under-bar row that opens it does, so its key is what we show.
        ui_strings.get_or("UIIT_STT_TOGGLE_ACTION", "Action ( A )"),
        (CONTENT_W, CONTENT_H),
        default(),
        s,
    );
    commands.entity(window.root).insert((
        ActionWindowRoot,
        // Shares the MainPopup wndpos slot with the other pages of the
        // original's single frame — see `hud::main_popup`.
        crate::plugins::hud::window_positions::PersistedWindow(
            crate::plugins::settings::window_positions::WndPosSlot::MainPopup,
        ),
        crate::plugins::hud::window_positions::Stand::Right,
    ));
    commands.entity(window.expect_close_button()).observe(
        |_: On<Activate>, mut state: ResMut<ActionWindowState>| {
            state.open = false;
        },
    );

    commands.entity(window.content).with_children(|page| {
        for spec in PANELS.iter() {
            spawn_subframe(page, &asset_server, spec.frame, s);
            page.spawn((
                Text::new(
                    ui_strings
                        .get_or(spec.caption_key, spec.caption_fallback)
                        .to_string(),
                ),
                TextFont {
                    font: fonts.two.clone().into(),
                    font_size: FontSize::Px(text_px(CAPTION_FONT, s)),
                    ..default()
                },
                TextColor(Color::WHITE),
                abs_node(
                    (
                        spec.frame.0 + CAPTION_INSET.0,
                        spec.frame.1 + CAPTION_INSET.1,
                        spec.frame.2 - 2.0 * CAPTION_INSET.0,
                        CAPTION_INSET.2,
                    ),
                    s,
                ),
                Pickable::IGNORE,
            ));
            spawn_lattice(page, &asset_server, spec, s);
            spawn_outline(page, &asset_server, spec.outline(), s);

            for index in 0..(spec.cols * spec.rows) {
                let command = spec
                    .group
                    .and_then(|group| actions.slot(group, index as u8));
                let mut slot = page.spawn((
                    ActionSlot {
                        panel: spec.panel,
                        index,
                        command_id: command.map(|c| c.command_id),
                    },
                    Name::from(format!(
                        "Action slot {}",
                        spec.slot_id_base as usize + index
                    )),
                    Button,
                    Hovered::default(),
                    abs_node(spec.slot_rect(index), s),
                ));
                if let Some(command) = command {
                    let name = ui_strings.get_or(&command.text_key, &command.text_key);
                    slot.insert((
                        ImageNode {
                            image: asset_server.load(media_path(&command.icon)),
                            image_mode: NodeImageMode::Stretch,
                            ..default()
                        },
                        TooltipSource(Tooltip::plain(name)),
                    ));
                }
                slot.observe(on_slot_activate).observe(on_slot_drag);
            }
        }

        for tile in SIDE_TILES {
            page.spawn(box_ground(&asset_server, tile, s));
        }
    });
}

// `actionwnddata.txt` command ids, verified against the player's own file
// (`server_dep/silkroad/textdata/actionwnddata.txt`, 26 rows, UTF-16LE,
// `id \t panel \t name \t text key \t icon \t group \t index`). Only the ids
// whose path already exists are named here; the file's own text key is
// quoted beside each so a reader can find the row.
//
// Each goes where its verb already goes elsewhere in the HUD — combat's
// orders, a target-menu sender, an under-bar menu row. The window sends only
// the self requests (`0x704F`, and `0x3091` for the emotes) itself, because
// nothing else sends them.

/// 1000 `UIIT_CTL_TOG_SIT_STAND_TT` — `0x704F`, a true toggle: the same byte
/// goes out for sitting down and for getting up, so it needs no local state.
pub const ACTION_COMMAND_SIT_STAND: u32 = 1000;
/// 1001 `UIIT_CTL_TOG_RUN_WALK_TT` — `0x704F`, but the wire carries the gait
/// being *asked for* rather than a toggle, so the current one is read off
/// `RemoteMovement::walking` (what the server last put us in) and inverted.
pub const ACTION_COMMAND_GAIT: u32 = 1001;
/// 1002 `UIIT_CTL_AUTOATTACK_TT` — `0x7074` discriminant 1, through
/// [`Strikes`].
pub const ACTION_COMMAND_AUTO_ATTACK: u32 = 1002;
/// 1003 `UIIT_CTL_AUTOTRACE_TT` — `0x7074` discriminant 3. Same text key the
/// target menu's Trace row uses (`target_menu.rs`), which is what ties the two
/// entry points to one verb.
pub const ACTION_COMMAND_TRACE: u32 = 1003;
/// 1004 `UIIT_CTL_AUTORUN_TT` — `0x7021` with a direction, through
/// [`MoveOrders`] ([`Bound::auto_run`]).
pub const ACTION_COMMAND_AUTO_RUN: u32 = 1004;
/// 1006 `UIIT_CTL_EXCHANGE_TT` — `0x7081`, through the target menu's sender.
pub const ACTION_COMMAND_EXCHANGE: u32 = 1006;
/// 1007 `UIIT_STT_PARTY` — `0x7060`/`0x7062`, resolved against the roster by
/// `PartyAction`'s sender.
pub const ACTION_COMMAND_PARTY: u32 = 1007;
/// 1008 `UIIT_CTL_AUTOGET_TT` — `0x7074` discriminant 2 for what lies around
/// (`hud::gather`).
pub const ACTION_COMMAND_AUTO_GET: u32 = 1008;
/// 1011 `UIIT_STT_HELPER` — `0x7402`, the mark of a helper on or off. The player's own file has
/// the row commented out, so no slot offers it.
pub const ACTION_COMMAND_HELPER_MARK: u32 = 1011;
/// 1015 `UIIT_STT_FORT_PORTALACTION` — `0x705D`, back to the fortress of the guild ([`WayBack`]).
pub const ACTION_COMMAND_FORTRESS: u32 = 1015;
/// 1017 `UIIT_STT_FRPVP_ON` — the panel of the free battle, open or closed.
pub const ACTION_COMMAND_FREE_PVP: u32 = 1017;
/// 5000 `UIIT_STT_COSNEWUI_CHARMS` — the trick of the player's pet, as `/charm` has it.
/// The row lies among the emotes, but the pet does it.
pub const ACTION_COMMAND_CHARM: u32 = 5000;

// The five below open what an under-bar menu row opens, so each runs that row
// (`SlotVerb::MenuRow`). The data ties them: 1009, 1014 and 1016 carry the
// row's own text key, 1010 and 1012 the key their window is titled with
// (`alchemy/ui.rs`, `autopotion/ui.rs`).

/// 1009 `UIIT_CTL_OPEN_STORE` — the Stall row.
pub const ACTION_COMMAND_STALL: u32 = 1009;
/// 1010 `UIIT_CTL_ALCHEMYBOX` — the Alchemy row.
pub const ACTION_COMMAND_ALCHEMY: u32 = 1010;
/// 1012 `UIIT_PAG_MACROPOTION_TITLE` — the Auto Potion row.
pub const ACTION_COMMAND_AUTO_POTION: u32 = 1012;
/// 1014 `UIIT_CTL_TC_SHORTKEY_L` — the Academy row.
pub const ACTION_COMMAND_ACADEMY: u32 = 1014;
/// 1016 `UIIT_STT_TOGGLE_PARTYMATCH` — the Party Matching row.
pub const ACTION_COMMAND_PARTY_MATCHING: u32 = 1016;

/// What a slot does when it is clicked, as a function of its command id.
///
/// Total on purpose: an id with no wire path is [`SlotVerb::Unwired`] and
/// therefore still *visible* in the log, which is what keeps the backlog
/// honest instead of silent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotVerb {
    /// Needs the current selection and goes to an existing order message.
    OnTarget(TargetVerb),
    /// Acts on the player's own character, so it needs no selection.
    OnSelf(SelfVerb),
    /// Tells the summon whose command bar is up.
    OnPet(CosOrder),
    /// Does what the under-bar menu row with this id does.
    MenuRow(u32),
    /// Named by `actionwnddata.txt`, no wire path yet.
    Unwired,
}

/// The verbs that need no target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelfVerb {
    /// Toggle sitting/standing: one byte, no state to read.
    SitStand,
    /// Ask for the gait we are *not* in.
    Gait,
    /// Pick up what lies around: `hud::gather` -> `combat::PickupOrder` ->
    /// `action_slot` -> `0x7074` discriminant 2.
    PickUp,
    /// Play one of the seven authored emotes (`0x3091`), by its wire code.
    Emote(u8),
    /// Open or close the panel of the free battle.
    FreePvp,
    /// Run on ahead, or stop doing so.
    AutoRun,
    /// Go back to the fortress that the guild holds.
    Fortress,
    /// Put on the mark of a helper, or take it off.
    HelperMark,
}

/// The four verbs this window can already express, each named by the sender
/// that owns its packet. **No new packet is built in this file** — that is the
/// whole point: every one of these verbs is also reachable from somewhere else
/// in the HUD, so a second builder here would be a second source of truth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetVerb {
    /// `combat::AttackOrder` -> `action_slot` -> `0x7074` discriminant 1.
    Attack,
    /// `target_menu::send_target_menu_trace` -> `0x7074` discriminant 3.
    Trace,
    /// `target_menu::send_target_menu_exchange_invite` -> `0x7081`.
    Exchange,
    /// `target_menu::send_target_menu_party_invite` -> `PartyAction::Invite`.
    Party,
}

/// The classification above as a total function of the command id.
pub fn verb_for(command_id: u32) -> SlotVerb {
    match command_id {
        ACTION_COMMAND_SIT_STAND => SlotVerb::OnSelf(SelfVerb::SitStand),
        ACTION_COMMAND_GAIT => SlotVerb::OnSelf(SelfVerb::Gait),
        ACTION_COMMAND_AUTO_ATTACK => SlotVerb::OnTarget(TargetVerb::Attack),
        ACTION_COMMAND_TRACE => SlotVerb::OnTarget(TargetVerb::Trace),
        ACTION_COMMAND_EXCHANGE => SlotVerb::OnTarget(TargetVerb::Exchange),
        ACTION_COMMAND_PARTY => SlotVerb::OnTarget(TargetVerb::Party),
        ACTION_COMMAND_AUTO_GET => SlotVerb::OnSelf(SelfVerb::PickUp),
        ACTION_COMMAND_FREE_PVP => SlotVerb::OnSelf(SelfVerb::FreePvp),
        ACTION_COMMAND_FORTRESS => SlotVerb::OnSelf(SelfVerb::Fortress),
        ACTION_COMMAND_HELPER_MARK => SlotVerb::OnSelf(SelfVerb::HelperMark),
        ACTION_COMMAND_AUTO_RUN => SlotVerb::OnSelf(SelfVerb::AutoRun),
        ACTION_COMMAND_CHARM => SlotVerb::OnPet(CosOrder::Charm),
        ACTION_COMMAND_STALL => SlotVerb::MenuRow(STALL_ROW_ID),
        ACTION_COMMAND_ALCHEMY => SlotVerb::MenuRow(ALCHEMY_ROW_ID),
        ACTION_COMMAND_AUTO_POTION => SlotVerb::MenuRow(AUTO_POTION_ROW_ID),
        ACTION_COMMAND_ACADEMY => SlotVerb::MenuRow(ACADEMY_ROW_ID),
        ACTION_COMMAND_PARTY_MATCHING => SlotVerb::MenuRow(PARTY_MATCH_ROW_ID),
        // 4000..=4006. The code is not the slot order, so it comes from
        // `EMOTE_CODES` rather than from arithmetic on the id.
        id => match EmoteRequest::for_command(id) {
            Some(request) => SlotVerb::OnSelf(SelfVerb::Emote(request.emote)),
            None => SlotVerb::Unwired,
        },
    }
}

/// Carry out the action with this command id: a slot of the window was clicked,
/// or a quickslot or a key that stands for it was used.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionOrder(pub u32);

/// A click on a slot orders its action.
fn on_slot_activate(
    activate: On<Activate>,
    slots: Query<&ActionSlot>,
    mut orders: MessageWriter<ActionOrder>,
) {
    let Ok(slot) = slots.get(activate.entity) else {
        return;
    };
    let Some(id) = slot.command_id else {
        // The two pet grids and the empty tail are server-filled capacity, not
        // a backlog item.
        debug!(
            "action window: {:?} slot {} is unassigned",
            slot.panel, slot.index
        );
        return;
    };
    orders.write(ActionOrder(id));
}

/// An action dragged off its slot is carried to a quickslot. It stays while the
/// pointer is on the slot, so that a click may move a little.
fn on_slot_drag(
    mut drag: On<PointerDrag>,
    slots: Query<(&ActionSlot, &Hovered)>,
    mut carry: Carry,
) {
    drag.propagate(false);
    let Ok((slot, hovered)) = slots.get(drag.entity) else {
        return;
    };
    if drag.button != PointerButton::Primary || hovered.get() || carry.holds_something() {
        return;
    }
    if let Some(command) = slot.command_id {
        carry.lift(SlotAction::Action { command }, None, drag.pointer.position);
    }
}

/// The way back to the fortress that the player's guild holds.
#[derive(SystemParam)]
struct WayBack<'w> {
    guild: Res<'w, GuildRoster>,
    holders: Res<'w, FortressHolders>,
    wait: Res<'w, FortressWait>,
    time: Res<'w, Time>,
    refusals: MessageWriter<'w, Refusal>,
}

impl WayBack<'_> {
    /// The fortress to ask the server for. Without one, or while the character has to wait, the
    /// client itself says why not, as the original does [F OpenVSRO, e404152d5].
    fn fortress(&mut self) -> Option<u32> {
        let guild = self.guild.data.as_ref();
        let fortress = guild.and_then(|guild| self.holders.held_by(&guild.name));
        let code = match self.wait.seconds(self.time.elapsed()) {
            _ if fortress.is_none() => NO_FORTRESS,
            0 => return fortress,
            _ => TOO_SOON,
        };
        self.refusals.write(Refusal::FortressReturn(code));
        None
    }
}

const NO_FORTRESS: u16 = 0x7C07;
const TOO_SOON: u16 = 0x7C08;

fn on_fortress_wait(
    mut waits: MessageReader<WaitUpdate>,
    mut wait: ResMut<FortressWait>,
    time: Res<Time>,
) {
    const FORTRESS: u8 = WaitUpdate::FORTRESS;
    for update in waits.read() {
        if let WaitUpdate::Penalty {
            penalty: FORTRESS,
            seconds,
        } = *update
        {
            let left = u64::try_from(seconds).unwrap_or(0);
            wait.0 = time.elapsed() + Duration::from_secs(left);
        }
    }
}

/// While the character has to wait, the tooltip of the way back says how long.
fn count_fortress_wait(
    wait: Res<FortressWait>,
    tables: Res<Tables>,
    time: Res<Time>,
    mut slots: Query<(&ActionSlot, &mut TooltipSource)>,
    mut shown: Local<u32>,
) {
    let wait = wait.seconds(time.elapsed());
    if std::mem::replace(&mut *shown, wait) == wait {
        return;
    }
    let text = |key, english| tables.ui_strings.get_or(key, english);
    let mut lines = vec![text("UIIT_STT_FORT_PORTALACTION", "Return to fortress").to_string()];
    if wait > 0 {
        let left = text(
            "UIIT_STT_FORT_PORTALACTION_REMAINTIME",
            "%d minute %d second",
        );
        let left = fill_placeholders(left, &[wait / 60, wait % 60]);
        let label = text("UIIT_STT_ITEM_FORMAT_COOLTIME", "Reuse time");
        lines.push(format!("{label}: {left}"));
    }
    let lines = lines.into_iter().map(|line| TipLine {
        text: TipText::Plain(line),
        color: None,
    });
    let tip = Tooltip {
        lines: lines.collect(),
    };
    for (slot, mut source) in &mut slots {
        if slot.command_id == Some(ACTION_COMMAND_FORTRESS) {
            source.0 = tip.clone();
        }
    }
}

/// Carry out what was ordered.
///
/// Every verb is routed to a sender that already exists, so this window adds
/// no packet builder at all: the two `0x7074` discriminants go through
/// `combat`'s order messages (the same seam a click on a monster or a dropped
/// item uses) and the three social verbs through [`TargetMenuAction`] (the
/// same seam the target right-click menu uses). One sender per verb, two entry
/// points each.
///
/// Those with a target need the current selection, and one with none says so
/// rather than sending a targetless packet the server would refuse. An action
/// for a window the under-bar menu opens runs that menu row
/// ([`MenuRowTargets::activate`]), so the window has one toggle, not two.
#[allow(clippy::too_many_arguments)]
fn carry_out(
    mut orders: MessageReader<ActionOrder>,
    tables: Res<Tables>,
    selected: Res<SelectedEntity>,
    player: Query<(&Transform, Option<&RemoteMovement>, Option<&NameFlags>), With<Player>>,
    mut strikes: Strikes,
    mut gathers: MessageWriter<GatherOrder>,
    mut actions: MessageWriter<TargetMenuAction>,
    mut pets: MessageWriter<CosOrder>,
    mut menu: MenuRowTargets,
    mut free_pvp: ResMut<FreePvpState>,
    mut unavailable: MessageWriter<Unavailable>,
    (bound, mut move_orders, mut ring): (Bound, MoveOrders, ResMut<Ring>),
    mut way_back: WayBack,
    out: NetOut,
) {
    for ActionOrder(id) in orders.read().copied() {
        let verb = match verb_for(id) {
            SlotVerb::OnTarget(verb) => verb,
            SlotVerb::OnSelf(SelfVerb::Emote(emote)) => {
                out.send(EmoteRequest { emote });
                continue;
            }
            SlotVerb::OnSelf(SelfVerb::SitStand) => {
                out.send(CharacterActionRequest::sit_stand());
                continue;
            }
            SlotVerb::OnSelf(SelfVerb::Gait) => {
                // `walking` is the gait the server last put us in; the action
                // asks for the other one.
                let movement = player.single().ok().and_then(|(_, movement, _)| movement);
                let walking = movement.is_some_and(|movement| movement.walking);
                out.send(CharacterActionRequest::gait(!walking));
                continue;
            }
            SlotVerb::OnSelf(SelfVerb::PickUp) => {
                gathers.write(GatherOrder);
                continue;
            }
            SlotVerb::OnSelf(SelfVerb::FreePvp) => {
                free_pvp.open = !free_pvp.open;
                continue;
            }
            SlotVerb::OnSelf(SelfVerb::AutoRun) => {
                if let Ok((place, ..)) = player.single() {
                    move_orders.go_to(bound.auto_run(place));
                    *ring = Ring::Nowhere;
                }
                continue;
            }
            SlotVerb::OnSelf(SelfVerb::Fortress) => {
                if let Some(fortress_id) = way_back.fortress() {
                    out.send(SiegeReturnRequest { fortress_id });
                }
                continue;
            }
            SlotVerb::OnSelf(SelfVerb::HelperMark) => {
                let worn = player.single().ok().and_then(|(.., worn)| worn);
                let name_flags = worn.map_or(0, |worn| worn.0) ^ NAME_FLAG_HELPER;
                out.send(NameFlagsRequest { name_flags });
                continue;
            }
            SlotVerb::OnPet(order) => {
                pets.write(order);
                continue;
            }
            SlotVerb::MenuRow(row) => {
                menu.activate(row);
                continue;
            }
            SlotVerb::Unwired => {
                let command = tables.action_commands.get(id);
                let label = command.map(|command| {
                    let key = &command.text_key;
                    tables.ui_strings.get_or(key, key).to_string()
                });
                unavailable.write(Unavailable(label.unwrap_or_default()));
                continue;
            }
        };
        let Some(target) = selected.0.filter(|&target| !player.contains(target)) else {
            info!("action window: command {id} needs a selected target");
            continue;
        };
        let action = match verb {
            TargetVerb::Attack => {
                strikes.strike(target);
                continue;
            }
            TargetVerb::Trace => TargetAction::Trace,
            TargetVerb::Exchange => TargetAction::Exchange,
            TargetVerb::Party => TargetAction::InviteParty,
        };
        actions.write(TargetMenuAction { target, action });
    }
}

/// The `com_lattice_` cell chrome: 36x36 quarters picked by position, exactly
/// as the inventory/exchange grids do.
fn spawn_lattice(
    parent: &mut ChildSpawnerCommands,
    asset_server: &AssetServer,
    spec: &PanelSpec,
    s: f32,
) {
    parent
        .spawn((
            Node {
                display: Display::Grid,
                grid_template_columns: RepeatedGridTrack::px(spec.cols as u16, SLOT_PITCH * s),
                grid_template_rows: RepeatedGridTrack::px(spec.rows as u16, SLOT_PITCH * s),
                ..abs_node(spec.lattice(), s)
            },
            Pickable::IGNORE,
        ))
        .with_children(|grid| {
            for cell in 0..(spec.cols * spec.rows) {
                let (row, col) = (cell / spec.cols, cell % spec.cols);
                let quarter = match (row == spec.rows - 1, col == spec.cols - 1) {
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

/// The `com_lattice_outline_` ring around a grid (4x4 corner pieces, stretched
/// sides) — the `CIFStretchWnd` blocks.
fn spawn_outline(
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

/// The `KeyAction` shortcut (id 3004), `A` unless the player rebound it; the
/// panel's own caption reads "Action ( A )" (`textuisystem.txt:2254`).
pub(crate) const ACTION_PANEL_KEY: KeyAction = KeyAction {
    option: KEY_ACTION_PANEL,
};

/// The action shortcut toggles the panel.
pub fn toggle_action_window(
    mut pressed: MessageReader<KeyActionPressed>,
    mut state: ResMut<ActionWindowState>,
) {
    for _ in pressed.read().filter(|press| press.is(ACTION_PANEL_KEY)) {
        state.open = !state.open;
    }
}

pub fn apply_action_window_visibility(
    state: Res<ActionWindowState>,
    mut roots: Query<&mut Node, With<ActionWindowRoot>>,
) {
    if !state.is_changed() {
        return;
    }
    let display = if state.open {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in roots.iter_mut() {
        if node.display != display {
            node.display = display;
        }
    }
}

pub fn cleanup_action_window(
    mut commands: Commands,
    roots: Query<Entity, With<ActionWindowRoot>>,
    mut state: ResMut<ActionWindowState>,
) {
    for root in roots.iter() {
        commands.entity(root).despawn();
    }
    *state = ActionWindowState::default();
    commands.insert_resource(FortressWait::default());
}

#[cfg(test)]
mod test {
    use bevy::camera::NormalizedRenderTarget;
    use bevy::picking::pointer::{Location, PointerId};

    use packets::agent::guild::GuildData;

    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::queued;
    use crate::plugins::combat::AttackOrder;
    use crate::plugins::cos::RiderState;
    use crate::plugins::error_text::refusals_told;
    use crate::plugins::hud::alchemy::model::AlchemyState;
    use crate::plugins::hud::community::guild::test::record;
    use crate::plugins::hud::underbar::carry::SlotDrag;
    use crate::plugins::hud::underbar::menu_popup::test::init_row_targets;
    use crate::plugins::hud::window_smoke::hud_app;
    use crate::plugins::net::entities::{NetworkEntities, RemoteEntity};
    use crate::plugins::player::{ahead, PlayerCommands, PlayerMoveOrder};
    use crate::plugins::settings::options::GameOptions;
    use crate::plugins::siege_sides::tests::at_peace;

    /// The panel was built, registered and reachable only from the under-bar
    /// menu: `A` was offered by the Key Map tab and did nothing.
    #[test]
    fn the_shortcut_toggles_the_panel() {
        let mut app = App::new();
        app.init_resource::<ActionWindowState>()
            .add_message::<KeyActionPressed>()
            .add_systems(Update, toggle_action_window);
        for open in [true, false] {
            app.world_mut().write_message(KeyActionPressed {
                option: KEY_ACTION_PANEL,
            });
            app.update();
            assert_eq!(app.world().resource::<ActionWindowState>().open, open);
        }
    }

    /// The shipped default resolves the panel's key without any binding of its
    /// own — `SROptionSet.dat` id 3004 is `0x41`, and the caption agrees.
    #[test]
    fn the_shipped_default_opens_the_panel() {
        let options = GameOptions::default();
        assert_eq!(options.key_for(KEY_ACTION_PANEL), Some(KeyCode::KeyA));
        // and `A` is free: no dev hotkey claims it
        assert!(!crate::plugins::dev::DEV_HOTKEY_COLLISIONS.contains(&KeyCode::KeyA));
        assert!(!crate::plugins::dev::DEV_UNGATED_HOTKEY_COLLISIONS.contains(&KeyCode::KeyA));
    }

    /// The four `CIFSubFrame` rects, verbatim from `ifaction.txt`, and the page
    /// they tile.
    #[test]
    fn the_four_subframes_tile_the_page() {
        let frames: Vec<(f32, f32, f32, f32)> = PANELS.iter().map(|p| p.frame).collect();
        assert_eq!(
            frames,
            vec![
                (0.0, 0.0, 364.0, 117.0),
                (0.0, 120.0, 178.0, 117.0),
                (186.0, 120.0, 178.0, 117.0),
                (0.0, 240.0, 364.0, 117.0),
            ]
        );
        // rows at 0/120/240 (3px gutter), the middle row split at 0/186
        assert_eq!(CONTENT_W, 364.0);
        assert_eq!(CONTENT_H, 240.0 + 117.0);
        for frame in &frames {
            assert!(frame.0 + frame.2 <= CONTENT_W);
            assert!(frame.1 + frame.3 <= CONTENT_H);
        }
    }

    /// Every authored lattice rect must fall out of `cols*36 x rows*36`, and
    /// every outline must be that lattice at `(x-3, y-3, w+2, h+2)`. These are
    /// the file's own numbers — if the derivation is wrong, they will not match.
    #[test]
    fn lattice_and_outline_rects_are_derivable() {
        let authored_lattice = [
            (22.0, 36.0, 324.0, 72.0),
            (19.0, 156.0, 144.0, 72.0),
            (205.0, 156.0, 144.0, 72.0),
            (22.0, 276.0, 324.0, 72.0),
        ];
        let authored_outline = [
            (19.0, 33.0, 326.0, 74.0),
            (16.0, 153.0, 146.0, 74.0),
            (202.0, 153.0, 146.0, 74.0),
            (19.0, 273.0, 326.0, 74.0),
        ];
        for (i, spec) in PANELS.iter().enumerate() {
            assert_eq!(spec.lattice(), authored_lattice[i]);
            assert_eq!(spec.outline(), authored_outline[i]);
        }
    }

    /// 52 slots, 32x32 at a jitter-free 36px pitch, row-major from the lattice
    /// origin — spot-checked against the authored rects at the ends of each run.
    #[test]
    fn slot_rects_match_the_authored_grid() {
        let total: usize = PANELS.iter().map(|p| p.cols * p.rows).sum();
        assert_eq!(total, 52);

        let ctrl = &PANELS[0];
        assert_eq!(ctrl.slot_rect(0), (22.0, 36.0, 32.0, 32.0)); // id 100
        assert_eq!(ctrl.slot_rect(8), (310.0, 36.0, 32.0, 32.0)); // id 108
        assert_eq!(ctrl.slot_rect(9), (22.0, 72.0, 32.0, 32.0)); // id 109
        assert_eq!(ctrl.slot_rect(17), (310.0, 72.0, 32.0, 32.0)); // id 117

        let sum = &PANELS[1];
        assert_eq!(sum.slot_rect(0), (19.0, 156.0, 32.0, 32.0)); // id 200
        assert_eq!(sum.slot_rect(7), (127.0, 192.0, 32.0, 32.0)); // id 207

        let emotes = &PANELS[3];
        assert_eq!(emotes.slot_rect(0), (22.0, 276.0, 32.0, 32.0)); // id 400
        assert_eq!(emotes.slot_rect(17), (310.0, 312.0, 32.0, 32.0)); // id 417

        // no slot leaves its lattice
        for spec in PANELS.iter() {
            let (lx, ly, lw, lh) = spec.lattice();
            for index in 0..(spec.cols * spec.rows) {
                let (x, y, w, h) = spec.slot_rect(index);
                assert!(x >= lx && x + w <= lx + lw);
                assert!(y >= ly && y + h <= ly + lh);
            }
        }
    }

    /// The two pet grids are the same widget twice: identical size, identical
    /// row, no bound content — only x differs.
    #[test]
    fn the_two_pet_grids_are_one_widget_twice() {
        let (created, summoned) = (&PANELS[1], &PANELS[2]);
        assert_eq!((created.cols, created.rows), (summoned.cols, summoned.rows));
        assert_eq!(created.frame.1, summoned.frame.1);
        assert_eq!(created.frame.2, summoned.frame.2);
        assert_eq!(created.frame.3, summoned.frame.3);
        assert_eq!(created.origin.1, summoned.origin.1);
        assert_ne!(created.origin.0, summoned.origin.0);
        assert!(created.group.is_none() && summoned.group.is_none());
    }

    /// Every wired slot routes to a sender that already exists instead of
    /// building its own packet. Pinned verb by verb because a second builder
    /// is the easy mistake here and nothing in the type system forbids it.
    fn app_with_slot(command_id: u32, select: Option<RemoteEntity>) -> (App, Option<Entity>) {
        let mut app = App::new();
        at_peace(&mut app);
        app.init_resource::<SelectedEntity>()
            .init_resource::<Ring>()
            .init_resource::<FreePvpState>()
            .init_resource::<Time>()
            .init_resource::<PlayerCommands>()
            .init_resource::<RiderState>()
            .init_resource::<NetworkEntities>()
            .init_resource::<FortressHolders>()
            .init_resource::<FortressWait>()
            .init_resource::<ButtonInput<KeyCode>>()
            .add_message::<Refusal>()
            .add_message::<WaitUpdate>()
            .add_message::<PlayerMoveOrder>()
            .add_message::<ActionOrder>()
            .add_message::<TargetMenuAction>()
            .add_message::<AttackOrder>()
            .add_message::<GatherOrder>()
            .add_message::<Unavailable>()
            .add_message::<CosOrder>()
            .add_systems(Update, (on_fortress_wait, carry_out).chain());
        init_row_targets(&mut app);
        app.world_mut().spawn((Player, Transform::default()));
        let target = select.map(|kind| app.world_mut().spawn(kind).id());
        app.world_mut().resource_mut::<SelectedEntity>().0 = target;
        let slot = app
            .world_mut()
            .spawn(ActionSlot {
                panel: ActionPanel::CharacterControl,
                index: 0,
                command_id: Some(command_id),
            })
            .observe(on_slot_activate)
            .id();
        app.world_mut().trigger(Activate { entity: slot });
        app.update();
        (app, target)
    }

    fn menu_actions(app: &App) -> Vec<TargetMenuAction> {
        app.world()
            .resource::<Messages<TargetMenuAction>>()
            .iter_current_update_messages()
            .copied()
            .collect()
    }

    #[test]
    fn the_three_social_slots_go_through_the_target_menu_seam() {
        for (command_id, want) in [
            (ACTION_COMMAND_TRACE, TargetAction::Trace),
            (ACTION_COMMAND_EXCHANGE, TargetAction::Exchange),
            (ACTION_COMMAND_PARTY, TargetAction::InviteParty),
        ] {
            let (app, target) = app_with_slot(command_id, Some(RemoteEntity::Player));
            let written = menu_actions(&app);
            assert_eq!(written.len(), 1, "command {command_id}: one action");
            assert_eq!(written[0].action, want);
            assert_eq!(written[0].target, target.unwrap());
        }
    }

    /// An attack goes to combat's order messages — the same seam a click on a
    /// monster uses — so the packet is still built in exactly one place
    /// (`combat::action_slot`). What the pickup orders is tested with its key,
    /// `G` (`hud::shortcuts`). A player that did nothing is not attacked.
    #[test]
    fn the_attack_goes_through_combats_order_messages() {
        for (kind, attacks) in [(RemoteEntity::Monster, true), (RemoteEntity::Player, false)] {
            let (app, target) = app_with_slot(ACTION_COMMAND_AUTO_ATTACK, Some(kind));
            let orders: Vec<_> = app
                .world()
                .resource::<Messages<AttackOrder>>()
                .iter_current_update_messages()
                .map(|order| order.0)
                .collect();
            let expected = target.filter(|_| attacks);
            assert_eq!(orders, expected.into_iter().collect::<Vec<_>>());
            assert!(
                menu_actions(&app).is_empty(),
                "no menu action for an attack"
            );
        }
    }

    #[test]
    fn auto_run_sends_the_character_the_way_it_looks() {
        let (app, _) = app_with_slot(ACTION_COMMAND_AUTO_RUN, None);
        let orders = app.world().resource::<Messages<PlayerMoveOrder>>();
        let orders = orders.iter_current_update_messages();
        let goals: Vec<_> = orders.map(|order| order.0).collect();
        assert_eq!(goals, [ahead(Vec3::ZERO, Vec3::NEG_Z)]);
    }

    #[test]
    fn the_charm_among_the_emotes_goes_to_the_pet() {
        let (mut app, _) = app_with_slot(ACTION_COMMAND_CHARM, None);
        let mut orders = app.world_mut().resource_mut::<Messages<CosOrder>>();
        assert_eq!(orders.drain().collect::<Vec<_>>(), [CosOrder::Charm]);
    }

    /// Without a selection every wired slot must stay silent on the wire — a
    /// targetless order is a packet the server would refuse.
    #[test]
    fn a_wired_slot_sends_nothing_without_a_selection() {
        for command_id in [
            ACTION_COMMAND_AUTO_ATTACK,
            ACTION_COMMAND_TRACE,
            ACTION_COMMAND_EXCHANGE,
            ACTION_COMMAND_PARTY,
        ] {
            let (app, _) = app_with_slot(command_id, None);
            assert!(
                menu_actions(&app).is_empty(),
                "command {command_id} sent a menu action with no target"
            );
            assert!(app
                .world()
                .resource::<Messages<AttackOrder>>()
                .iter_current_update_messages()
                .next()
                .is_none());
        }
    }

    /// The ids come from the player's own `actionwnddata.txt`, so a typo in one
    /// of them would silently un-wire a slot. This pins the classification, and
    /// that an id the file lists but we cannot send is reported as unwired
    /// rather than mapped to a neighbour's verb.
    #[test]
    fn the_command_ids_match_the_authored_rows() {
        for (id, want) in [
            (1002, SlotVerb::OnTarget(TargetVerb::Attack)),
            (1003, SlotVerb::OnTarget(TargetVerb::Trace)),
            (1004, SlotVerb::OnSelf(SelfVerb::AutoRun)),
            (1006, SlotVerb::OnTarget(TargetVerb::Exchange)),
            (1007, SlotVerb::OnTarget(TargetVerb::Party)),
            (1008, SlotVerb::OnSelf(SelfVerb::PickUp)),
            (1017, SlotVerb::OnSelf(SelfVerb::FreePvp)),
            // It lies in the emote panel, and must not pick up a neighbour's code.
            (5000, SlotVerb::OnPet(CosOrder::Charm)),
            // the menu rows by their authored `nifundermenubar.2dt` button ids
            (1009, SlotVerb::MenuRow(117)),
            (1010, SlotVerb::MenuRow(114)),
            (1012, SlotVerb::MenuRow(123)),
            (1014, SlotVerb::MenuRow(99)),
            (1016, SlotVerb::MenuRow(93)),
        ] {
            assert_eq!(verb_for(id), want, "command {id}");
        }
        // The two self requests, both 0x704F.
        for (id, want) in [
            (1000, SlotVerb::OnSelf(SelfVerb::SitStand)),
            (1001, SlotVerb::OnSelf(SelfVerb::Gait)),
        ] {
            assert_eq!(verb_for(id), want, "command {id}");
        }
        // The seven emotes, by their wire code rather than their slot order.
        for (id, code) in [(4000, 0), (4001, 6), (4002, 1), (4005, 3), (4006, 4)] {
            assert_eq!(
                verb_for(id),
                SlotVerb::OnSelf(SelfVerb::Emote(code)),
                "command {id}"
            );
        }
        // The data has this row commented out.
        assert_eq!(verb_for(1013), SlotVerb::Unwired);
    }

    #[test]
    fn an_action_leaves_its_slot_with_the_pointer() {
        let mut app = hud_app();
        let mut slots = app.world_mut().query::<(Entity, &mut ActionSlot)>();
        let mut slots = slots.iter_mut(app.world_mut());
        let (entity, mut slot) = slots.next().expect("the panel spawned its slots");
        slot.command_id = Some(ACTION_COMMAND_GAIT);
        let somewhere = Location {
            target: NormalizedRenderTarget::None {
                width: 1,
                height: 1,
            },
            position: Vec2::ZERO,
        };
        app.world_mut().trigger(PointerDrag {
            entity,
            pointer: Pointer::new(PointerId::Mouse, somewhere),
            button: PointerButton::Primary,
            distance: Vec2::X,
            delta: Vec2::X,
        });
        let carried = app.world().resource::<SlotDrag>().action;
        let command = ACTION_COMMAND_GAIT;
        assert_eq!(carried, Some(SlotAction::Action { command }));
    }

    /// A slot for a window the under-bar menu opens runs that menu row (the
    /// row's own targets are pinned in `menu_popup`) and says nothing; a slot
    /// with no path still says so.
    #[test]
    fn a_window_slot_runs_its_menu_row() {
        let said = |app: &mut App| {
            app.world_mut()
                .resource_mut::<Messages<Unavailable>>()
                .drain()
                .count()
        };
        let (mut app, _) = app_with_slot(ACTION_COMMAND_ALCHEMY, None);
        assert!(app.world().resource::<AlchemyState>().open);
        assert_eq!(said(&mut app), 0);
        let (mut app, _) = app_with_slot(1013, None);
        assert_eq!(said(&mut app), 1);
    }

    /// What else the player wears stays.
    #[test]
    fn the_mark_of_a_helper_goes_on_and_off() {
        let (mut app, _) = app_with_slot(ACTION_COMMAND_HELPER_MARK, None);
        let world = app.world_mut();
        let (connection, _peer) = SilkroadConnection::loopback();
        world.spawn((connection, AgentConnection));
        let mut player = world.query_filtered::<Entity, With<Player>>();
        let player = player.single(world).unwrap();
        for (worn, wanted) in [(0, 2), (1, 3), (3, 1)] {
            app.world_mut().entity_mut(player).insert(NameFlags(worn));
            let order = ActionOrder(ACTION_COMMAND_HELPER_MARK);
            app.world_mut().write_message(order);
            app.update();
            let sent = queued::<AgentConnection>(app.world_mut());
            assert_eq!(sent, [(0x7402, vec![wanted])]);
        }
    }

    /// The Reds hold the fortress 6. The server is asked for the way there, and not again while it
    /// makes the character wait.
    #[test]
    fn the_guild_that_holds_a_fortress_goes_back_to_it() {
        let (mut app, _) = app_with_slot(ACTION_COMMAND_FORTRESS, None);
        let refused = |code| vec![Refusal::FortressReturn(code)];
        assert_eq!(refusals_told(&mut app), refused(NO_FORTRESS));

        let (connection, _peer) = SilkroadConnection::loopback();
        app.world_mut().spawn((connection, AgentConnection));
        app.insert_resource(FortressHolders::with(6, "Reds", "Hero"));
        app.world_mut().resource_mut::<GuildRoster>().data = Some(GuildData {
            name: "Reds".into(),
            ..record()
        });
        let order = |app: &mut App| {
            app.world_mut()
                .write_message(ActionOrder(ACTION_COMMAND_FORTRESS));
            app.update();
            (
                queued::<AgentConnection>(app.world_mut()),
                refusals_told(app),
            )
        };
        assert_eq!(
            order(&mut app),
            (vec![(0x705D, vec![6, 0, 0, 0])], Vec::new())
        );
        app.world_mut().write_message(WaitUpdate::Penalty {
            penalty: WaitUpdate::FORTRESS,
            seconds: 600,
        });
        assert_eq!(order(&mut app), (Vec::new(), refused(TOO_SOON)));
    }

    #[test]
    fn the_tooltip_of_the_way_back_counts_the_wait_down() {
        let mut app = App::new();
        app.init_resource::<Tables>()
            .init_resource::<Time>()
            .insert_resource(FortressWait(Duration::from_secs(125)))
            .add_systems(Update, count_fortress_wait);
        let slot = ActionSlot {
            panel: ActionPanel::CharacterControl,
            index: 12,
            command_id: Some(ACTION_COMMAND_FORTRESS),
        };
        let source = TooltipSource(Tooltip::plain("Return to fortress"));
        let slot = app.world_mut().spawn((slot, source)).id();
        let lines = |app: &mut App| {
            app.update();
            let source = app.world().get::<TooltipSource>(slot).unwrap();
            let lines = source.0.lines.iter().map(|line| match &line.text {
                TipText::Plain(text) => text.clone(),
                _ => String::new(),
            });
            lines.collect::<Vec<_>>()
        };
        let name = "Return to fortress";
        assert_eq!(lines(&mut app), [name, "Reuse time: 2 minute 5 second"]);
        let mut time = app.world_mut().resource_mut::<Time>();
        time.advance_by(Duration::from_secs(125));
        assert_eq!(lines(&mut app), [name]);
    }
}

/// Self-registration for the action/emote panel (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct ActionPlugin;

impl Plugin for ActionPlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        app.init_resource::<ActionWindowState>()
            .init_resource::<FortressWait>()
            .add_key_action(ACTION_PANEL_KEY)
            .add_message::<ActionOrder>()
            .init_resource::<Gathering>()
            .add_message::<GatherOrder>()
            .add_systems(OnEnter(SceneState::GameWorld), spawn_action_window)
            .add_systems(
                OnExit(SceneState::GameWorld),
                (cleanup_action_window, forget_gathering),
            )
            // built on enter, shown on demand
            .add_systems(
                Update,
                (
                    toggle_action_window,
                    apply_action_window_visibility,
                    (
                        on_fortress_wait,
                        carry_out.run_if(hands_are_free),
                        count_fortress_wait,
                    )
                        .chain(),
                    stop_gathering_on_esc.before(FocusSystems::Close),
                    // The slot knows by then what the server has answered.
                    (stop_gathering, gather)
                        .chain()
                        .after(carry_out)
                        .after(drive_action_slot),
                )
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}
