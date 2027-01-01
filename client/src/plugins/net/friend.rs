//! The friends as the server lists them at every entry into the world (0x3305),
//! kept for the community window's friend page, as [`super::party`] keeps
//! 0x3065, and what changes about them in between (0x3B07).
//!
//! What the player reads of it, as in the original: a system message when a
//! friend came or went, a notice over the world when nothing came of a request
//! (0xB302). A yes opens a box there and is a line here, and a friend that is
//! gone from the list is no news in either `[F OpenVSRO, e404152d5]`.

use bevy::prelude::*;

use packets::agent::friend::{
    FriendAddRequest, FriendAddResponse, FriendEntry, FriendListInfo, FriendRemoveResponse,
    FriendUpdate, FRIEND_DECLINED, FRIEND_EXPIRED,
};

use crate::core::chat::{Case, ChatAppExt, ChatCommand, ChatCommandUsed};
use crate::net::out::NetOut;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::system_message::model::{format_template, SystemMessageLog};
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::textdata::{ClientUiStrings, Tables};

/// A row of the player's `textuisystem.txt`: its key, and the English text for
/// where no textdata is loaded.
type Row = (&'static str, &'static str);

/// The row the data has for the chat. The original's box says "accepted" under
/// both names, and one line has no room for that.
const ADDED: Row = (
    "UIIT_MSG_CHAT_FRIEND_INVITE",
    "Added [%s] to your friend list.",
);
const CAME: Row = ("UIIT_MSG_FRIEND_CONNECT", "Friend [%s]has logged on.");
const LEFT: Row = ("UIIT_MSG_FRIEND_DISCONNECT", "Friend [%s]has logged off.");

/// The commands that ask somebody by name to become a friend (0x7302),
/// textuisystem L681, L682 and L691. The original's client acts on the first two
/// `[F OpenVSRO, e404152d5]`; the third is in the data with them.
pub(crate) const FRIEND_COMMAND: ChatCommand = ChatCommand {
    words: &["/invite", "/friend", "/f"],
    case: Case::Exact,
};

/// A friend asked for in the chat. The wire takes the name, so there is nothing
/// to resolve; without one there is nothing to send.
pub(crate) fn befriend_by_chat(mut used: MessageReader<ChatCommandUsed>, out: NetOut) {
    for used in used.read().filter(|used| FRIEND_COMMAND.owns(used)) {
        let name = used.rest();
        if !name.is_empty() {
            out.send(FriendAddRequest { name });
        }
    }
}

/// The friend roster as the server last told it (0x3305, 0x3B07). Empty until
/// the first push arrives, and of a character without friends after it too.
#[derive(Resource, Default, Debug)]
pub struct FriendRoster {
    pub friends: Vec<FriendEntry>,
}

impl FriendRoster {
    /// 0x3305 is a full list, not a delta: it replaces whatever we had.
    pub fn apply_list(&mut self, list: &FriendListInfo) {
        self.friends = list.friends.clone();
    }

    /// 0x3B07 is one change. A new friend goes where 0x3305 will list it, which
    /// goes by the characters' ids.
    pub fn apply_update(&mut self, update: &FriendUpdate) {
        match update {
            FriendUpdate::Added {
                char_id,
                name,
                char_model,
            } => {
                self.friends.retain(|friend| friend.char_id != *char_id);
                let at = self.friends.partition_point(|f| f.char_id < *char_id);
                self.friends.insert(
                    at,
                    FriendEntry {
                        char_id: *char_id,
                        name: name.clone(),
                        char_model: *char_model,
                        is_offline: false,
                    },
                );
            }
            FriendUpdate::Removed { char_id } => {
                self.friends.retain(|friend| friend.char_id != *char_id);
            }
            FriendUpdate::Presence {
                char_id,
                is_offline,
            } => {
                for friend in &mut self.friends {
                    if friend.char_id == *char_id {
                        friend.is_offline = *is_offline;
                    }
                }
            }
            FriendUpdate::Letter { .. }
            | FriendUpdate::UnreadLetters { .. }
            | FriendUpdate::Other { .. } => {}
        }
    }

    pub fn find(&self, char_id: u32) -> Option<&FriendEntry> {
        self.friends.iter().find(|f| f.char_id == char_id)
    }
}

pub fn on_friend_list_info(
    mut reader: MessageReader<FriendListInfo>,
    mut roster: ResMut<FriendRoster>,
) {
    for list in reader.read() {
        // A list with someone in it is what no capture has yet.
        info!(
            "friend: 0x3305 roster push, {} entr{}",
            list.friends.len(),
            if list.friends.len() == 1 { "y" } else { "ies" }
        );
        roster.apply_list(list);
    }
}

/// 0x3B07 — keep the change, and say it if the original does.
///
/// The message log and the textdata are **HUD** resources and this is the **net**
/// layer: optional, for the reason `party::report_ack` gives.
pub fn on_friend_update(
    mut reader: MessageReader<FriendUpdate>,
    mut roster: ResMut<FriendRoster>,
    mut log: Option<ResMut<SystemMessageLog>>,
    tables: Option<Res<Tables>>,
) {
    let strings = tables.as_deref().map(|t| &t.ui_strings);
    for update in reader.read() {
        roster.apply_update(update);
        let (row, name) = match update {
            FriendUpdate::Added { name, .. } => (ADDED, name.clone()),
            FriendUpdate::Presence {
                char_id,
                is_offline,
            } => {
                let Some(friend) = roster.find(*char_id) else {
                    warn!("friend: 0x3B07 is about {char_id}, who is not on the list");
                    continue;
                };
                (if *is_offline { LEFT } else { CAME }, friend.name.clone())
            }
            FriendUpdate::Removed { .. }
            | FriendUpdate::Letter { .. }
            | FriendUpdate::UnreadLetters { .. } => continue,
            FriendUpdate::Other { kind } => {
                warn!("friend: 0x3B07 of kind {kind}, which nothing here reads");
                continue;
            }
        };
        let text = format_template(&wording(row, strings.as_deref()), &[name.as_str()]);
        report(&mut log, text);
    }
}

/// 0xB302 — nothing came of a request. When a question ends without a yes, who
/// was asked hears it too, and this names that one. There the original says that
/// "the other player" refused, to the very player who did; here it is silent,
/// and `hud::petition` closes the box.
pub fn on_friend_add_response(
    mut reader: MessageReader<FriendAddResponse>,
    vitals: Option<Res<PlayerVitals>>,
    mut toasts: Option<MessageWriter<ShowToast>>,
    tables: Option<Res<Tables>>,
) {
    let strings = tables.as_deref().map(|t| &t.ui_strings);
    for response in reader.read() {
        let own_name = vitals.as_ref().map(|vitals| &vitals.name);
        if response.asked.is_some() && response.asked.as_ref() == own_name {
            continue;
        }
        match refusal(response) {
            Some(row) => {
                let text = wording(row, strings.as_deref());
                match &mut toasts {
                    Some(toasts) => _ = toasts.write(ShowToast::new(ToastKind::Warning, text)),
                    None => info!("friend (headless): {text}"),
                }
            }
            None => warn!("friend: 0xB302 code {:#06X} has no text", response.code),
        }
    }
}

/// 0xB304 — the answer to our 0x7304. 0x3B07 has already taken a friend off the
/// list, so only a refusal is news.
pub fn on_friend_remove_response(mut reader: MessageReader<FriendRemoveResponse>) {
    for response in reader.read() {
        if let FriendRemoveResponse::Refused { code } = response {
            warn!("friend: 0xB304 refuses to take a friend off the list ({code:#06X})");
        }
    }
}

/// The original's text for a code of 0xB302, or `None` for one it has none for.
fn refusal(response: &FriendAddResponse) -> Option<Row> {
    let row = match response.code {
        0x6408 => (
            "UIIT_MSG_FRIENDERR_FULLLIST",
            "You can't add anymore friends.",
        ),
        0x6409 => (
            "UIIT_MSG_FRIENDERR_ALREADYFRIEND",
            "The other player is already on the friend list.",
        ),
        0x640D => (
            "UIIT_MSG_FRIENDERR_UNKNOWNUSER",
            "Cannot  proceed to add friend because the other player is not a subscriber or \
             disconnected to the server.",
        ),
        0x640E => (
            "UIIT_MSG_FRIEND_SYSPROGRESS",
            "You have already proposed to add friend.",
        ),
        0x640F => (
            "UIIT_MSG_FRIENDERR_TARGETLISTFULL",
            "The other player is unable to add anymore friends.",
        ),
        FRIEND_DECLINED if response.answer != Some(FRIEND_EXPIRED) => (
            "UIIT_MSG_FRIENDERR_REFUSAL",
            "The other player has refused your proposal to make friends.",
        ),
        0x640A | FRIEND_DECLINED => (
            "UIIT_MSG_FRIEND_SYSCANCEL",
            "The friend registration canceled because the other player didn't respond.",
        ),
        _ => return None,
    };
    Some(row)
}

fn wording((key, fallback): Row, strings: Option<&ClientUiStrings>) -> String {
    match strings {
        Some(strings) => strings.get_plain_or(key, fallback),
        None => fallback.to_string(),
    }
}

fn report(log: &mut Option<ResMut<SystemMessageLog>>, text: String) {
    match log {
        Some(log) => log.tell(text),
        None => info!("friend (headless): {text}"),
    }
}

/// Owns [`FriendRoster`]; part of the networking core so the roster exists
/// wherever its packets can arrive — including the headless netcheck harness,
/// which has no HUD at all.
pub struct FriendPlugin;

impl Plugin for FriendPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FriendRoster>()
            .add_chat_command(FRIEND_COMMAND)
            .add_systems(
                Update,
                (
                    befriend_by_chat,
                    on_friend_list_info,
                    on_friend_update,
                    on_friend_add_response,
                    on_friend_remove_response,
                )
                    .chain(),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use packets::agent::friend::FRIEND_REFUSED;

    /// The one shape this tree actually owns: an empty roster, the single byte
    /// `00`. It must decode and it must leave the resource empty — including
    /// when a previous push had left something in it.
    #[test]
    fn the_captured_empty_roster_leaves_the_list_empty() {
        let body = Bytes::from_static(&[0x00]);
        let list: FriendListInfo = body.try_into().unwrap();
        let mut roster = FriendRoster {
            friends: vec![entry(1, "Stale")],
        };
        roster.apply_list(&list);
        assert!(roster.friends.is_empty());
    }

    /// A push replaces, it does not merge — 0x3305 is the full list. This is
    /// the opposite of the party roster next door, which *must* merge because
    /// its records are partial; getting the two the wrong way round would
    /// blank a friend list on every push or keep a deleted friend forever.
    #[test]
    fn a_second_push_replaces_the_roster() {
        let mut roster = FriendRoster::default();
        roster.apply_list(&FriendListInfo {
            friends: vec![entry(1, "Alpha"), entry(2, "Beta")],
        });
        assert_eq!(roster.friends.len(), 2);
        roster.apply_list(&FriendListInfo {
            friends: vec![entry(3, "Gamma")],
        });
        assert_eq!(names(&roster), vec!["Gamma".to_string()]);
    }

    /// Wire order is list order: the page renders row `n` from entry `n`, so a
    /// silent reorder here would be a silent reorder on screen.
    #[test]
    fn entries_keep_their_wire_order() {
        let mut roster = FriendRoster::default();
        roster.apply_list(&FriendListInfo {
            friends: vec![entry(7, "Cho"), entry(8, "Ann"), entry(9, "Bex")],
        });
        assert_eq!(
            names(&roster),
            vec!["Cho".to_string(), "Ann".to_string(), "Bex".to_string()]
        );
    }

    /// 0x3B07 changes one entry, and a new one stands where the next 0x3305
    /// lists it: by its id.
    #[test]
    fn a_change_touches_one_friend() {
        let mut roster = FriendRoster::default();
        for (char_id, name) in [(7, "Cho"), (3, "Ann"), (5, "Bex")] {
            roster.apply_update(&FriendUpdate::Added {
                char_id,
                name: name.into(),
                char_model: 1907,
            });
        }
        assert_eq!(names(&roster), ["Ann", "Bex", "Cho"]);

        roster.apply_update(&FriendUpdate::Presence {
            char_id: 5,
            is_offline: true,
        });
        let offline: Vec<bool> = roster.friends.iter().map(|f| f.is_offline).collect();
        assert_eq!(offline, [false, true, false]);

        roster.apply_update(&FriendUpdate::Removed { char_id: 3 });
        assert_eq!(names(&roster), ["Bex", "Cho"]);
    }

    /// What the player reads of each packet, and that an update for nobody on
    /// the list, or a question this very player refused, says nothing.
    #[test]
    fn the_player_reads_what_became_of_it() {
        let ended = |answer, asked: &str| FriendAddResponse {
            result: 2,
            code: FRIEND_DECLINED,
            answer: Some(answer),
            asked: Some(asked.into()),
        };
        let mut app = app();
        app.init_resource::<SystemMessageLog>()
            .add_message::<ShowToast>()
            .insert_resource(PlayerVitals {
                name: "Me".into(),
                ..default()
            });
        let world = app.world_mut();
        world.write_message(FriendListInfo {
            friends: vec![entry(1, "Ann")],
        });
        for (char_id, is_offline) in [(1, true), (1, false), (2, false)] {
            world.write_message(FriendUpdate::Presence {
                char_id,
                is_offline,
            });
        }
        world.write_message(FriendUpdate::Added {
            char_id: 2,
            name: "Bex".into(),
            char_model: 1907,
        });
        world.write_message(FriendUpdate::Removed { char_id: 1 });
        world.write_message(ended(FRIEND_REFUSED, "Cho"));
        world.write_message(ended(FRIEND_EXPIRED, "Cho"));
        world.write_message(ended(FRIEND_REFUSED, "Me"));
        world.write_message(FriendAddResponse {
            code: 0x640A,
            answer: None,
            asked: None,
            ..ended(FRIEND_EXPIRED, "Cho")
        });
        app.update();

        let lines: Vec<String> = app
            .world()
            .resource::<SystemMessageLog>()
            .iter()
            .map(|line| line.text.clone())
            .collect();
        assert_eq!(
            lines,
            [
                "Friend [Ann]has logged off.",
                "Friend [Ann]has logged on.",
                "Added [Bex] to your friend list.",
            ]
        );
        let notices: Vec<String> = app
            .world_mut()
            .resource_mut::<Messages<ShowToast>>()
            .drain()
            .map(|toast| toast.text)
            .collect();
        let unanswered =
            "The friend registration canceled because the other player didn't respond.";
        assert_eq!(
            notices,
            [
                "The other player has refused your proposal to make friends.",
                unanswered,
                unanswered,
            ]
        );
    }

    #[test]
    fn the_friend_systems_run_without_a_hud() {
        let mut app = app();
        assert!(!app.world().contains_resource::<SystemMessageLog>());
        app.world_mut().write_message(FriendUpdate::Added {
            char_id: 2,
            name: "Bex".into(),
            char_model: 1907,
        });
        app.update();
        assert_eq!(app.world().resource::<FriendRoster>().friends.len(), 1);
    }

    fn app() -> App {
        let mut app = App::new();
        app.add_message::<FriendListInfo>()
            .add_message::<FriendUpdate>()
            .add_message::<FriendAddResponse>()
            .add_message::<FriendRemoveResponse>()
            .add_plugins(FriendPlugin);
        app
    }

    fn names(roster: &FriendRoster) -> Vec<String> {
        roster.friends.iter().map(|f| f.name.clone()).collect()
    }

    fn entry(char_id: u32, name: &str) -> FriendEntry {
        FriendEntry {
            char_id,
            name: name.to_string(),
            char_model: 1907,
            is_offline: false,
        }
    }
}
