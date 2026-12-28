//! Chat input: the vanilla Enter toggle and channel-prefix parsing.
//!
//! Idea: Enter opens (and focuses) the input row, Enter again parses + sends
//! and closes it; Esc aborts. A leading channel char reroutes the message —
//! `#` party, `@` guild, `%` union, `&` academy, `$name msg` whisper —
//! otherwise the active tab decides. Sent lines don't echo immediately: they
//! park in [`ChatState::pending`] under the request's rolling `chat_index`
//! and enter the history when the 0xB025 ack confirms (see `net.rs`).

use bevy::ecs::system::SystemParam;
use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::text::{EditableText, TextEdit};
use bevy::ui_widgets::{Activate, Button};

use packets::agent::chat::{chat_type, ChatRequest, WhisperBlockAction};
use packets::agent::friend::FriendAddRequest;
use packets::agent::prelude::CharacterActionRequest;

use crate::assets::FontAssets;
use crate::core::chat::{ChatCommandUsed, ChatCommands};
use crate::net::out::NetOut;
use crate::plugins::hud::chat::blocked::{BlockList, BlockOrder};
use crate::plugins::hud::cos_command::CosOrder;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::stall::owner::OpenStallCommand;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::hud::target_menu::{TargetAction, TargetMenuAction};
use crate::plugins::net::entities::{DisplayName, NetworkId, RemoteEntity};
use crate::plugins::net::guild::GuildAction;
use crate::plugins::net::party::{PartyAction, PartyRoster};
use crate::plugins::textdata::Tables;

use super::model::{ChatHistory, ChatLine, ChatLineKind, ChatState, ChatTab};
use super::ui::{ChatInputBox, ChatWhisperEntries};
use crate::plugins::hud::scale::{hud_scale, text_px};

/// A parsed outgoing message.
#[derive(Debug, PartialEq)]
pub struct Outgoing {
    pub chat_type: u8,
    pub receiver: Option<String>,
    pub message: String,
}

/// Channel-prefix parsing; `None` when nothing sendable remains (empty
/// message, or a whisper without recipient/message). `mode` is the chat-mode
/// dropdown's selection (`GDR_CHAT_MODE_*`), which the tab strip keeps in
/// step, so an unprefixed line goes where the dropdown says.
pub fn parse_outgoing(text: &str, mode: ChatTab) -> Option<Outgoing> {
    let text = text.trim();
    let (chat_type, receiver, message) = match text.chars().next()? {
        '#' => (chat_type::PARTY, None, &text[1..]),
        '@' => (chat_type::GUILD, None, &text[1..]),
        '%' => (chat_type::UNION, None, &text[1..]),
        '&' => (chat_type::ACADEMY, None, &text[1..]),
        '$' => {
            let rest = &text[1..];
            let (name, message) = rest.split_once(' ')?;
            if name.is_empty() {
                return None;
            }
            (chat_type::PM, Some(name.to_string()), message)
        }
        _ => (mode.default_chat_type(), None, text),
    };
    let message = message.trim();
    if message.is_empty() {
        return None;
    }
    Some(Outgoing {
        chat_type,
        receiver,
        message: message.to_string(),
    })
}

/// The original's whisper chat-commands, verbatim from the user's PK2
/// (`Media/server_dep/silkroad/textdata/textuisystem.txt`):
/// `UIIT_STT_CHAT_COMMAND_SECRET_TALK` L668 `/Whisper`,
/// `_WHISPER1` L676 `/whisper`, `_WHISPER2` L677 `/W`,
/// `_WHISPER3`-`_WHISPER5` L678-680 `/w`.
///
/// The table lists `/W` and `/w` as separate entries, so the original matches
/// case-sensitively and so do we — the four distinct spellings below are the
/// whole vocabulary for this command.
const WHISPER_COMMANDS: [&str; 4] = ["/Whisper", "/whisper", "/W", "/w"];

/// `UIIT_STT_CHAT_COMMAND_REPLY1`-`_REPLY4`, textuisystem L672-675: answer the
/// newest whisper without retyping the name.
const REPLY_COMMANDS: [&str; 4] = ["/Reply", "/r", "/re", "/R"];

/// The three commands that ask somebody by name to become a friend (0x7302),
/// textuisystem L681, L682 and L691. The original's client acts on the first two
/// `[F OpenVSRO, e404152d5]`; the third is in the data with them.
const FRIEND_COMMANDS: [&str; 3] = ["/invite", "/friend", "/f"];

/// The commands that put a name on one of the two block lists, or take it off
/// [F OpenVSRO, e404152d5: CIFChatViewer::ProcessChatCommand].
const BLOCK_COMMANDS: [(&str, BlockList, WhisperBlockAction); 4] = [
    ("/ban", BlockList::Chat, WhisperBlockAction::Block), // L687 _BLOCK
    ("/unban", BlockList::Chat, WhisperBlockAction::Unblock), // L688 _ADMISSION
    ("/mute", BlockList::Whispers, WhisperBlockAction::Block), // L689 _WHISPER_BLOCK
    ("/unmute", BlockList::Whispers, WhisperBlockAction::Unblock), // L690 _WHISPER_ADMISSION
];

/// The commands for the summon whose bar is up, `UIIT_KEY_COS_*` in
/// textuisystem. `/charm` (L2026) is not among them: it presses the key that
/// tames, and we have none.
const PET_COMMANDS: [(&str, CosOrder); 8] = [
    ("/attack", CosOrder::Attack),              // L2025 _ATTACK
    ("/unsummon", CosOrder::Recall),            // L2027 _RETURN
    ("/board", CosOrder::Ride),                 // L2028 _RIDING
    ("/dismount", CosOrder::Ride),              // L2029 _DISMOUNT
    ("/vanish", CosOrder::Release),             // L2030 _LEAVEOUT
    ("/follow", CosOrder::Follow),              // L2031 _FOLLOW
    ("/offensive", CosOrder::Offensive(true)),  // L2032 _AGGRESSIVE
    ("/defensive", CosOrder::Offensive(false)), // L2033 _DEFENSIVE
];

/// What a command asks a player nearby for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Trade,
    Party,
    Guild,
}

/// The commands that ask a player nearby for something, each with its line in
/// textuisystem.
///
/// All three requests (0x7081, 0x7060 or 0x7062, 0x70F3) carry the spawn id of
/// the player and never a name, so the name is looked up among the *visible*
/// ones. One that resolves to nobody is reported, not sent as id 0.
const ASK_COMMANDS: [(&str, Ask); 7] = [
    ("/Exchange", Ask::Trade),      // L664 _TRADE
    ("/InviteToParty", Ask::Party), // L666 _PARTY_INVITE
    ("/party", Ask::Party),         // L683 _PARTY_INVITE2
    ("/join", Ask::Guild),          // L684 _GUILD_INVITE1
    ("/guild", Ask::Guild),         // L685 _GUILD_INVITE2
    ("/trade", Ask::Trade),         // L686 _TRADE2
    ("/g", Ask::Guild),             // L692 _GUILD_INVITE
];

/// The two party verbs that ask nobody nearby: L667 `_PARTY_EXPEL` names a
/// member, whom the party roster knows, and L671 `_PARTY_EXIT` takes nothing.
const PARTY_EXPEL_COMMAND: &str = "/BanishFromParty";
const PARTY_LEAVE_COMMAND: &str = "/LeaveTheParty";

/// `UIIT_STT_CHAT_COMMAND_SITDOWN`, textuisystem L670. It does what the action
/// "Sit/Stand" does, so it gets one that sits up again.
const SIT_COMMAND: &str = "/SitDown";

/// The rest of the original's vocabulary, verbatim from the same table. Its own
/// client does nothing on any of them [F OpenVSRO, e404152d5:
/// CIFChatViewer::ProcessChatCommand], so they are **named here rather than
/// implemented**: a command that parses and then silently does nothing is the
/// dead wire this file is trying to remove. Reaching one of them answers with
/// `UIIT_CHATERR_INVALID_COMMAND` and logs the command, so the player gets
/// feedback.
const UNSUPPORTED_COMMANDS: [&str; 8] = [
    "/Acquire",                // L663 _FINDUSER
    "/Fight",                  // L665 _PVP_PROPOSAL
    "/BlockFriendInvitation",  // L4584 _FRIEND_BLOCK
    "/AcceptFriendInvitation", // L4585 _FRIEND_ADMISSION
    "/BlockGuildInvitation",   // L4586 _GUILD_BLOCK
    "/AcceptGuildInvitation",  // L4587 _GUILD_ADMISSION
    "/BlockTradeInvitation",   // L4588 _TRADE_BLOCK
    "/AcceptTradeInvitation",  // L4589 _TRADE_ADMISSION
];

/// `UIIT_STT_CHAT_COMMAND_PARTY_*` needs a target and did not get one, or the
/// name matched nobody. Our wording — the original's own "no such user" string
/// is not bound to these commands by any source we have.
pub const NO_SUCH_PLAYER_FALLBACK: &str = "No such player nearby.";
pub const NO_SUCH_MEMBER_FALLBACK: &str = "No party member by that name.";

/// `UIIT_STT_CHAT_COMMAND_STREETSTORE`, textuisystem L669 — the one command
/// this file has moved OUT of [`UNSUPPORTED_COMMANDS`], because `0x70B1` now
/// gives it the request path it was missing (#781).
const STALL_COMMAND: &str = "/Stall";

/// `UIIT_CHATERR_INVALID_COMMAND`, textuisystem L1730.
pub const INVALID_COMMAND_KEY: &str = "UIIT_CHATERR_INVALID_COMMAND";
pub const INVALID_COMMAND_FALLBACK: &str = "Invalid chat command.";

/// How a `/…` line is routed.
#[derive(Debug, PartialEq)]
pub enum SlashRoute {
    /// A chat command that carries a message to the server (a whisper).
    Chat(Outgoing),
    /// A chat command with nothing sendable left (`/w Foo` without a message,
    /// or `/r` before any whisper arrived). Dropped, exactly like the
    /// `$`-prefixed form.
    Incomplete,
    /// In the original's vocabulary, but openroad has no request path for it.
    /// Answered with `UIIT_CHATERR_INVALID_COMMAND` and logged — never
    /// swallowed, because a parsed command with no effect is a dead wire.
    Unsupported,
    /// Not in the chat vocabulary: one of the chat commands features add
    /// (`core::chat`), or none.
    Command,
    /// Ask the character of this name to become a friend. The wire takes the
    /// name, so there is nothing to resolve.
    Friend(String),
    /// Put a name on a block list, or take it off.
    Block(BlockOrder),
    /// Ask the player of this name for something. The name is still unresolved
    /// here: `route_slash` is a pure parser with no view of the world or the
    /// roster, so resolution happens at the call site.
    Ask(Ask, String),
    /// One of the two other party verbs, its name as unresolved.
    Party(PartySlash),
    /// Sit down, or get up again.
    Sit,
    /// Tell the summon whose bar is up. Without one nothing happens.
    Pet(CosOrder),
    /// `/Stall [title]` (`UIIT_STT_CHAT_COMMAND_STREETSTORE`, L669): open a
    /// player stall. It left [`SlashRoute::Unsupported`] the moment its
    /// request path existed — `0x70B1 StallCreateRequest{title}` (#781).
    /// `None` means the command carried no title, and the player is asked for
    /// it.
    OpenStall(Option<String>),
}

/// A parsed party command, before its name (if any) is resolved to an id.
#[derive(Debug, PartialEq, Eq)]
pub enum PartySlash {
    /// Expel a party member.
    Expel(String),
    /// Leave the party — no argument.
    Leave,
}

/// What a command does that takes a name. A missing one is Incomplete, exactly
/// like a whisper without a message — parsed, nothing to send.
fn named(rest: &str, route: impl FnOnce(String) -> SlashRoute) -> SlashRoute {
    match rest.trim() {
        "" => SlashRoute::Incomplete,
        name => route(name.to_string()),
    }
}

/// Idea: the original ships a localizable slash-command vocabulary
/// (`UIIT_STT_CHAT_COMMAND_*`, textuisystem L663-692 and L4584-4589, and
/// `UIIT_KEY_COS_*`, L2025-2033) that is resolved *before* anything else looks
/// at the leading `/`. We implement the commands whose request path exists, name
/// the rest as [`SlashRoute::Unsupported`], and leave everything outside the
/// vocabulary to the GM dispatcher.
///
/// `last_whisper_from` is [`ChatState::last_whisper_from`], recorded on the
/// incoming-whisper path in `net.rs`; it is the only source for `/Reply`'s
/// target.
pub fn route_slash(text: &str, last_whisper_from: Option<&str>) -> SlashRoute {
    let text = text.trim();
    let (command, rest) = match text.split_once(' ') {
        Some(split) => split,
        None => (text, ""),
    };
    let rest = rest.trim_start();

    if WHISPER_COMMANDS.contains(&command) {
        let Some((name, message)) = rest.split_once(' ') else {
            return SlashRoute::Incomplete;
        };
        let message = message.trim();
        if name.is_empty() || message.is_empty() {
            return SlashRoute::Incomplete;
        }
        return SlashRoute::Chat(Outgoing {
            chat_type: chat_type::PM,
            receiver: Some(name.to_string()),
            message: message.to_string(),
        });
    }

    if REPLY_COMMANDS.contains(&command) {
        let message = rest.trim();
        // No partner yet, or nothing to say: nothing sendable, same as above.
        let (Some(name), false) = (last_whisper_from, message.is_empty()) else {
            return SlashRoute::Incomplete;
        };
        return SlashRoute::Chat(Outgoing {
            chat_type: chat_type::PM,
            receiver: Some(name.to_string()),
            message: message.to_string(),
        });
    }

    if command == PARTY_LEAVE_COMMAND {
        return SlashRoute::Party(PartySlash::Leave);
    }
    if let Some((_, ask)) = ASK_COMMANDS.iter().find(|(word, _)| *word == command) {
        return named(rest, |name| SlashRoute::Ask(*ask, name));
    }
    if command == PARTY_EXPEL_COMMAND {
        return named(rest, |name| SlashRoute::Party(PartySlash::Expel(name)));
    }
    if FRIEND_COMMANDS.contains(&command) {
        return named(rest, SlashRoute::Friend);
    }

    if command == SIT_COMMAND {
        return SlashRoute::Sit;
    }
    if let Some((_, order)) = PET_COMMANDS.iter().find(|(word, _)| *word == command) {
        return SlashRoute::Pet(*order);
    }

    let block = BLOCK_COMMANDS.iter().find(|(word, ..)| *word == command);
    if let Some((_, list, action)) = block {
        // A name is blocked whether or not somebody has it, so a word too many
        // must not become part of it.
        let Some(name) = rest.split_whitespace().next() else {
            return SlashRoute::Incomplete;
        };
        return SlashRoute::Block(BlockOrder {
            list: *list,
            action: *action,
            name: name.to_string(),
        });
    }

    if command == STALL_COMMAND {
        let title = rest.trim();
        return SlashRoute::OpenStall((!title.is_empty()).then(|| title.to_string()));
    }

    if UNSUPPORTED_COMMANDS.contains(&command) {
        return SlashRoute::Unsupported;
    }

    SlashRoute::Command
}

/// The optimistic own-line parked until the server ack.
fn own_line(outgoing: &Outgoing, own_name: &str) -> ChatLine {
    let (kind, sender) = match outgoing.chat_type {
        chat_type::PM => (
            ChatLineKind::WhisperTo,
            outgoing.receiver.clone().unwrap_or_default(),
        ),
        chat_type::PARTY => (ChatLineKind::Party, own_name.to_string()),
        chat_type::GUILD => (ChatLineKind::Guild, own_name.to_string()),
        chat_type::UNION => (ChatLineKind::Union, own_name.to_string()),
        chat_type::ACADEMY => (ChatLineKind::Academy, own_name.to_string()),
        _ => (ChatLineKind::All, own_name.to_string()),
    };
    ChatLine {
        kind,
        sender: Some(sender),
        text: outgoing.message.clone(),
    }
}

/// What a command has others carry out.
#[derive(SystemParam)]
pub struct Orders<'w> {
    commands: Option<Res<'w, ChatCommands>>,
    used: MessageWriter<'w, ChatCommandUsed>,
    party: MessageWriter<'w, PartyAction>,
    guild: MessageWriter<'w, GuildAction>,
    target: MessageWriter<'w, TargetMenuAction>,
    stall: MessageWriter<'w, OpenStallCommand>,
    block: MessageWriter<'w, BlockOrder>,
    pet: MessageWriter<'w, CosOrder>,
}

/// Enter/Esc handling for the input row (vanilla toggle behavior).
#[allow(clippy::too_many_arguments)]
pub fn handle_chat_enter(
    keys: Res<ButtonInput<KeyCode>>,
    enter_consumed: Res<crate::plugins::hud::focus::EnterConsumed>,
    time: Res<Time>,
    mut focus: ResMut<InputFocus>,
    mut state: ResMut<ChatState>,
    mut input: Query<(Entity, &mut EditableText), With<ChatInputBox>>,
    vitals: Res<PlayerVitals>,
    out: NetOut,
    tables: Res<Tables>,
    mut log: ResMut<SystemMessageLog>,
    nearby: Query<(Entity, &DisplayName, &NetworkId, &RemoteEntity)>,
    roster: Res<PartyRoster>,
    mut orders: Orders,
) {
    let ui_strings = &tables.ui_strings;
    let Ok((entity, mut editable)) = input.single_mut() else {
        return;
    };

    // The input row is always visible; "open" = the editable text is focused.
    // The user can also focus it by clicking, so derive the state from the
    // actual focus (keeps the Esc-menu guard and the idle fade in sync).
    let focused = focus.get() == Some(entity);
    if state.input_open != focused {
        state.input_open = focused;
    }

    // A dialog that confirmed on this press already claimed it
    // (`hud::focus::confirm_focused_dialog_on_enter`, ordered before this).
    // Without the check, one Enter would both dismiss the dialog and drop the
    // player into the chat input underneath it.
    let enter = crate::plugins::hud::focus::enter_pressed(&keys) && !enter_consumed.0;
    let escape = keys.just_pressed(KeyCode::Escape);
    if !enter && !escape {
        return;
    }

    if !focused {
        if enter && !state.collapsed {
            state.input_open = true;
            focus.set(entity, FocusCause::Navigated);
        }
        return;
    }

    let close = |state: &mut ChatState, focus: &mut InputFocus| {
        state.input_open = false;
        if focus.get() == Some(entity) {
            focus.clear();
        }
    };

    if escape {
        close(&mut state, &mut focus);
        return;
    }
    if editable.is_composing() {
        return;
    }

    let text = editable.value().to_string();
    // A leading '/' is either one of the original's chat commands (`/w Foo hi`
    // is a whisper and must reach the server) or a chat command a feature
    // added (`core::chat`, e.g. GM's /invisible). Resolve the chat vocabulary
    // first, then the added commands.
    let outgoing = if text.trim().starts_with('/') {
        match route_slash(&text, state.last_whisper_from.as_deref()) {
            SlashRoute::Chat(outgoing) => Some(outgoing),
            SlashRoute::Incomplete => None,
            SlashRoute::Unsupported => {
                // In the original's vocabulary, but we have no request path for
                // it. Say so instead of dropping it silently — and keep the
                // command in the log so the gap stays findable.
                warn!("chat: {} is not implemented yet", text.trim());
                log.tell(ui_strings.get_plain_or(INVALID_COMMAND_KEY, INVALID_COMMAND_FALLBACK));
                None
            }
            SlashRoute::Friend(name) => {
                out.send(FriendAddRequest { name });
                None
            }
            SlashRoute::Block(order) => {
                orders.block.write(order);
                None
            }
            SlashRoute::Pet(order) => {
                orders.pet.write(order);
                None
            }
            SlashRoute::Sit => {
                out.send(CharacterActionRequest::sit_stand());
                None
            }
            SlashRoute::Ask(ask, name) => {
                let asked = nearby
                    .iter()
                    .find(|(_, shown, _, kind)| **kind == RemoteEntity::Player && shown.0 == name);
                if let Some((target, _, id, _)) = asked {
                    match ask {
                        Ask::Trade => {
                            let action = TargetAction::Exchange;
                            orders.target.write(TargetMenuAction { target, action });
                        }
                        Ask::Party => {
                            orders.party.write(PartyAction::Invite(id.0));
                        }
                        Ask::Guild => {
                            orders.guild.write(GuildAction::Invite(id.0));
                        }
                    }
                } else {
                    warn!("chat: {} resolved to nobody", text.trim());
                    log.tell(NO_SUCH_PLAYER_FALLBACK);
                }
                None
            }
            SlashRoute::Party(PartySlash::Leave) => {
                orders.party.write(PartyAction::Leave);
                None
            }
            SlashRoute::Party(PartySlash::Expel(name)) => {
                // Both halves are presence-masked, so a member the server
                // has not named — or not given an id — cannot be kicked by
                // name; that resolves to the "no such member" line rather
                // than to a kick aimed at id 0.
                let member = roster
                    .members
                    .iter()
                    .find(|member| member.name.as_deref() == Some(name.as_str()))
                    .and_then(|member| member.member_id);
                if let Some(id) = member {
                    orders.party.write(PartyAction::Kick(id));
                } else {
                    warn!("chat: {} resolved to nobody", text.trim());
                    log.tell(NO_SUCH_MEMBER_FALLBACK);
                }
                None
            }
            SlashRoute::OpenStall(title) => {
                orders.stall.write(OpenStallCommand { title });
                None
            }
            SlashRoute::Command => {
                let mut words = text.split_whitespace();
                let typed = words.next().unwrap_or("/");
                let known = orders.commands.as_ref().and_then(|c| c.find(typed));
                match known {
                    Some(word) => {
                        let args = words.map(str::to_owned).collect();
                        orders.used.write(ChatCommandUsed { word, args });
                    }
                    None if typed != "/" => log.tell(format!("There is no command {typed}")),
                    None => {}
                }
                None
            }
        }
    } else {
        parse_outgoing(&text, state.mode)
    };
    let Some(outgoing) = outgoing else {
        editable.clear();
        close(&mut state, &mut focus);
        return;
    };

    // whispering yourself is a no-op (and go-sro would happily deliver it)
    if outgoing.chat_type == chat_type::PM
        && outgoing
            .receiver
            .as_deref()
            .is_some_and(|receiver| receiver.eq_ignore_ascii_case(&vitals.name))
    {
        warn!("chat: not sending, cannot whisper yourself");
        editable.clear();
        close(&mut state, &mut focus);
        return;
    }

    if let Some(until) = state.restricted_until {
        let now = time.elapsed_secs_f64();
        if now < until {
            warn!(
                "chat: not sending, restricted for {} more seconds",
                (until - now).ceil() as u64
            );
            editable.clear();
            close(&mut state, &mut focus);
            return;
        }
    }

    let chat_index = state.next_chat_index;
    let request = ChatRequest {
        chat_type: outgoing.chat_type,
        chat_index,
        receiver: outgoing.receiver.clone(),
        message: outgoing.message.clone(),
    };
    if out.send(request) {
        state.next_chat_index = chat_index.wrapping_add(1);
        state
            .pending
            .insert(chat_index, own_line(&outgoing, &vitals.name));
    }
    editable.clear();
    close(&mut state, &mut focus);
}

/// Rebuild the whisper-partner rows (recent distinct names, newest first,
/// never yourself); clicking one prefills `$name ` and opens the input.
pub fn refresh_whisper_panel(
    mut commands: Commands,
    history: Res<ChatHistory>,
    state: Res<ChatState>,
    fonts: Res<FontAssets>,
    vitals: Res<PlayerVitals>,
    entries: Query<Entity, With<ChatWhisperEntries>>,
    mut was_open: Local<bool>,
) {
    // rebuild only when the panel (re)opens or the history changes while open
    let just_opened = state.whisper_panel_open && !*was_open;
    *was_open = state.whisper_panel_open;
    if !state.whisper_panel_open || !(history.is_changed() || just_opened) {
        return;
    }
    let Ok(container) = entries.single() else {
        return;
    };

    let mut partners: Vec<String> = Vec::new();
    for line in history.iter().collect::<Vec<_>>().into_iter().rev() {
        let is_whisper = matches!(
            line.kind,
            ChatLineKind::WhisperFrom | ChatLineKind::WhisperTo
        );
        if !is_whisper {
            continue;
        }
        if let Some(name) = &line.sender {
            if !name.eq_ignore_ascii_case(&vitals.name) && !partners.iter().any(|p| p == name) {
                partners.push(name.clone());
            }
        }
        if partners.len() >= 8 {
            break;
        }
    }

    let font = fonts.nine.clone();
    commands.entity(container).despawn_related::<Children>();
    commands.entity(container).with_children(|parent| {
        for name in partners {
            let display = name.clone();
            parent
                .spawn((
                    Text(display),
                    TextFont {
                        font: font.clone().into(),
                        font_size: FontSize::Px(text_px(11.0, hud_scale())),
                        ..default()
                    },
                    TextColor(Color::WHITE),
                    TextLayout::new(Justify::Left, LineBreak::NoWrap),
                    Node {
                        width: percent(100.0),
                        height: px(14.0 * hud_scale()),
                        flex_shrink: 0.0,
                        ..default()
                    },
                    Button,
                ))
                .observe(
                    move |_: On<Activate>,
                          mut focus: ResMut<InputFocus>,
                          mut state: ResMut<ChatState>,
                          mut input: Query<(Entity, &mut EditableText), With<ChatInputBox>>| {
                        state.whisper_panel_open = false;
                        prefill_whisper_input(&name, &mut focus, &mut state, &mut input);
                    },
                );
        }
    });
}

/// Prefill the input with `$name ` (caret at the end) and focus it, starting
/// a whisper to `name`. Shared by the whisper-panel rows and clicks on sender
/// names in the message list.
pub fn prefill_whisper_input(
    name: &str,
    focus: &mut InputFocus,
    state: &mut ChatState,
    input: &mut Query<(Entity, &mut EditableText), With<ChatInputBox>>,
) {
    prefill_input(format!("${name} "), focus, state, input);
}

/// Put `text` into the input (caret at the end) and focus it, for the player to
/// finish and send.
pub fn prefill_input(
    text: String,
    focus: &mut InputFocus,
    state: &mut ChatState,
    input: &mut Query<(Entity, &mut EditableText), With<ChatInputBox>>,
) {
    let Ok((entity, mut editable)) = input.single_mut() else {
        return;
    };
    // SelectAll + Insert instead of `clear()` + Insert: `clear()` leaves
    // parley's selection at a stale byte index, and a same-frame Insert then
    // panics inside apply_text_edits.
    editable.queue_edit(TextEdit::SelectAll);
    editable.queue_edit(TextEdit::Insert(text.into()));
    state.input_open = true;
    focus.set(entity, FocusCause::Navigated);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::queued;
    use crate::plugins::hud::focus::EnterConsumed;
    use crate::plugins::net::entities::NetworkEntities;

    /// #293: an unprefixed line follows the chat-mode dropdown, not the tab
    /// being read — that is the whole point of `GDR_CHAT_MODE_*`.
    #[test]
    fn plain_text_uses_the_selected_chat_mode() {
        let out = parse_outgoing("hello", ChatTab::Guild).unwrap();
        assert_eq!(out.chat_type, chat_type::GUILD);
        assert_eq!(out.receiver, None);
        assert_eq!(out.message, "hello");
    }

    #[test]
    fn prefixes_override_the_chat_mode() {
        for (prefix, expected) in [
            ('#', chat_type::PARTY),
            ('@', chat_type::GUILD),
            ('%', chat_type::UNION),
            ('&', chat_type::ACADEMY),
        ] {
            let out = parse_outgoing(&format!("{prefix}hi"), ChatTab::All).unwrap();
            assert_eq!(out.chat_type, expected);
            assert_eq!(out.message, "hi");
        }
    }

    #[test]
    fn whisper_splits_recipient_and_message() {
        let out = parse_outgoing("$Foo hi there", ChatTab::All).unwrap();
        assert_eq!(out.chat_type, chat_type::PM);
        assert_eq!(out.receiver.as_deref(), Some("Foo"));
        assert_eq!(out.message, "hi there");
    }

    #[test]
    fn empty_or_incomplete_input_is_rejected() {
        assert_eq!(parse_outgoing("", ChatTab::All), None);
        assert_eq!(parse_outgoing("   ", ChatTab::All), None);
        assert_eq!(parse_outgoing("#", ChatTab::All), None);
        assert_eq!(parse_outgoing("#   ", ChatTab::All), None);
        assert_eq!(parse_outgoing("$Foo", ChatTab::All), None);
        assert_eq!(parse_outgoing("$ hi", ChatTab::All), None);
    }

    /// Regression for #293: `/whisper Foo hi` used to hit the GM dispatcher
    /// and never reached the server.
    #[test]
    fn whisper_slash_commands_route_to_the_server() {
        for command in WHISPER_COMMANDS {
            let SlashRoute::Chat(out) = route_slash(&format!("{command} Foo hi there"), None)
            else {
                panic!("{command} was not routed to chat");
            };
            assert_eq!(out.chat_type, chat_type::PM, "{command}");
            assert_eq!(out.receiver.as_deref(), Some("Foo"), "{command}");
            assert_eq!(out.message, "hi there", "{command}");
        }
    }

    /// textuisystem.txt L677/L678 list `/W` and `/w` as separate entries, so
    /// matching is case-sensitive and the vocabulary is exactly these four.
    #[test]
    fn whisper_command_vocabulary_is_the_data_one() {
        assert_eq!(WHISPER_COMMANDS, ["/Whisper", "/whisper", "/W", "/w"]);
        assert_eq!(route_slash("/WHISPER Foo hi", None), SlashRoute::Command);
    }

    /// Everything outside the chat vocabulary is looked up among the added
    /// commands; an incomplete whisper is dropped instead of leaking to them.
    /// `/party` is in the vocabulary (L683) and now has a request path, so it
    /// routes to `Ask` — never to `Command` (#606, then #32).
    #[test]
    fn non_chat_slash_commands_go_to_the_added_commands() {
        assert_eq!(route_slash("/invisible", None), SlashRoute::Command);
        assert_eq!(
            route_slash("/party come", None),
            SlashRoute::Ask(Ask::Party, "come".to_string())
        );
        assert_eq!(route_slash("/w Foo", None), SlashRoute::Incomplete);
        assert_eq!(route_slash("/w Foo   ", None), SlashRoute::Incomplete);
        assert_eq!(route_slash("/w", None), SlashRoute::Incomplete);
    }

    /// #606: `/Reply` and its three spellings (textuisystem L672-675) answer
    /// the newest whisper, whose sender `net.rs` records in
    /// `ChatState::last_whisper_from`.
    #[test]
    fn reply_commands_target_the_last_whisper_partner() {
        for command in REPLY_COMMANDS {
            let SlashRoute::Chat(out) = route_slash(&format!("{command} hi there"), Some("Foo"))
            else {
                panic!("{command} was not routed to chat");
            };
            assert_eq!(out.chat_type, chat_type::PM, "{command}");
            assert_eq!(out.receiver.as_deref(), Some("Foo"), "{command}");
            // the whole rest is the message — a reply carries no name
            assert_eq!(out.message, "hi there", "{command}");
        }
    }

    /// Without a partner there is nothing to send, so the line is dropped
    /// rather than guessed at or leaked to the GM dispatcher.
    #[test]
    fn reply_without_a_partner_or_message_is_dropped() {
        assert_eq!(route_slash("/r hi", None), SlashRoute::Incomplete);
        assert_eq!(route_slash("/r", Some("Foo")), SlashRoute::Incomplete);
        assert_eq!(route_slash("/r    ", Some("Foo")), SlashRoute::Incomplete);
    }

    /// The vocabulary is the data's, transcribed verbatim: the 34 distinct
    /// strings of textuisystem L663-692 and L4584-4589 (36 keys, whose values
    /// collapse to 34 distinct commands because `_WHISPER3`-`_WHISPER5` all
    /// spell `/w`). The total is a property of the data and must not move when
    /// a command gains a request path — only its column does.
    #[test]
    fn the_vocabulary_is_the_whole_data_table() {
        assert_eq!(WHISPER_COMMANDS.len(), 4);
        assert_eq!(REPLY_COMMANDS, ["/Reply", "/r", "/re", "/R"]);
        let single = [
            STALL_COMMAND,
            SIT_COMMAND,
            PARTY_EXPEL_COMMAND,
            PARTY_LEAVE_COMMAND,
        ];
        let mut all: Vec<&str> = WHISPER_COMMANDS
            .iter()
            .chain(REPLY_COMMANDS.iter())
            .chain(FRIEND_COMMANDS.iter())
            .chain(ASK_COMMANDS.iter().map(|(command, _)| command))
            .chain(BLOCK_COMMANDS.iter().map(|(command, ..)| command))
            .chain(single.iter())
            .chain(UNSUPPORTED_COMMANDS.iter())
            .copied()
            .collect();
        assert_eq!(all.len(), 34);
        all.sort_unstable();
        let mut unique = all.clone();
        unique.dedup();
        assert_eq!(all, unique, "no command may appear in two roles");
        assert!(
            all.iter().all(|c| c.starts_with('/') && c.len() > 1),
            "every entry is a slash command: {all:?}"
        );
    }

    /// A command the data ships but openroad cannot perform must never be
    /// swallowed: it answers with `UIIT_CHATERR_INVALID_COMMAND` (L1730) and
    /// is logged. This is the regression against re-creating a dead wire.
    #[test]
    fn vocabulary_commands_without_a_request_path_are_not_swallowed() {
        for command in UNSUPPORTED_COMMANDS {
            assert_eq!(
                route_slash(command, Some("Foo")),
                SlashRoute::Unsupported,
                "{command}"
            );
            assert_eq!(
                route_slash(&format!("{command} Bar"), Some("Foo")),
                SlashRoute::Unsupported,
                "{command} with an argument"
            );
        }
        assert_eq!(INVALID_COMMAND_KEY, "UIIT_CHATERR_INVALID_COMMAND");
    }

    /// Who is asked and who is expelled stays a name — to resolve it takes the
    /// world or the roster, neither of which `route_slash` can see.
    #[test]
    fn a_name_is_parsed_and_not_resolved() {
        assert_eq!(
            route_slash("/LeaveTheParty", None),
            SlashRoute::Party(PartySlash::Leave)
        );
        // leave takes no argument, and a trailing one does not change it
        assert_eq!(
            route_slash("/LeaveTheParty now", None),
            SlashRoute::Party(PartySlash::Leave)
        );
        for (command, ask) in ASK_COMMANDS {
            assert_eq!(
                route_slash(&format!("{command} Alice"), None),
                SlashRoute::Ask(ask, "Alice".to_string()),
                "{command}"
            );
            // no name is nothing to send, exactly like an empty whisper
            assert_eq!(
                route_slash(command, None),
                SlashRoute::Incomplete,
                "{command}"
            );
        }
        assert_eq!(
            route_slash("/BanishFromParty Bob", None),
            SlashRoute::Party(PartySlash::Expel("Bob".to_string()))
        );
        assert_eq!(
            route_slash("/BanishFromParty   ", None),
            SlashRoute::Incomplete
        );
    }

    /// What is typed reaches whoever carries it out: for the player of that
    /// name, not for a monster that has it too, and for nobody else.
    #[test]
    fn a_typed_command_is_carried_out() {
        use crate::core::chat::{Case, ChatAppExt, ChatCommand};

        fn drained<M: Message>(app: &mut App) -> Vec<M> {
            let mut messages = app.world_mut().resource_mut::<Messages<M>>();
            messages.drain().collect()
        }

        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<EnterConsumed>()
            .init_resource::<Time>()
            .init_resource::<InputFocus>()
            .init_resource::<ChatState>()
            .init_resource::<PlayerVitals>()
            .init_resource::<Tables>()
            .init_resource::<SystemMessageLog>()
            .init_resource::<PartyRoster>()
            .init_resource::<NetworkEntities>()
            .add_message::<PartyAction>()
            .add_message::<GuildAction>()
            .add_message::<TargetMenuAction>()
            .add_message::<OpenStallCommand>()
            .add_message::<BlockOrder>()
            .add_message::<CosOrder>()
            .add_chat_command(ChatCommand {
                words: &["/wave"],
                case: Case::Any,
            })
            .add_systems(Update, handle_chat_enter);
        let world = app.world_mut();
        world.spawn((connection, AgentConnection));
        let ann = |id| (DisplayName("Ann".into()), NetworkId(id));
        world.spawn((ann(6), RemoteEntity::Monster));
        let player = world.spawn((ann(7), RemoteEntity::Player)).id();
        let row = world.spawn(ChatInputBox).id();
        let enter = |app: &mut App, line: &str| {
            let world = app.world_mut();
            world.entity_mut(row).insert(EditableText::new(line));
            let mut focus = world.resource_mut::<InputFocus>();
            focus.set(row, FocusCause::Navigated);
            let mut keys = world.resource_mut::<ButtonInput<KeyCode>>();
            keys.reset_all();
            keys.press(KeyCode::Enter);
            app.update();
            assert_eq!(app.world().resource::<InputFocus>().get(), None, "{line}");
        };

        enter(&mut app, "/trade Ann");
        let trades = drained::<TargetMenuAction>(&mut app);
        let trades: Vec<_> = trades.iter().map(|ask| (ask.target, ask.action)).collect();
        assert_eq!(trades, [(player, TargetAction::Exchange)]);
        enter(&mut app, "/party Ann");
        assert_eq!(drained::<PartyAction>(&mut app), [PartyAction::Invite(7)]);
        enter(&mut app, "/guild Ann");
        assert_eq!(drained::<GuildAction>(&mut app), [GuildAction::Invite(7)]);
        enter(&mut app, "/ban Ann");
        assert_eq!(drained::<BlockOrder>(&mut app).len(), 1);
        enter(&mut app, "/follow");
        assert_eq!(drained::<CosOrder>(&mut app), [CosOrder::Follow]);

        enter(&mut app, "/guild Bob");
        assert!(drained::<GuildAction>(&mut app).is_empty());
        assert_eq!(app.world().resource::<SystemMessageLog>().pushed(), 1);

        enter(&mut app, "/Wave Ann");
        let used = drained::<ChatCommandUsed>(&mut app);
        let used: Vec<_> = used.iter().map(|c| (c.word, c.args.clone())).collect();
        assert_eq!(used, [("/wave", vec!["Ann".to_string()])]);
        enter(&mut app, "/nod");
        assert!(drained::<ChatCommandUsed>(&mut app).is_empty());
        assert_eq!(app.world().resource::<SystemMessageLog>().pushed(), 2);

        enter(&mut app, "/SitDown");
        let sent = queued::<AgentConnection>(app.world_mut());
        let opcodes: Vec<_> = sent.iter().map(|(opcode, _)| *opcode).collect();
        assert_eq!(opcodes, [0x704F]);
    }

    /// The name goes out as it was typed; without one there is nothing to send.
    #[test]
    fn the_friend_commands_ask_by_name() {
        for command in FRIEND_COMMANDS {
            assert_eq!(
                route_slash(&format!("{command} Alice "), None),
                SlashRoute::Friend("Alice".to_string()),
                "{command}"
            );
            assert_eq!(
                route_slash(command, None),
                SlashRoute::Incomplete,
                "{command}"
            );
        }
    }

    /// Only the first word is the name.
    #[test]
    fn a_block_command_changes_its_list_by_a_name() {
        use WhisperBlockAction::{Block, Unblock};

        for (command, list, action) in [
            ("/ban", BlockList::Chat, Block),
            ("/unban", BlockList::Chat, Unblock),
            ("/mute", BlockList::Whispers, Block),
            ("/unmute", BlockList::Whispers, Unblock),
        ] {
            let name = "Alice".to_string();
            let order = SlashRoute::Block(BlockOrder { list, action, name });
            for typed in ["Alice", " Alice ", "Alice please"] {
                assert_eq!(route_slash(&format!("{command} {typed}"), None), order);
            }
            for nobody in ["", "  "] {
                let route = route_slash(&format!("{command}{nobody}"), None);
                assert_eq!(route, SlashRoute::Incomplete, "{command}");
            }
        }
    }

    /// `/Stall` left [`UNSUPPORTED_COMMANDS`] as the party verbs did: its
    /// request path (`0x70B1`) now exists, and this file's own rule is that a
    /// command with a path is wired rather than answered with
    /// `UIIT_CHATERR_INVALID_COMMAND` (#781).
    #[test]
    fn the_stall_command_routes_to_a_stall_open_and_no_longer_reads_unsupported() {
        assert_eq!(
            route_slash("/Stall Cheap potions", None),
            SlashRoute::OpenStall(Some("Cheap potions".into()))
        );
        // no title -> the player is asked for it
        assert_eq!(route_slash("/Stall", None), SlashRoute::OpenStall(None));
        assert_eq!(route_slash("/Stall   ", None), SlashRoute::OpenStall(None));
        // the original's table is case-sensitive (see WHISPER_COMMANDS), so
        // the lowercase spelling is not in the vocabulary at all
        assert_eq!(route_slash("/stall", None), SlashRoute::Command);
        assert!(!UNSUPPORTED_COMMANDS.contains(&"/Stall"));
    }
}
