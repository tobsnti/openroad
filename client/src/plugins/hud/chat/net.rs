//! Chat packet consumers: 0x3026 lines into the history, 0xB025 acks moving
//! pending own-messages in, 0x302D restrictions, 0xB30D blocked whispers. Whoever
//! is on this computer's block list is not heard at all ([`Unheard`]).
//!
//! The history holds what people say. What the game says about it, a refused
//! line or a blocked name, is a system message, as in the original
//! [F OpenVSRO, e404152d5].
//!
//! Sender resolution: proximity channels (All/AllGM/NPC) only carry a unique
//! id — resolved through [`NetworkEntities`] to the spawned entity's
//! [`DisplayName`]. Whoever is not in sight goes by `???` [F OpenVSRO, e404152d5:
//! CNetProcessIn::OnChatMessage].
//! Own echoes are dropped here — on **every** channel — because own messages
//! enter the history via the 0xB025 ack path (`ChatState::pending`). The two
//! halves need two different joins: the proximity channels give a `u32` sender
//! id to compare against the local `NetworkId`, while party/guild/union/…
//! give only a name, so those compare against the local `DisplayName`, and in
//! a party and at a stall against the alias, if the player goes by one.

use std::collections::HashSet;

use bevy::prelude::*;

use packets::agent::chat::{
    ChatResponse, ChatRestriction, ChatUpdate, WhisperBlockAction, WhisperBlockResponse,
};

use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::net::character_info::ShownName;
use crate::plugins::net::entities::{DisplayName, NetworkEntities, NetworkId, RemoteEntity};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

use super::blocked::{Unheard, WhisperBlocks};
use super::model::{ChatHistory, ChatLine, ChatLineKind, ChatState};

/// What an NPC says: the server sends the key of a text that the player's own files have
/// [F OpenVSRO, e404152d5: CNetProcessIn::OnChatMessage].
pub fn npc_speech<'a>(key: &'a str, tables: &'a Tables) -> &'a str {
    tables.speech_text.get(key).unwrap_or(key)
}

/// Apply 0x3026: append incoming chat lines to the shared history.
#[allow(clippy::too_many_arguments)]
pub fn on_chat_update(
    mut reader: MessageReader<ChatUpdate>,
    (entities, tables): (Res<NetworkEntities>, Res<Tables>),
    (names, kinds): (Query<&DisplayName>, Query<&RemoteEntity>),
    player: Query<(&NetworkId, Option<&DisplayName>), With<Player>>,
    shown_name: ShownName,
    unheard: Unheard,
    mut history: ResMut<ChatHistory>,
    mut state: ResMut<ChatState>,
    mut toasts: MessageWriter<ShowToast>,
    mut unshown: Local<HashSet<u8>>,
) {
    for msg in reader.read() {
        // raw-variant log to diagnose server-side channel quirks (e.g. local
        // chat coming back as another chat type)
        debug!("chat: update {:?}", msg);
        if unheard.says(msg) {
            continue;
        }
        let own = player.single().ok();
        let own_id = own.map(|(id, _)| id.0);
        let own_name = own.and_then(|(_, name)| name).map(|name| name.0.as_str());
        let resolve = |id: u32| -> String {
            entities
                .get(id)
                .and_then(|entity| names.get(entity).ok())
                .map_or("???", |name| name.0.as_str())
                .to_string()
        };

        // The named channels are the other half of the own-echo rule the
        // proximity arm below applies. They carry a sender *name* and no id, so
        // the join is the local player's `DisplayName` — the same name join the
        // quick-party board and the map markers already use. Without this the
        // sender saw their own line twice (once from the ack, once from the
        // server's echo) while everyone else saw it once.
        if let Some(sender) = named_sender(msg) {
            let own_name = match msg {
                ChatUpdate::Party { .. } | ChatUpdate::Stall { .. } => shown_name.get(),
                _ => own_name,
            };
            if own_name == Some(sender) {
                continue;
            }
        }

        let line = match msg {
            ChatUpdate::All { sender_id, message } | ChatUpdate::AllGm { sender_id, message } => {
                // own proximity messages come back through the 0xB025 ack
                if Some(*sender_id) == own_id {
                    continue;
                }
                let kind = match msg {
                    ChatUpdate::AllGm { .. } => ChatLineKind::AllGm,
                    _ => ChatLineKind::All,
                };
                ChatLine {
                    kind,
                    sender: Some(resolve(*sender_id)),
                    text: message.clone(),
                }
            }
            ChatUpdate::Npc { sender_id, message } => {
                // What a quest has a player say is a line like any other
                // [F OpenVSRO, e404152d5: CNetProcessIn::OnChatMessage].
                let speaker = entities.get(*sender_id);
                let kind = speaker.and_then(|speaker| kinds.get(speaker).ok());
                let is_player = own_id == Some(*sender_id) || kind == Some(&RemoteEntity::Player);
                ChatLine {
                    kind: if is_player {
                        ChatLineKind::All
                    } else {
                        ChatLineKind::Npc
                    },
                    sender: Some(resolve(*sender_id)),
                    text: npc_speech(message, &tables).to_owned(),
                }
            }
            ChatUpdate::Notice { message } => {
                // Chat type 7 is the server's global notice, the one push that
                // has no sender and belongs on screen rather than only in the
                // log — so it also feeds `GDR_NOTICE`. The binding is [S]: all
                // three CIFNotify blocks carry `Text=""` and nothing in the
                // data names their strings (`docs/re/ui/notify-toast-widgets.md`
                // §3.4). It stays in the chat history either way.
                toasts.write(ShowToast::new(ToastKind::Notice, message.clone()));
                ChatLine {
                    kind: ChatLineKind::Notice,
                    sender: None,
                    text: message.clone(),
                }
            }
            ChatUpdate::Pm { sender, message } => {
                // `/Reply` (textuisystem L672-675) answers the newest whisper,
                // so the incoming-whisper path is where that target is
                // recorded — the vocabulary parser has no other source for it.
                state.last_whisper_from = Some(sender.clone());
                ChatLine {
                    kind: ChatLineKind::WhisperFrom,
                    sender: Some(sender.clone()),
                    text: message.clone(),
                }
            }
            ChatUpdate::Party { sender, message } => named(ChatLineKind::Party, sender, message),
            ChatUpdate::Guild { sender, message } => named(ChatLineKind::Guild, sender, message),
            ChatUpdate::Global { sender, message } => named(ChatLineKind::Global, sender, message),
            // Only its window shows it (`stall::chat`) [F OpenVSRO, e404152d5].
            ChatUpdate::Stall { .. } => continue,
            ChatUpdate::Union { sender, message } => named(ChatLineKind::Union, sender, message),
            ChatUpdate::Academy { sender, message } => {
                named(ChatLineKind::Academy, sender, message)
            }
            ChatUpdate::Other { kind, .. } => {
                // Read whole, but which channel this type is, is [U], so it is
                // not shown: the first of each type warns, repeats go to
                // debug, neither with the text.
                if unshown.insert(*kind) {
                    warn!("chat: 0x3026 type {kind} has no channel here, not shown; repeats log at debug");
                } else {
                    debug!("chat: 0x3026 type {kind} not shown");
                }
                continue;
            }
        };
        history.push(line);
    }
}

/// The sender name of a channel that carries one, or `None` for the channels
/// keyed by id (proximity), addressed to us (whisper), or sent by nobody
/// (notice).
///
/// Whispers are deliberately absent: an incoming whisper's `sender` is the
/// *other* party, never us, and our own outgoing whisper is a `WhisperTo` line
/// the ack already parks. A call to everybody is absent too: it goes out with an
/// item, so no 0xB025 brings the own line, and the server's echo is the only one
/// [F OpenVSRO, e404152d5: CNetProcessIn::OnChatMessage].
fn named_sender(msg: &ChatUpdate) -> Option<&str> {
    match msg {
        ChatUpdate::Party { sender, .. }
        | ChatUpdate::Guild { sender, .. }
        | ChatUpdate::Stall { sender, .. }
        | ChatUpdate::Union { sender, .. }
        | ChatUpdate::Academy { sender, .. } => Some(sender.as_str()),
        _ => None,
    }
}

fn named(kind: ChatLineKind, sender: &str, message: &str) -> ChatLine {
    ChatLine {
        kind,
        sender: Some(sender.to_string()),
        text: message.to_string(),
    }
}

/// Apply 0xB025: success moves the pending own-line into the history, a refusal
/// is a system message that says why.
pub fn on_chat_response(
    mut reader: MessageReader<ChatResponse>,
    tables: Res<Tables>,
    mut state: ResMut<ChatState>,
    mut history: ResMut<ChatHistory>,
    mut log: ResMut<SystemMessageLog>,
) {
    let ui_strings = &tables.ui_strings;
    for msg in reader.read() {
        let pending = state.pending.remove(&msg.chat_index);
        if msg.result == 1 {
            if let Some(line) = pending {
                history.push(line);
            }
            continue;
        }
        let code = msg.error.unwrap_or(0);
        let Some((key, fallback)) = refusal(code) else {
            warn!(
                "chat: send rejected (type {:#04x} index {} error {code:#06x})",
                msg.chat_type, msg.chat_index,
            );
            continue;
        };
        let receiver = pending.and_then(|line| line.sender).unwrap_or_default();
        log.tell(ui_strings.get_or(key, fallback).replace("%s", &receiver));
    }
}

/// The textuisystem key and the English text (L1419, L1727-1731) for a refused
/// line, by the code of 0xB025 [F OpenVSRO, e404152d5]. The `%s` is the
/// receiver of a whisper. The original has none for the other codes, such as
/// 0x2007 for a whisper without a text. Its text for 0x200D, said during a
/// restriction, is left out: this client sends nothing then
/// ([`on_chat_restriction`]).
fn refusal(code: u16) -> Option<(&'static str, &'static str)> {
    Some(match code {
        3 => ("UIIT_CHATERR_CANT_FIND_TARGET", "Cannot find [%s]."),
        0x2006 => ("UIIT_CHATERR_YOU_ARE_SQUELCHED", "[%s] takes no whispers."),
        0x2008 => ("UIIT_CHATERR_INVALID_COMMAND", "Invalid chat command."),
        0x200A => ("UIIT_CHATERR_NOT_A_PARTY_MEMBER", "You are in no party."),
        0x200B | 0x200C => (
            "UIIT_CHATERR_ALLIANCE_PERMISSION_DENIED",
            "That guild is not your ally, so there is no Ally Chat.",
        ),
        0x200E => (
            "UIIT_MSG_GUILD_UNION_CHAT_LIMIT",
            "You don't have the right to use the union chat.",
        ),
        _ => return None,
    })
}

/// Apply 0x302D: block sending until it lapses. The readout beside the window
/// counts the seconds down, and nothing else tells of it, as in the original
/// [F OpenVSRO, e404152d5].
pub fn on_chat_restriction(
    mut reader: MessageReader<ChatRestriction>,
    time: Res<Time>,
    mut state: ResMut<ChatState>,
) {
    for msg in reader.read() {
        state.restricted_until = Some(time.elapsed_secs_f64() + msg.seconds as f64);
    }
}

/// Apply 0xB30D: a system message says whose whispers are blocked now, or why
/// nothing came of it.
pub fn on_whisper_block_response(
    mut reader: MessageReader<WhisperBlockResponse>,
    tables: Res<Tables>,
    mut blocks: ResMut<WhisperBlocks>,
    mut log: ResMut<SystemMessageLog>,
) {
    let ui_strings = &tables.ui_strings;
    for msg in reader.read() {
        if let Some(name) = &msg.name {
            blocks.change(msg.action, name);
        }
        let Some((key, fallback)) = block_result(msg) else {
            warn!("chat: 0xB30D result {} has no text", msg.result);
            continue;
        };
        let name = msg.name.as_deref().unwrap_or_default();
        log.tell(ui_strings.get_or(key, fallback).replace("%s", name));
    }
}

/// The textuisystem key and the English text (L2724, L2934, L3121, L4281-4282)
/// for a result of 0xB30D [F OpenVSRO, e404152d5]. The `%s` is the name. The
/// original has none for 4, which is every other reason.
fn block_result(msg: &WhisperBlockResponse) -> Option<(&'static str, &'static str)> {
    Some(match (msg.result, msg.action) {
        (0, WhisperBlockAction::Block) => {
            ("UIIT_MSG_CHAT_WHISPER_BLOCK", "Blocked whisper from [%s].")
        }
        (0, WhisperBlockAction::Unblock) => (
            "UIIT_MSG_CHAT_WHISPER_ADMISSION",
            "You get whispers from [%s] again.",
        ),
        (1, _) => (
            "UIIT_MSG_COSPETERR_PETNAME_SUMENESS",
            "Name already exists.",
        ),
        (2, _) => ("UIIT_MSG_ALIAS_ACTION_ERR_NOTALLOW", "User does not exist."),
        (3, _) => (
            "UIIT_STT_BLOCKMAN_DELETE_LISTFULL",
            "Your block list is full.",
        ),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::foes::WornSuit;
    use crate::plugins::net::character_info::CharacterInfo;
    use crate::plugins::settings::options::GameOptions;
    use crate::plugins::textdata::ClientSpeechText;
    use packets::agent::character_data::JobInfo;
    use packets::agent::job::Job;

    fn chat_app() -> App {
        let mut app = App::new();
        app.init_resource::<NetworkEntities>()
            .init_resource::<Tables>()
            .init_resource::<GameOptions>()
            .init_resource::<ChatHistory>()
            .init_resource::<ChatState>()
            .add_message::<ChatUpdate>()
            .add_message::<ShowToast>()
            .add_systems(Update, on_chat_update);
        app
    }

    fn told(app: &App) -> Vec<&str> {
        let log = app.world().resource::<SystemMessageLog>();
        log.iter().map(|line| line.text.as_str()).collect()
    }

    /// The set the own-echo filter has to cover: the channels whose sender the
    /// server gives us as a name, and whose own line comes with the 0xB025.
    #[test]
    fn only_the_channels_with_a_name_have_a_named_sender() {
        for msg in [
            ChatUpdate::Party {
                sender: "Ahri".into(),
                message: "hi".into(),
            },
            ChatUpdate::Guild {
                sender: "Ahri".into(),
                message: "hi".into(),
            },
            ChatUpdate::Union {
                sender: "Ahri".into(),
                message: "hi".into(),
            },
            ChatUpdate::Academy {
                sender: "Ahri".into(),
                message: "hi".into(),
            },
            ChatUpdate::Stall {
                sender: "Ahri".into(),
                message: "hi".into(),
            },
        ] {
            assert_eq!(named_sender(&msg), Some("Ahri"), "{msg:?} carries a name");
        }

        // the proximity channels are keyed by id, a whisper's sender is the
        // *other* party — filtering on it would eat incoming whispers — and
        // the own call to everybody is seen by this line alone
        for msg in [
            ChatUpdate::Global {
                sender: "Ahri".into(),
                message: "hi".into(),
            },
            ChatUpdate::All {
                sender_id: 1,
                message: "hi".into(),
            },
            ChatUpdate::Npc {
                sender_id: 1,
                message: "hi".into(),
            },
            ChatUpdate::Pm {
                sender: "Ahri".into(),
                message: "hi".into(),
            },
            ChatUpdate::Notice {
                message: "hi".into(),
            },
        ] {
            assert_eq!(named_sender(&msg), None, "{msg:?} has no name to filter on");
        }
    }

    /// A line of somebody the client has not met yet had their unique id for a name, and
    /// that of an NPC had it behind the name.
    #[test]
    fn a_speaker_out_of_sight_has_no_name() {
        let mut app = chat_app();
        app.world_mut().spawn((
            NetworkId(7),
            Name::new("Pingwu 7"),
            DisplayName("Pingwu".into()),
        ));

        for sender_id in [7, 21616] {
            app.world_mut().write_message(ChatUpdate::All {
                sender_id,
                message: "Got elixirs?".into(),
            });
        }
        app.update();

        let history = app.world().resource::<ChatHistory>();
        let senders: Vec<_> = history.iter().map(|line| line.sender.as_deref()).collect();
        assert_eq!(senders, [Some("Pingwu"), Some("???")]);
    }

    /// An NPC says the text of a key. A quest has a player say one too, and that is a line
    /// like any other.
    #[test]
    fn an_npc_says_a_text_by_its_key() {
        let mut app = chat_app();
        app.insert_resource(Tables {
            speech_text: ClientSpeechText::from_rows(&[("SN_TALK_HELP", "Help me!")]),
            ..default()
        });
        let world = app.world_mut();
        world.spawn((NetworkId(7), RemoteEntity::Npc, DisplayName("So-Ok".into())));
        world.spawn((
            NetworkId(8),
            RemoteEntity::Player,
            DisplayName("Devi".into()),
        ));
        world.spawn((Player, NetworkId(42), DisplayName("Ahri".into())));

        for sender_id in [7, 8, 42] {
            world.write_message(ChatUpdate::Npc {
                sender_id,
                message: "SN_TALK_HELP".into(),
            });
        }
        app.update();

        let history = app.world().resource::<ChatHistory>();
        let heard: Vec<_> = history
            .iter()
            .map(|line| (line.kind, line.sender.as_deref(), line.text.as_str()))
            .collect();
        let expected = [
            (ChatLineKind::Npc, Some("So-Ok"), "Help me!"),
            (ChatLineKind::All, Some("Devi"), "Help me!"),
            (ChatLineKind::All, Some("Ahri"), "Help me!"),
        ];
        assert_eq!(heard, expected);
    }

    /// The defect: the sender saw their own party line twice — once from the
    /// 0xB025 ack that parks it, once from the server's own echo — while
    /// everybody else saw it once. The pair of assertions is what proves the
    /// fix drops one and not both.
    #[test]
    fn our_own_named_line_is_dropped_and_everyone_elses_is_kept() {
        use crate::plugins::hud::chat::model::ChatLineKind;

        let mut app = chat_app();
        app.world_mut()
            .spawn((Player, NetworkId(42), DisplayName("Ahri".into())));

        app.world_mut().write_message(ChatUpdate::Party {
            sender: "Ahri".into(),
            message: "hi there".into(),
        });
        app.world_mut().write_message(ChatUpdate::Party {
            sender: "priavte".into(),
            message: "hi".into(),
        });
        app.update();

        let history = app.world().resource::<ChatHistory>();
        let party: Vec<&ChatLine> = history
            .iter()
            .filter(|line| line.kind == ChatLineKind::Party)
            .collect();
        assert_eq!(party.len(), 1, "our own echo survived");
        assert_eq!(party[0].sender.as_deref(), Some("priavte"));
    }

    /// In the suit of a job the party hears the player under his alias, and his guild under his
    /// name: there an alias is the name of somebody else.
    #[test]
    fn our_own_line_goes_by_the_alias_only_in_the_party() {
        let job = JobInfo {
            job_name: "Fox".into(),
            job_type: 1,
            job_level: 1,
            job_exp: 0,
            job_contribution: 0,
            job_reward: 0,
        };
        let info = CharacterInfo {
            job: Some(job),
            ..default()
        };
        let mut app = chat_app();
        let own = (Player, NetworkId(42), DisplayName("Ahri".into()));
        app.world_mut().spawn((own, info, WornSuit(Job::Trader)));
        for sender in ["Fox", "Ahri"] {
            let message = String::from("hi");
            let sender = String::from(sender);
            app.world_mut().write_message(ChatUpdate::Party {
                sender: sender.clone(),
                message: message.clone(),
            });
            app.world_mut()
                .write_message(ChatUpdate::Guild { sender, message });
        }
        app.update();
        let history = app.world().resource::<ChatHistory>();
        let heard: Vec<_> = history
            .iter()
            .map(|line| (line.kind, line.sender.as_deref()))
            .collect();
        let expected = [
            (ChatLineKind::Guild, Some("Fox")),
            (ChatLineKind::Party, Some("Ahri")),
        ];
        assert_eq!(heard, expected);
    }

    /// Of a blocked player there is only what the whole world hears, and `/r` does not
    /// answer its whisper.
    #[test]
    fn a_blocked_player_is_not_heard() {
        let mut app = chat_app();
        app.insert_resource(GameOptions {
            blocked_names: vec!["Devi".into()],
            ..default()
        });
        let world = app.world_mut();
        world.spawn((NetworkId(7), DisplayName("Devi".into())));
        world.spawn((NetworkId(8), DisplayName("Pingwu".into())));

        for sender_id in [7, 8] {
            world.write_message(ChatUpdate::All {
                sender_id,
                message: "Got elixirs?".into(),
            });
        }
        let channels: [fn(String, String) -> ChatUpdate; 6] = [
            |sender, message| ChatUpdate::Pm { sender, message },
            |sender, message| ChatUpdate::Party { sender, message },
            |sender, message| ChatUpdate::Guild { sender, message },
            |sender, message| ChatUpdate::Union { sender, message },
            |sender, message| ChatUpdate::Academy { sender, message },
            |sender, message| ChatUpdate::Global { sender, message },
        ];
        for channel in channels {
            world.write_message(channel("Devi".into(), "Got elixirs?".into()));
        }
        app.update();

        let history = app.world().resource::<ChatHistory>();
        let heard: Vec<_> = history
            .iter()
            .map(|line| (line.kind, line.sender.as_deref()))
            .collect();
        let expected = [
            (ChatLineKind::All, Some("Pingwu")),
            (ChatLineKind::Global, Some("Devi")),
        ];
        assert_eq!(heard, expected);
        assert_eq!(app.world().resource::<ChatState>().last_whisper_from, None);
    }

    /// A whisper to somebody who is not in the game says so, and the line the
    /// speaker typed does not show as if it had been heard.
    #[test]
    fn a_whisper_that_finds_nobody_says_so() {
        let mut app = App::new();
        app.init_resource::<crate::plugins::textdata::Tables>()
            .init_resource::<ChatHistory>()
            .init_resource::<SystemMessageLog>()
            .init_resource::<ChatState>()
            .add_message::<ChatResponse>()
            .add_systems(Update, on_chat_response);
        let line = ChatLine {
            kind: ChatLineKind::WhisperTo,
            sender: Some("Devi".into()),
            text: "hi".into(),
        };
        let mut state = app.world_mut().resource_mut::<ChatState>();
        state.pending.insert(6, line);
        app.world_mut().write_message(ChatResponse {
            result: 2,
            error: Some(3),
            chat_type: 2,
            chat_index: 6,
        });
        app.update();

        assert_eq!(told(&app), ["Cannot find [Devi]."]);
        assert_eq!(app.world().resource::<ChatHistory>().iter().count(), 0);
    }

    #[test]
    fn the_player_reads_whose_whispers_are_blocked() {
        use WhisperBlockAction::{Block, Unblock};

        let mut app = App::new();
        app.init_resource::<crate::plugins::textdata::Tables>()
            .init_resource::<SystemMessageLog>()
            .insert_resource(WhisperBlocks(vec!["Ahri".into()]))
            .add_message::<WhisperBlockResponse>()
            .add_systems(Update, on_whisper_block_response);
        let answers = [
            (Block, 0, Some("Devi")),
            (Unblock, 0, Some("Ahri")),
            (Block, 1, None),
            (Unblock, 2, None),
            (Block, 3, None),
            (Block, 4, None),
        ];
        for (action, result, name) in answers {
            app.world_mut().write_message(WhisperBlockResponse {
                action,
                result,
                name: name.map(str::to_string),
            });
        }
        app.update();

        let read = [
            "Blocked whisper from [Devi].",
            "You get whispers from [Ahri] again.",
            "Name already exists.",
            "User does not exist.",
            "Your block list is full.",
        ];
        assert_eq!(told(&app), read);
        assert_eq!(app.world().resource::<WhisperBlocks>().0, ["Devi"]);
    }
}
