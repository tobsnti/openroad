//! Chat input: the vanilla Enter toggle and channel-prefix parsing.
//!
//! Idea: Enter opens (and focuses) the input row, Enter again parses + sends
//! and closes it; Esc aborts. A leading channel char reroutes the message —
//! `#` party, `@` guild, `%` union, `&` academy, `$name msg` whisper —
//! otherwise the active tab decides. Sent lines don't echo immediately: they
//! park in [`ChatState::pending`] under the request's rolling `chat_index`
//! and enter the history when the 0xB025 ack confirms (see `net.rs`).

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::text::{EditableText, TextEdit};
use bevy::ui_widgets::{Activate, Button};

use packets::agent::chat::{chat_type, ChatRequest};

use crate::assets::FontAssets;
use crate::core::chat::{ChatCommandUsed, ChatCommands};
use crate::net::out::NetOut;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::net::character_info::ShownName;
use crate::plugins::textdata::Tables;

use super::model::{ChatHistory, ChatLine, ChatLineKind, ChatState, ChatTab};
use super::ui::{ChatInputBox, ChatWhisperEntries};
use super::unheard::Listeners;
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
}

/// Idea: the original ships a localizable slash-command vocabulary
/// (`UIIT_STT_CHAT_COMMAND_*`, textuisystem L663-692 and L4584-4589, and
/// `UIIT_KEY_COS_*`, L2025-2033) that is resolved *before* anything else looks
/// at the leading `/`. This file keeps the commands that are the chat's own
/// (whisper and reply) and names the ones without a request path as
/// [`SlashRoute::Unsupported`]; the others belong to the features that carry
/// them out, which add them as chat commands (`core::chat`).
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

    if UNSUPPORTED_COMMANDS.contains(&command) {
        return SlashRoute::Unsupported;
    }

    SlashRoute::Command
}

/// The optimistic own-line parked until the server ack. In the suit of a job (`alias`) strangers
/// read the alias behind a `*`; the guild and the union know the name [F OpenVSRO, e404152d5].
fn own_line(outgoing: &Outgoing, own_name: &str, alias: Option<&str>) -> ChatLine {
    let shown_name = alias.map_or(own_name.to_string(), |alias| format!("*{alias}"));
    let (kind, sender) = match outgoing.chat_type {
        chat_type::PM => (
            ChatLineKind::WhisperTo,
            outgoing.receiver.clone().unwrap_or_default(),
        ),
        chat_type::PARTY => (ChatLineKind::Party, shown_name),
        chat_type::GUILD => (ChatLineKind::Guild, own_name.to_string()),
        chat_type::UNION => (ChatLineKind::Union, own_name.to_string()),
        chat_type::ACADEMY => (ChatLineKind::Academy, own_name.to_string()),
        _ => (ChatLineKind::All, shown_name),
    };
    ChatLine {
        kind,
        sender: Some(sender),
        text: outgoing.message.clone(),
    }
}

/// Enter/Esc handling for the input row (vanilla toggle behavior).
#[allow(clippy::too_many_arguments)]
pub fn handle_chat_enter(
    keys: crate::plugins::hud::focus::FocusKeys,
    enter_consumed: Res<crate::plugins::hud::focus::EnterConsumed>,
    time: Res<Time>,
    mut focus: ResMut<InputFocus>,
    mut state: ResMut<ChatState>,
    mut input: Query<(Entity, &mut EditableText), With<ChatInputBox>>,
    (vitals, shown_name): (Res<PlayerVitals>, ShownName),
    out: NetOut,
    tables: Res<Tables>,
    mut log: ResMut<SystemMessageLog>,
    listeners: Listeners,
    commands: Option<Res<ChatCommands>>,
    mut used: MessageWriter<ChatCommandUsed>,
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
    let enter = keys.enter() && !enter_consumed.0;
    let escape = keys.esc();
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
            SlashRoute::Command => {
                let mut words = text.split_whitespace();
                let typed = words.next().unwrap_or("/");
                let known = commands.as_ref().and_then(|c| c.find(typed));
                match known {
                    Some(word) => {
                        let args = words.map(str::to_owned).collect();
                        used.write(ChatCommandUsed { word, args });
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
    let outgoing = outgoing.filter(|line| listeners.hear(line.chat_type, ui_strings, &mut log));
    let Some(mut outgoing) = outgoing else {
        editable.clear();
        close(&mut state, &mut focus);
        return;
    };
    listeners.sign(&mut outgoing);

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
        let alias = shown_name.get().filter(|name| *name != vitals.name);
        let line = own_line(&outgoing, &vitals.name, alias);
        state.pending.insert(chat_index, line);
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
    use crate::plugins::net::academy::AcademyRoster;
    use crate::plugins::net::entities::NetworkEntities;
    use crate::plugins::net::guild::GuildRoster;

    /// In the suit of a job the guild and the union still read the name.
    #[test]
    fn strangers_read_the_alias() {
        let sender = |chat_type, alias| {
            let outgoing = Outgoing {
                chat_type,
                receiver: None,
                message: "hi".into(),
            };
            own_line(&outgoing, "Ann", alias).sender.unwrap()
        };
        for chat_type in [chat_type::ALL, chat_type::PARTY] {
            assert_eq!(sender(chat_type, Some("Fox")), "*Fox");
            assert_eq!(sender(chat_type, None), "Ann");
        }
        for chat_type in [chat_type::GUILD, chat_type::UNION] {
            assert_eq!(sender(chat_type, Some("Fox")), "Ann");
        }
    }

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
    #[test]
    fn non_chat_slash_commands_go_to_the_added_commands() {
        assert_eq!(route_slash("/invisible", None), SlashRoute::Command);
        assert_eq!(route_slash("/party come", None), SlashRoute::Command);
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
    /// rather than guessed at or leaked to the added commands.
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
    /// a command gains a request path — only its owner does.
    #[test]
    fn the_vocabulary_is_the_whole_data_table() {
        use crate::plugins::hud::chat::blocked::BLOCK_COMMAND;
        use crate::plugins::hud::stall::owner::STALL_COMMAND;
        use crate::plugins::hud::target_menu::TRADE_COMMAND;
        use crate::plugins::net::friend::FRIEND_COMMAND;
        use crate::plugins::net::guild::GUILD_COMMAND;
        use crate::plugins::net::party::PARTY_COMMAND;
        use crate::plugins::player::sit::SIT_COMMAND;

        assert_eq!(WHISPER_COMMANDS.len(), 4);
        assert_eq!(REPLY_COMMANDS, ["/Reply", "/r", "/re", "/R"]);
        let owned = [
            FRIEND_COMMAND,
            TRADE_COMMAND,
            PARTY_COMMAND,
            GUILD_COMMAND,
            BLOCK_COMMAND,
            SIT_COMMAND,
            STALL_COMMAND,
        ];
        let mut all: Vec<&str> = WHISPER_COMMANDS
            .iter()
            .chain(REPLY_COMMANDS.iter())
            .chain(owned.iter().flat_map(|command| command.words))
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

    /// What is typed reaches whoever carries it out: for the player of that
    /// name, not for a monster that has it too, and for nobody else. A name
    /// nobody has and a word no feature added are told; a missing name is
    /// nothing to send. Every word the game adds is added here, so two that
    /// clash fail this test, not the player's start.
    #[test]
    fn a_typed_command_is_carried_out() {
        use packets::agent::chat::WhisperBlockAction;

        use crate::core::chat::ChatAppExt;
        use crate::plugins::gm::GM_COMMAND;
        use crate::plugins::hud::chat::blocked::{self, BlockList, BlockOrder};
        use crate::plugins::hud::cos_command::{self, CosOrder};
        use crate::plugins::hud::stall::owner::{self, OpenStallCommand};
        use crate::plugins::hud::target_menu::{self, TargetAction, TargetMenuAction};
        use crate::plugins::net::entities::{DisplayName, NetworkId, RemoteEntity};
        use crate::plugins::net::friend;
        use crate::plugins::net::guild::{self, GuildAction};
        use crate::plugins::net::party::{self, PartyAction, PartyRoster};
        use crate::plugins::player::sit;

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
            .init_resource::<GuildRoster>()
            .init_resource::<AcademyRoster>()
            .init_resource::<NetworkEntities>()
            .add_message::<PartyAction>()
            .add_message::<GuildAction>()
            .add_message::<TargetMenuAction>()
            .add_message::<OpenStallCommand>()
            .add_message::<BlockOrder>()
            .add_message::<CosOrder>()
            .add_chat_command(target_menu::TRADE_COMMAND)
            .add_chat_command(party::PARTY_COMMAND)
            .add_chat_command(guild::GUILD_COMMAND)
            .add_chat_command(blocked::BLOCK_COMMAND)
            .add_chat_command(cos_command::PET_COMMAND)
            .add_chat_command(owner::STALL_COMMAND)
            .add_chat_command(friend::FRIEND_COMMAND)
            .add_chat_command(sit::SIT_COMMAND)
            .add_chat_command(GM_COMMAND)
            .add_systems(
                Update,
                (
                    handle_chat_enter,
                    (
                        target_menu::trade_by_chat,
                        party::party_by_chat,
                        guild::guild_by_chat,
                        blocked::block_by_chat,
                        cos_command::pet_by_chat,
                        owner::stall_by_chat,
                        friend::befriend_by_chat,
                        sit::sit_by_chat,
                    ),
                )
                    .chain(),
            );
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
        let told = |app: &App| app.world().resource::<SystemMessageLog>().pushed();

        enter(&mut app, "/trade Ann");
        let trades = drained::<TargetMenuAction>(&mut app);
        let trades: Vec<_> = trades.iter().map(|ask| (ask.target, ask.action)).collect();
        assert_eq!(trades, [(player, TargetAction::Exchange)]);
        enter(&mut app, "/party Ann");
        assert_eq!(drained::<PartyAction>(&mut app), [PartyAction::Invite(7)]);
        enter(&mut app, "/party");
        enter(&mut app, "/LeaveTheParty now");
        assert_eq!(drained::<PartyAction>(&mut app), [PartyAction::Leave]);
        enter(&mut app, "/guild Ann");
        assert_eq!(drained::<GuildAction>(&mut app), [GuildAction::Invite(7)]);
        enter(&mut app, "/ban Ann please");
        enter(&mut app, "/ban");
        let ban = BlockOrder {
            list: BlockList::Chat,
            action: WhisperBlockAction::Block,
            name: "Ann".into(),
        };
        assert_eq!(drained::<BlockOrder>(&mut app), [ban]);
        enter(&mut app, "/follow");
        assert_eq!(drained::<CosOrder>(&mut app), [CosOrder::Follow]);
        enter(&mut app, "/Stall Cheap potions");
        enter(&mut app, "/Stall");
        let titles: Vec<_> = drained::<OpenStallCommand>(&mut app);
        let titles: Vec<_> = titles.into_iter().map(|open| open.title).collect();
        assert_eq!(titles, [Some("Cheap potions".to_string()), None]);
        assert_eq!(told(&app), 0);

        enter(&mut app, "/guild Bob");
        assert!(drained::<GuildAction>(&mut app).is_empty());
        enter(&mut app, "/BanishFromParty Bob");
        assert!(drained::<PartyAction>(&mut app).is_empty());
        assert_eq!(told(&app), 2);

        drained::<ChatCommandUsed>(&mut app);
        enter(&mut app, "/MoveToUser Ann");
        let used = drained::<ChatCommandUsed>(&mut app);
        let used: Vec<_> = used.iter().map(|c| (c.word, c.args.clone())).collect();
        assert_eq!(used, [("/movetouser", vec!["Ann".to_string()])]);
        enter(&mut app, "/nod");
        assert!(drained::<ChatCommandUsed>(&mut app).is_empty());
        assert_eq!(told(&app), 3);

        enter(&mut app, "/friend Alice");
        enter(&mut app, "/SitDown");
        let sent = queued::<AgentConnection>(app.world_mut());
        let opcodes: Vec<_> = sent.iter().map(|(opcode, _)| *opcode).collect();
        assert_eq!(opcodes, [0x7302, 0x704F]);
    }
}
