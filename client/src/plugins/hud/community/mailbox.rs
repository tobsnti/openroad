//! The player's letters, as the server lists them, and its answers about them.
//!
//! A letter has no number of its own on the wire: reading and deleting name its
//! place in the server's list, which is oldest first. So [`Letters::list`] keeps
//! that order, and only [`Letters::shown`] sorts.
//!
//! **Three stated deviations (ADR 0009).** The original asks for the list once and
//! puts a letter that 0x3B07 brings behind it. Here such a letter only makes the
//! list out of date, and the page asks again: whether an answer on its way has
//! the letter already cannot be told. The system messages tell of the letters that
//! wait at the login. The original does so in a notice over the world, which here
//! could run out behind the loading screen. And they name everybody whom a letter
//! to many did not reach, about which the original says nothing.

use bevy::prelude::*;

use packets::agent::friend::FriendUpdate;
use packets::agent::letter::{
    LetterDeleteResponse, LetterEntry, LetterFailure, LetterGroupResponse, LetterListRequest,
    LetterListResponse, LetterReadResponse, LetterSendResponse,
};

use crate::net::out::NetOut;
use crate::plugins::error_text::{Refusal, LETTER_BOX_FULL};
use crate::plugins::hud::community::letter_sub::{LetterSubRoot, SendPause};
use crate::plugins::hud::community::model::{CommunityPage, CommunityState, LetterSubWindow};
use crate::plugins::hud::system_message::model::{format_template, SystemMessageLog};
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::textdata::{ClientUiStrings, Tables};

/// The player's letters and how the page shows them.
#[derive(Resource, Default)]
pub struct Letters {
    /// In the server's order, oldest first: a letter's place here is its `index`
    /// on the wire.
    pub list: Vec<LetterEntry>,
    /// `list` is what the server has.
    pub loaded: bool,
    /// One came while the page did not show, and it has not since.
    pub unseen: bool,
    by_sender: bool,
    oldest_first: bool,
}

impl Letters {
    /// A press on the head of a column. The one over the times turns their order
    /// round, also when the letters are sorted by sender [F OpenVSRO, e404152d5].
    pub fn sort(&mut self, by_sender: bool) {
        self.by_sender = by_sender;
        if !by_sender {
            self.oldest_first = !self.oldest_first;
        }
    }

    /// The letters with their places, in the order the page shows them.
    pub fn shown(&self) -> Vec<(&LetterEntry, u8)> {
        let mut rows: Vec<_> = self.list.iter().zip(0u8..).collect();
        if self.by_sender {
            rows.sort_by_key(|(letter, _)| &letter.sender);
        } else if !self.oldest_first {
            rows.reverse();
        }
        rows
    }
}

/// The place of the letter the player last clicked. It is not in [`Letters`]
/// because the page makes its rows anew when those change, and a row has to
/// outlast the first press of a double click.
#[derive(Resource, Default)]
pub struct PickedLetter(pub Option<u8>);

/// Ask for the list while the page shows and does not have it. The server does
/// not answer a dead player, who gets the list by opening the page again.
pub fn ask_for_letters(state: Res<CommunityState>, letters: Res<Letters>, out: NetOut) {
    let changed = state.is_changed() || letters.is_changed();
    if changed && !letters.loaded && state.shows(CommunityPage::Letter) {
        out.send(LetterListRequest);
    }
}

/// Apply 0xB30B. The picked letter keeps its place: others only come in behind it,
/// and [`on_letter_deleted`] sees to those that go.
pub fn on_letter_list(mut reader: MessageReader<LetterListResponse>, mut letters: ResMut<Letters>) {
    for msg in reader.read() {
        match msg {
            LetterListResponse::Letters { letters: list } => {
                letters.list.clone_from(list);
                letters.loaded = true;
            }
            LetterListResponse::Refused { code } => warn!("letters: 0xB30B refuses, {code:#06x}"),
        }
    }
}

/// Apply the two kinds of 0x3B07 that are about letters: one has come, or some
/// wait unread at the login.
pub fn on_letter_news(
    mut reader: MessageReader<FriendUpdate>,
    state: Res<CommunityState>,
    tables: Res<Tables>,
    mut letters: ResMut<Letters>,
    mut log: ResMut<SystemMessageLog>,
) {
    let ui_strings = &tables.ui_strings;
    for msg in reader.read() {
        match msg {
            FriendUpdate::Letter { .. } => {
                letters.loaded = false;
                letters.unseen = !state.shows(CommunityPage::Letter);
            }
            FriendUpdate::UnreadLetters { .. } => {
                let key = "UIIT_MSG_LETTERERR_UNKNOWNLETTER";
                log.tell(ui_strings.get_or(key, "You have a new message."));
            }
            _ => {}
        }
    }
}

/// Apply 0xB308: the letter counts as read from now on, and its window opens —
/// unless the player has closed the page by then, picked another letter, or is
/// writing one.
pub fn on_letter_read(
    mut reader: MessageReader<LetterReadResponse>,
    picked: Res<PickedLetter>,
    mut letters: ResMut<Letters>,
    mut state: ResMut<CommunityState>,
) {
    for msg in reader.read() {
        let (index, text) = match msg {
            LetterReadResponse::Text { index, text } => (*index, text),
            LetterReadResponse::Refused { code } => {
                warn!("letters: 0xB308 refuses, {code:#06x}");
                continue;
            }
        };
        let Some(letter) = letters.list.get_mut(usize::from(index)) else {
            continue;
        };
        letter.is_read = true;
        let writes = matches!(state.letter_sub, LetterSubWindow::Write { .. });
        let waits = state.shows(CommunityPage::Letter) && picked.0 == Some(index);
        if waits && !writes {
            state.letter_sub = LetterSubWindow::Read {
                sender: letter.sender.clone(),
                text: text.clone(),
            };
        }
    }
}

/// Apply 0xB30A: the letters behind the deleted one move up, so what was picked
/// is no longer sure to be where it was.
pub fn on_letter_deleted(
    mut reader: MessageReader<LetterDeleteResponse>,
    mut letters: ResMut<Letters>,
    mut picked: ResMut<PickedLetter>,
) {
    for msg in reader.read() {
        match msg {
            LetterDeleteResponse::Deleted { index } => {
                let place = usize::from(*index);
                if place < letters.list.len() {
                    letters.list.remove(place);
                }
                picked.0 = None;
            }
            LetterDeleteResponse::Refused { code } => {
                warn!("letters: 0xB30A refuses, {code:#06x}");
            }
        }
    }
}

/// Apply 0xB309: a notice says that the letter is sent, or why not.
pub fn on_letter_sent(
    mut reader: MessageReader<LetterSendResponse>,
    tables: Res<Tables>,
    mut toasts: MessageWriter<ShowToast>,
    mut refusals: MessageWriter<Refusal>,
) {
    let ui_strings = &tables.ui_strings;
    for msg in reader.read() {
        match msg {
            LetterSendResponse::Sent => {
                toasts.write(sent_notice(ui_strings));
            }
            LetterSendResponse::Refused { code } => {
                refusals.write(Refusal::Letter(*code));
            }
        }
    }
}

/// Apply 0xB30C, which answers a letter to many: the same notice when everybody
/// has it, or else a line for each one who has not. "Send" can be pressed again at
/// once, unless somebody has not got the letter [F OpenVSRO, e404152d5].
pub fn on_group_letter_sent(
    mut reader: MessageReader<LetterGroupResponse>,
    tables: Res<Tables>,
    mut log: ResMut<SystemMessageLog>,
    mut toasts: MessageWriter<ShowToast>,
    mut refusals: MessageWriter<Refusal>,
    mut pause: ResMut<SendPause>,
) {
    let ui_strings = &tables.ui_strings;
    for msg in reader.read() {
        match msg {
            LetterGroupResponse::Sent { failed } if failed.is_empty() => {
                toasts.write(sent_notice(ui_strings));
            }
            LetterGroupResponse::Sent { failed } => {
                for line in failed
                    .iter()
                    .filter_map(|one| not_delivered(one, ui_strings))
                {
                    log.tell(line);
                }
                continue;
            }
            LetterGroupResponse::Refused { code } => {
                refusals.write(Refusal::Letter(*code));
            }
        }
        *pause = default();
    }
}

/// Why one of many has not got the letter.
fn not_delivered(failure: &LetterFailure, ui_strings: &ClientUiStrings) -> Option<String> {
    let LetterFailure { receiver, code } = failure;
    if *code == LETTER_BOX_FULL {
        let key = "UIIT_MSG_LETTERERR_GUILD_FULLLETTERBOX";
        let full = "Message box of [%s]is full, so sending message has failed.";
        let full = ui_strings.get_message_or(key, full);
        return Some(format_template(&full, &[receiver.as_str()]));
    }
    let row = Refusal::Letter(*code).row()?;
    let why = ui_strings.get_message_or(row.key, row.fallback);
    Some(format!("{receiver}: {why}"))
}

fn sent_notice(ui_strings: &ClientUiStrings) -> ShowToast {
    let sent = "The note has been sent successfully.";
    let text = ui_strings.get_message_or("UIIT_MSG_LETTER_SENDOK", sent);
    ShowToast::new(ToastKind::Warning, text)
}

/// The next character has letters of its own, and a window that starts closed.
pub fn cleanup_letters(
    mut commands: Commands,
    windows: Query<Entity, With<LetterSubRoot>>,
    mut letters: ResMut<Letters>,
    mut picked: ResMut<PickedLetter>,
    mut state: ResMut<CommunityState>,
) {
    for window in &windows {
        commands.entity(window).despawn();
    }
    *letters = Letters::default();
    *picked = PickedLetter::default();
    *state = CommunityState::default();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::community::letter::LetterRow;
    use crate::plugins::hud::community::model::Receivers;
    use crate::plugins::hud::window_smoke::hud_app;
    use packets::agent::ingame::ServerTime;

    fn letter(sender: &str) -> LetterEntry {
        LetterEntry {
            sender: sender.into(),
            char_model: 1907,
            sent: ServerTime { packed: 0 },
            is_read: false,
        }
    }

    /// The newest letter comes first until a head is pressed. Those of one sender
    /// stay as they came.
    #[test]
    fn a_press_on_a_head_sorts_the_letters() {
        let mut letters = Letters {
            list: ["Devi", "Arun", "Devi"].map(letter).into(),
            ..default()
        };
        let places = |letters: &Letters| -> Vec<u8> {
            letters.shown().iter().map(|(_, place)| *place).collect()
        };
        assert_eq!(places(&letters), [2, 1, 0]);
        letters.sort(false);
        assert_eq!(places(&letters), [0, 1, 2]);
        letters.sort(true);
        assert_eq!(places(&letters), [1, 0, 2]);
        letters.sort(false);
        assert_eq!(places(&letters), [2, 1, 0]);
    }

    #[test]
    fn the_page_asks_for_letters_it_does_not_have() {
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = App::new();
        app.init_resource::<crate::plugins::textdata::Tables>()
            .init_resource::<SystemMessageLog>()
            .insert_resource(CommunityState {
                page: CommunityPage::Letter,
                ..default()
            })
            .init_resource::<Letters>()
            .add_message::<FriendUpdate>()
            .add_systems(Update, (on_letter_news, ask_for_letters).chain());
        app.world_mut().spawn((connection, AgentConnection));

        // What one frame sends, with the page shown or not and the list as it
        // was or answered meanwhile.
        let frame = |app: &mut App, open: bool, answered: bool, news: Option<FriendUpdate>| {
            let world = app.world_mut();
            if world.resource::<CommunityState>().open != open {
                world.resource_mut::<CommunityState>().open = open;
            }
            if answered {
                world.resource_mut::<Letters>().loaded = true;
            }
            if let Some(news) = news {
                world.write_message(news);
            }
            app.update();
            let mut connections = app.world_mut().query::<&SilkroadConnection>();
            connections.single(app.world()).unwrap().queued()
        };
        let letter = || FriendUpdate::Letter {
            sender: "Devi".into(),
            char_model: 1907,
            sent: ServerTime { packed: 0 },
        };
        let request = [(0x730B, vec![])];
        assert!(frame(&mut app, false, false, None).is_empty());
        assert_eq!(frame(&mut app, true, false, None), request);
        assert!(frame(&mut app, true, false, None).is_empty(), "asked twice");
        assert!(frame(&mut app, true, true, None).is_empty());
        assert_eq!(frame(&mut app, true, false, Some(letter())), request);
        assert!(!app.world().resource::<Letters>().unseen);

        // Out of sight, the list only goes out of date.
        assert!(frame(&mut app, false, true, Some(letter())).is_empty());
        assert!(app.world().resource::<Letters>().unseen);
        assert_eq!(frame(&mut app, true, false, None), request);

        let waiting = FriendUpdate::UnreadLetters { count: 2 };
        assert!(frame(&mut app, false, true, Some(waiting)).is_empty());
        let log = app.world().resource::<SystemMessageLog>();
        let lines: Vec<_> = log.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(lines, ["You have a new message."]);
    }

    /// Through the whole HUD, so that the page and both windows are drawn.
    #[test]
    fn the_page_follows_the_answers() {
        let mut app = hud_app();
        let mut state = app.world_mut().resource_mut::<CommunityState>();
        state.open_on(CommunityPage::Letter);
        app.world_mut().write_message(LetterListResponse::Letters {
            letters: ["Devi", "Arun"].map(letter).into(),
        });
        app.update();
        app.update();
        let mut rows = app.world_mut().query::<&LetterRow>();
        assert_eq!(rows.iter(app.world()).count(), 2);

        // Both letters are read now, and the picked one opens.
        app.world_mut().resource_mut::<PickedLetter>().0 = Some(1);
        for (index, text) in [(1, "hi"), (0, "late")] {
            let text = text.into();
            app.world_mut()
                .write_message(LetterReadResponse::Text { index, text });
        }
        app.update();
        app.update();
        let read = LetterSubWindow::Read {
            sender: "Arun".into(),
            text: "hi".into(),
        };
        assert_eq!(app.world().resource::<CommunityState>().letter_sub, read);
        let mut texts = app.world_mut().query::<&Text>();
        assert!(texts.iter(app.world()).any(|text| text.0 == "hi"));
        let letters = app.world().resource::<Letters>();
        assert!(letters.list.iter().all(|letter| letter.is_read));

        // No answer takes away what the player is writing.
        let write = LetterSubWindow::Write {
            to: Receivers::One("Devi".into()),
            text: String::new(),
        };
        app.world_mut().resource_mut::<CommunityState>().letter_sub = write.clone();
        app.world_mut().write_message(LetterReadResponse::Text {
            index: 1,
            text: "hi".into(),
        });
        app.update();
        app.update();
        assert_eq!(app.world().resource::<CommunityState>().letter_sub, write);

        app.world_mut()
            .write_message(LetterDeleteResponse::Deleted { index: 0 });
        app.update();
        let letters = app.world().resource::<Letters>();
        let senders: Vec<_> = letters.list.iter().map(|letter| &letter.sender).collect();
        assert_eq!(senders, ["Arun"]);
        assert_eq!(app.world().resource::<PickedLetter>().0, None);
    }

    /// The answer to a sent letter stands over the world, and a refusal has the
    /// original's words for it.
    #[test]
    fn the_answer_to_a_letter_is_a_notice() {
        let mut app = hud_app();
        for answer in [
            LetterSendResponse::Sent,
            LetterSendResponse::Refused { code: 0x6414 },
        ] {
            app.world_mut().write_message(answer);
        }
        app.update();
        app.update();
        let mut notices = app.world_mut().resource_mut::<Messages<ShowToast>>();
        let notices: Vec<String> = notices.drain().map(|notice| notice.text).collect();
        assert_eq!(
            notices,
            [
                "The note has been sent successfully.",
                "You cannot receive a note anymore because your box is full.",
            ]
        );
    }

    /// A letter to many has the same answers, but for a line in the system
    /// messages about each one who did not get it.
    #[test]
    fn the_answer_to_a_letter_to_many_names_who_has_not_got_it() {
        let mut app = hud_app();
        let (unknown, full, refused) = (0x640D, 0x6414, 0x6410);
        let failed = [("Abel", unknown), ("Rina", full)].map(|(receiver, code)| LetterFailure {
            receiver: receiver.into(),
            code,
        });
        for answer in [
            LetterGroupResponse::Sent { failed: vec![] },
            LetterGroupResponse::Sent {
                failed: failed.into(),
            },
            LetterGroupResponse::Refused { code: refused },
        ] {
            app.world_mut().write_message(answer);
        }
        app.update();
        app.update();
        let why = |code| Refusal::Letter(code).row().unwrap().fallback;
        let mut notices = app.world_mut().resource_mut::<Messages<ShowToast>>();
        let notices: Vec<String> = notices.drain().map(|notice| notice.text).collect();
        assert_eq!(
            notices,
            ["The note has been sent successfully.", why(refused)]
        );
        let log = app.world().resource::<SystemMessageLog>();
        let lines: Vec<_> = log.iter().map(|line| line.text.clone()).collect();
        assert_eq!(
            lines,
            [
                format!("Abel: {}", why(unknown)),
                "Message box of [Rina]is full, so sending message has failed.".into(),
            ]
        );
    }
}
