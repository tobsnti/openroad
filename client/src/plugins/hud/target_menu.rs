//! The target right-click menu (`res_ui/targetmenu.2dt`, `CNIFTargetMenu` id
//! 174) — five verbs on the selected player.
//!
//! Idea: this is not its own window class. `targetmenu.2dt` is the *same*
//! three-part construction as the under-bar's Menu flyout — a `CNIFrame` on
//! `ub_new_wnd_`, a `com_bg_tile_u` fill at inset 20, rows of
//! `ub_new_menu_button.ddj` — at a different size, and the recovered client
//! module map homes that construction to `NIFUnderMenuBar.cpp` with no
//! `NIFTargetMenu.cpp` anywhere in its 161 sources. So the widget lives in
//! [`crate::plugins::hud::context_menu`] and this module is only the *item list*
//! (`docs/re/ui/hud-target-menu.md` §3.3).
//!
//! Two traps from the descriptor, both avoided by construction here:
//!
//! 1. **The rows are neither in id order nor in record order.** Id 17 ("Add
//!    friend") renders *above* id 16 ("Invite party"), and record `[5]` precedes
//!    record `[4]` on screen. [`TargetAction::ORDER`] is the visual order and the
//!    ids are carried only as documentation.
//! 2. **The root's `Text` is `UIIT_CTL_AUTOTRACE_TT`** — byte-identical to its
//!    own last row's key. A `CNIFrame` root has nothing to draw a caption on and
//!    "Trace" is not a title for a five-item menu, so it is authoring
//!    copy-paste and is deliberately not rendered.
//!
//! Anchor: the authored root `638,321` sits 95px into the target window's
//! `543,289,196,36` band and 4px above its bottom edge, so the menu is read as
//! anchored to the target window rather than to the cursor (`[S]`, §9-U1) — the
//! offsets below are that reading, expressed against our own panel.
//!
//! The five verbs are emitted as [`TargetMenuAction`] messages and each has its
//! own path: "Invite party" ([`send_target_menu_party_invite`] →
//! `net::party::PartyAction`), "Exchange" ([`send_target_menu_exchange_invite`]
//! → 0x7081), "Add friend" ([`send_target_menu_friend_request`] → 0x7302) and
//! "Trace" ([`send_target_menu_trace`] → 0x7074); "Whisper" opens the chat's
//! whisper input ([`open_target_menu_whisper`]).

use bevy::input_focus::InputFocus;
use bevy::picking::hover::{HoverMap, Hovered};
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::window::PrimaryWindow;

use packets::agent::friend::FriendAddRequest;
use packets::agent::prelude::{
    ActionCommand, ActionTarget, ExchangeInviteRequest, ObjectActionRequest,
};

use crate::assets::FontAssets;
use crate::core::chat::{Case, ChatAppExt, ChatCommand, ChatCommandUsed};
use crate::core::context::{
    ContextAppExt, ContextChosen, ContextEntries, ContextEntry, TargetKind,
};
use crate::net::out::NetOut;
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::cursor::pointer_over_ui;
use crate::plugins::hud::chat::input::prefill_whisper_input;
use crate::plugins::hud::chat::model::ChatState;
use crate::plugins::hud::chat::ui::ChatInputBox;
use crate::plugins::hud::context_menu::{
    close_context_menus, spawn_context_menu, ContextMenuItem, ContextMenuOwner, ContextMenuRoot,
    ContextMenuRow,
};
use crate::plugins::hud::exchange;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::system_message::model::{
    format_template, SystemMessageClass, SystemMessageLine, SystemMessageLog,
};
use crate::plugins::net::entities::{
    DisplayName, NetworkId, PlayersInSight, RemoteEntity, NO_SUCH_PLAYER_FALLBACK,
};
use crate::plugins::net::party::PartyAction;
use crate::plugins::textdata::Tables;

/// Target-window geometry the anchor is expressed against: the player plate of
/// `iftargetwindowex.txt` is `196x36`, and the window stands at y 10, the place
/// of `GDR_TARGETWINDOW` in `ginterface.txt`.
const TARGET_FRAME_W: f32 = 196.0;
const TARGET_PANEL_TOP: f32 = 10.0;
/// The authored offsets of the menu root inside the target window's band:
/// `638 - 543 = 95` horizontally, `321 - 289 = 32` vertically.
const MENU_DX: f32 = 95.0;
const MENU_DY: f32 = 32.0;

/// A right-click that moved more than this many logical pixels was a camera
/// drag, not a click. **openroad choice** — the original has no such threshold
/// because its right button is not the camera's.
const DRAG_SLOP: f32 = 4.0;

/// The five verbs, in the order they render.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetAction {
    Whisper,
    Exchange,
    AddFriend,
    InviteParty,
    Trace,
}

impl TargetAction {
    /// Visual (y) order — *not* the descriptor's id or record order.
    pub const ORDER: [TargetAction; 5] = [
        TargetAction::Whisper,
        TargetAction::Exchange,
        TargetAction::AddFriend,
        TargetAction::InviteParty,
        TargetAction::Trace,
    ];

    /// textuisystem key, with the English column as the offline fallback.
    pub fn label(self) -> (&'static str, &'static str) {
        match self {
            TargetAction::Whisper => ("UIIT_STT_GET_WHISPER", "Whisper"),
            TargetAction::Exchange => ("UIIT_CTL_EXCHANGE_TT", "Exchange"),
            TargetAction::AddFriend => ("UIIT_CTL_FRIENDADD", "Add friend"),
            TargetAction::InviteParty => ("UIIT_STT_INVITE_PARTY", "Invite party"),
            TargetAction::Trace => ("UIIT_CTL_AUTOTRACE_TT", "Trace"),
        }
    }

    /// Its context-menu entry: the id its choice comes back under, and its place.
    fn entry(self, place: usize) -> ContextEntry {
        ContextEntry {
            id: self.id(),
            label: self.label(),
            target: TargetKind::Player,
            order: place as u16 * 10,
        }
    }

    fn id(self) -> &'static str {
        match self {
            TargetAction::Whisper => "target.whisper",
            TargetAction::Exchange => "target.exchange",
            TargetAction::AddFriend => "target.add_friend",
            TargetAction::InviteParty => "target.invite_party",
            TargetAction::Trace => "target.trace",
        }
    }

    /// The descriptor's control id — documentation only, never an ordering key.
    pub fn original_id(self) -> u32 {
        match self {
            TargetAction::Whisper => 14,
            TargetAction::Exchange => 15,
            TargetAction::AddFriend => 17,
            TargetAction::InviteParty => 16,
            TargetAction::Trace => 18,
        }
    }
}

/// A picked menu row. Each verb's wire path is a separate issue; this is the
/// seam they plug into.
#[derive(Message, Clone, Copy, Debug)]
pub struct TargetMenuAction {
    pub target: Entity,
    pub action: TargetAction,
}

/// The entity the open menu acts on.
#[derive(Resource, Default)]
pub struct TargetMenuTarget(pub Option<Entity>);

/// Open the menu on a right-click that did not drag the camera, when the
/// current target is another player. Right-drag rotates the camera in openroad,
/// so the press position is remembered and a moved release is ignored.
///
/// A right-click on the UI belongs to the window under it: an inventory slot
/// uses its item, a party slot opens its own menu. So it neither opens this
/// menu nor closes another. Whether the original also opens the menu from its
/// target window is `[U]`; not over the UI is the least rule that keeps the
/// click with the window the player aimed at.
#[allow(clippy::too_many_arguments)]
pub fn open_target_menu(
    buttons: Res<ButtonInput<MouseButton>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    hover_map: Res<HoverMap>,
    ui_nodes: Query<(), With<Node>>,
    selected: Res<SelectedEntity>,
    remotes: Query<&RemoteEntity>,
    entries: Res<ContextEntries>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    cameras: Query<Entity, With<Camera2d>>,
    open: Query<Entity, With<ContextMenuRoot>>,
    mut target: ResMut<TargetMenuTarget>,
    mut owner: ResMut<ContextMenuOwner>,
    mut press_at: Local<Option<Vec2>>,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    let cursor = windows.iter().next().and_then(|w| w.cursor_position());
    if buttons.just_pressed(MouseButton::Right) {
        *press_at = cursor;
        return;
    }
    if !buttons.just_released(MouseButton::Right) {
        return;
    }
    let moved = match (press_at.take(), cursor) {
        (Some(down), Some(up)) => down.distance(up) > DRAG_SLOP,
        _ => true,
    };
    if moved {
        return;
    }

    if pointer_over_ui(hover_map, ui_nodes) {
        return;
    }

    close_context_menus(&mut commands, &open, &mut owner);
    target.0 = None;

    let Some(entity) = selected.0 else { return };
    if !matches!(remotes.get(entity), Ok(RemoteEntity::Player)) {
        return;
    }
    let Some(camera) = cameras.iter().next() else {
        return;
    };

    let items: Vec<ContextMenuItem> = entries
        .for_target(TargetKind::Player)
        .iter()
        .map(|entry| {
            let (key, fallback) = entry.label;
            ContextMenuItem {
                label: ui_strings.get_or(key, fallback).to_string(),
                enabled: true,
            }
        })
        .collect();

    spawn_context_menu(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        Val::Percent(50.0),
        Val::Px((TARGET_PANEL_TOP + MENU_DY) * hud_scale()),
        // the target window is centred, so its left edge is 50% - half its
        // width; the authored menu sits MENU_DX into that band.
        Val::Px((MENU_DX - TARGET_FRAME_W / 2.0) * hud_scale()),
        &items,
        hud_scale(),
    );
    target.0 = Some(entity);
    *owner = ContextMenuOwner::Target;
}

/// Send the picked row to its owner as [`ContextChosen`] and close the menu.
#[allow(clippy::too_many_arguments)]
pub fn activate_target_menu_row(
    buttons: Res<ButtonInput<MouseButton>>,
    rows: Query<(&ContextMenuRow, &Hovered)>,
    open: Query<Entity, With<ContextMenuRoot>>,
    entries: Res<ContextEntries>,
    mut target: ResMut<TargetMenuTarget>,
    mut owner: ResMut<ContextMenuOwner>,
    mut chosen: MessageWriter<ContextChosen>,
    mut commands: Commands,
) {
    if !buttons.just_released(MouseButton::Left) {
        return;
    }
    if *owner != ContextMenuOwner::Target {
        return;
    }
    let Some(entity) = target.0 else { return };
    let shown = entries.for_target(TargetKind::Player);
    let picked = rows
        .iter()
        .find(|(_, hovered)| hovered.get())
        .and_then(|(row, _)| shown.get(row.0));
    if let Some(entry) = picked {
        chosen.write(ContextChosen {
            id: entry.id,
            target: entity,
        });
    }
    // any left click dismisses the menu, picked or not
    close_context_menus(&mut commands, &open, &mut owner);
    target.0 = None;
}

/// The target menu's own entries go on as [`TargetMenuAction`], the seam the
/// action window and the chat share with it.
pub fn relay_target_menu_choice(
    mut chosen: MessageReader<ContextChosen>,
    mut actions: MessageWriter<TargetMenuAction>,
) {
    for choice in chosen.read() {
        let action = TargetAction::ORDER.into_iter().find(|a| choice.is(a.id()));
        if let Some(action) = action {
            actions.write(TargetMenuAction {
                target: choice.target,
                action,
            });
        }
    }
}

/// Close the menu when its target goes away (deselected, out of range, dead).
pub fn close_target_menu_on_deselect(
    selected: Res<SelectedEntity>,
    open: Query<Entity, With<ContextMenuRoot>>,
    mut target: ResMut<TargetMenuTarget>,
    mut owner: ResMut<ContextMenuOwner>,
    mut commands: Commands,
) {
    let Some(entity) = target.0 else { return };
    if selected.0 != Some(entity) {
        close_context_menus(&mut commands, &open, &mut owner);
        target.0 = None;
    }
}

/// "Invite party" — the first row with a wire path.
///
/// The row names a *screen* entity; the wire wants the target's spawn id, which
/// is [`NetworkId`]. Whether that becomes 0x7060 or 0x7062 is not decided here:
/// the menu has no idea whether we are in a party, so it states the intent and
/// [`PartyAction`]'s sender resolves it against the roster.
pub fn send_target_menu_party_invite(
    mut actions: MessageReader<TargetMenuAction>,
    ids: Query<&NetworkId>,
    mut party: MessageWriter<PartyAction>,
) {
    for action in actions.read() {
        if action.action != TargetAction::InviteParty {
            continue;
        }
        match ids.get(action.target) {
            Ok(id) => {
                party.write(PartyAction::Invite(id.0));
            }
            // Selected entities always carry a NetworkId; if one does not, the
            // menu should say so rather than send a zero uid.
            Err(_) => warn!(
                "target menu: invite party on {:?}, which has no NetworkId",
                action.target
            ),
        }
    }
}

/// The chat commands that ask a player in sight to trade, verbatim from
/// textuisystem L664 `_TRADE` and L686 `_TRADE2`. They go the menu's way.
pub(crate) const TRADE_COMMAND: ChatCommand = ChatCommand {
    words: &["/Exchange", "/trade"],
    case: Case::Exact,
};

/// A trade typed in the chat, as the menu's "Exchange" on the player of that
/// name in sight.
pub(crate) fn trade_by_chat(
    mut used: MessageReader<ChatCommandUsed>,
    players: PlayersInSight,
    mut log: ResMut<SystemMessageLog>,
    mut actions: MessageWriter<TargetMenuAction>,
) {
    for used in used.read().filter(|used| TRADE_COMMAND.owns(used)) {
        let name = used.rest();
        if name.is_empty() {
            continue;
        }
        match players.named(&name) {
            Some((target, _)) => {
                let action = TargetAction::Exchange;
                actions.write(TargetMenuAction { target, action });
            }
            None => log.tell(NO_SUCH_PLAYER_FALLBACK),
        }
    }
}

/// "Exchange" — the second row with a wire path.
///
/// Same shape as the party funnel: the row names a screen entity, the wire
/// wants its spawn id, and the trade window is *not* opened here — 0x7081 only
/// asks the server to raise the petition on the target
/// (`docs/net-invite-0x3080.md` §4). The window follows on 0x3085 if they
/// accept.
pub fn send_target_menu_exchange_invite(
    mut actions: MessageReader<TargetMenuAction>,
    targets: Query<(&NetworkId, Option<&DisplayName>)>,
    out: NetOut,
    tables: Res<Tables>,
    mut log: ResMut<SystemMessageLog>,
) {
    let ui_strings = &tables.ui_strings;
    for action in actions.read() {
        if action.action != TargetAction::Exchange {
            continue;
        }
        match targets.get(action.target) {
            Ok((id, name)) => {
                out.send(ExchangeInviteRequest { unique_id: id.0 });
                // The original tells the inviter it is waiting, with the
                // target's name — `UIIT_MSG_DEAL_ASKING` (L1714). Without it
                // an unanswered request looks like a dead click.
                let (key, fallback) = exchange::model::DEAL_ASKING;
                let who = name.map(|n| n.0.as_str()).unwrap_or_default();
                log.push(SystemMessageLine {
                    class: Some(SystemMessageClass::Game),
                    text: format_template(ui_strings.get_or(key, fallback), &[who]),
                });
            }
            Err(_) => warn!(
                "target menu: exchange on {:?}, which has no NetworkId",
                action.target
            ),
        }
    }
}

/// "Trace" — follow the target.
///
/// Same funnel shape as the two above, and deliberately the **only** Trace
/// sender in the client: the action window's own Trace slot writes a
/// [`TargetMenuAction`] instead of building its own packet, so there is one
/// wire path and not two.
///
/// Unlike the other two verbs this needs no new opcode — Trace is discriminant
/// 3 of the `0x7074` envelope Attack and Pickup already use
/// ([`ActionCommand::Trace`]). Nothing is awaited: the server answers a refusal
/// on `0xB074` and a start on `0xB070`, both already read by the combat plugin,
/// and a server that answers neither leaves the client exactly as it was.
pub fn send_target_menu_trace(
    mut actions: MessageReader<TargetMenuAction>,
    ids: Query<&NetworkId>,
    out: NetOut,
) {
    for action in actions.read() {
        if action.action != TargetAction::Trace {
            continue;
        }
        let Ok(id) = ids.get(action.target) else {
            // Selected entities always carry a NetworkId; if one does not, say
            // so rather than trace a zero uid.
            warn!(
                "target menu: trace on {:?}, which has no NetworkId",
                action.target
            );
            continue;
        };
        info!("target menu: tracing uid {} (0x7074)", id.0);
        out.send(ObjectActionRequest::Execute(ActionCommand::Trace(
            ActionTarget::Entity { unique_id: id.0 },
        )));
    }
}

/// "Whisper" — the chat input, addressed to the target and focused, through
/// the function the chat itself uses when a sender's name is clicked. Nothing
/// is sent: the player types the line.
pub fn open_target_menu_whisper(
    mut actions: MessageReader<TargetMenuAction>,
    names: Query<&DisplayName>,
    mut focus: ResMut<InputFocus>,
    mut chat: ResMut<ChatState>,
    mut input: Query<(Entity, &mut EditableText), With<ChatInputBox>>,
) {
    for action in actions.read() {
        if action.action != TargetAction::Whisper {
            continue;
        }
        match names.get(action.target) {
            Ok(name) => prefill_whisper_input(&name.0, &mut focus, &mut chat, &mut input),
            Err(_) => warn!(
                "target menu: whisper on {:?}, which has no name",
                action.target
            ),
        }
    }
}

/// "Add friend" — asks the target by its name, as the original's row does
/// `[F OpenVSRO, e404152d5]`. What comes of it is `net::friend`'s to say.
pub fn send_target_menu_friend_request(
    mut actions: MessageReader<TargetMenuAction>,
    names: Query<&DisplayName>,
    out: NetOut,
) {
    for action in actions.read() {
        if action.action != TargetAction::AddFriend {
            continue;
        }
        match names.get(action.target) {
            Ok(name) => {
                out.send(FriendAddRequest {
                    name: name.0.clone(),
                });
            }
            Err(_) => warn!(
                "target menu: add friend on {:?}, which has no name",
                action.target
            ),
        }
    }
}

pub fn cleanup_target_menu(
    mut commands: Commands,
    open: Query<Entity, With<ContextMenuRoot>>,
    mut target: ResMut<TargetMenuTarget>,
    mut owner: ResMut<ContextMenuOwner>,
) {
    close_context_menus(&mut commands, &open, &mut owner);
    target.0 = None;
}

#[cfg(test)]
mod test {
    use super::*;
    use bevy::text::TextEdit;

    /// The rows render in y order, which is neither id order nor record order —
    /// this is the file's own trap, so pin it.
    #[test]
    fn rows_render_in_visual_order_not_id_order() {
        let ids: Vec<u32> = TargetAction::ORDER
            .iter()
            .map(|a| a.original_id())
            .collect();
        // authored y: 353, 373, 392, 412, 431 → ids 14, 15, 17, 16, 18
        assert_eq!(ids, vec![14, 15, 17, 16, 18]);
        // ...which is NOT sorted: id 17 renders above id 16
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        assert_ne!(ids, sorted);
    }

    /// The menu's entries keep the visual order, and a choice of one comes
    /// back as its verb.
    #[test]
    fn a_chosen_entry_comes_back_as_its_verb() {
        let mut app = App::new();
        for (place, action) in TargetAction::ORDER.into_iter().enumerate() {
            app.add_context_entry(action.entry(place));
        }
        app.add_message::<TargetMenuAction>()
            .add_systems(Update, relay_target_menu_choice);
        let shown = app.world().resource::<ContextEntries>();
        let ids: Vec<_> = shown
            .for_target(TargetKind::Player)
            .iter()
            .map(|e| e.id)
            .collect();
        let want: Vec<_> = TargetAction::ORDER.iter().map(|a| a.id()).collect();
        assert_eq!(ids, want);

        let target = app.world_mut().spawn_empty().id();
        let id = TargetAction::Exchange.id();
        app.world_mut().write_message(ContextChosen { id, target });
        app.world_mut().write_message(ContextChosen {
            id: "other.entry",
            target,
        });
        app.update();
        let relayed: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<TargetMenuAction>>()
            .drain()
            .map(|a| a.action)
            .collect();
        assert_eq!(relayed, [TargetAction::Exchange]);
    }

    /// The five keys, verbatim from `targetmenu.2dt`'s `Text` fields.
    #[test]
    fn the_five_keys_match_the_descriptor() {
        let keys: Vec<&str> = TargetAction::ORDER.iter().map(|a| a.label().0).collect();
        assert_eq!(
            keys,
            vec![
                "UIIT_STT_GET_WHISPER",
                "UIIT_CTL_EXCHANGE_TT",
                "UIIT_CTL_FRIENDADD",
                "UIIT_STT_INVITE_PARTY",
                "UIIT_CTL_AUTOTRACE_TT",
            ]
        );
        // the root's own Text is the LAST row's key — a copy-paste, not a
        // caption; nothing here may render it as a title.
        assert_eq!(TargetAction::Trace.label().0, "UIIT_CTL_AUTOTRACE_TT");
    }

    /// The anchor is expressed as the authored offset inside the target
    /// window's band, not as the absolute `638,321` (which would pin the menu
    /// to one screen position at one resolution).
    #[test]
    fn the_anchor_is_relative_to_the_target_window() {
        // 638 - 543 = 95, 321 - 289 = 32
        assert_eq!(MENU_DX, 638.0 - 543.0);
        assert_eq!(MENU_DY, 321.0 - 289.0);
        // and it lands inside the 196-wide band, above its bottom edge
        assert!(MENU_DX > 0.0 && MENU_DX < TARGET_FRAME_W);
        assert!(MENU_DY < 36.0);
    }

    /// "Whisper" opens the chat input addressed to the target, as a click on a
    /// sender's name in the chat does.
    #[test]
    fn whisper_opens_the_chat_input() {
        let mut app = App::new();
        app.init_resource::<InputFocus>()
            .init_resource::<ChatState>()
            .add_message::<TargetMenuAction>()
            .add_systems(Update, open_target_menu_whisper);
        let input = app
            .world_mut()
            .spawn((ChatInputBox, EditableText::new("")))
            .id();
        let target = app.world_mut().spawn(DisplayName("Alice".into())).id();
        app.world_mut().write_message(TargetMenuAction {
            target,
            action: TargetAction::Whisper,
        });
        app.update();

        let text = app.world().get::<EditableText>(input).unwrap();
        assert_eq!(
            text.pending_edits.last(),
            Some(&TextEdit::Insert("$Alice ".into()))
        );
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(input));
    }
}

/// Self-registration for the target right-click menu (#448) (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct TargetMenuPlugin;

impl Plugin for TargetMenuPlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        for (place, action) in TargetAction::ORDER.into_iter().enumerate() {
            app.add_context_entry(action.entry(place));
        }
        app.init_resource::<TargetMenuTarget>()
            .init_resource::<ContextMenuOwner>()
            .add_message::<TargetMenuAction>()
            .add_chat_command(TRADE_COMMAND)
            .add_systems(OnExit(SceneState::GameWorld), cleanup_target_menu)
            // the ub_new_wnd_ popup, live game world only (it acts on a
            // selected remote player) (#448)
            .add_systems(
                Update,
                (
                    open_target_menu,
                    activate_target_menu_row,
                    relay_target_menu_choice,
                    close_target_menu_on_deselect,
                    trade_by_chat,
                    send_target_menu_party_invite,
                    send_target_menu_exchange_invite,
                    send_target_menu_trace,
                    open_target_menu_whisper,
                    send_target_menu_friend_request,
                )
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}
