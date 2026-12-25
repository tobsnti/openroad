//! The player's letters, as the server lists them, and its answers about them.
//!
//! A letter has no number of its own on the wire: reading and deleting name its
//! place in the server's list, which is oldest first. So [`Letters::list`] keeps
//! that order, and only [`Letters::shown`] sorts.
//!
//! **Two stated deviations (ADR 0009).** The original asks for the list once and
//! puts a letter that 0x3B07 brings behind it. Here such a letter only makes the
//! list out of date, and the page asks again: whether an answer on its way has
//! the letter already cannot be told. And for a letter that comes while the page
//! does not show, the original lights a mark of its own; here the chat says what
//! it says of the letters that wait at the login.

use bevy::prelude::*;

use packets::agent::friend::FriendUpdate;
use packets::agent::letter::{
    LetterDeleteResponse, LetterEntry, LetterListRequest, LetterListResponse, LetterReadResponse,
    LetterSendResponse,
};

use crate::net::out::NetOut;
use crate::plugins::hud::chat::model::{ChatHistory, ChatLine};
use crate::plugins::hud::community::letter_sub::LetterSubRoot;
use crate::plugins::hud::community::model::{CommunityPage, CommunityState, LetterSubWindow};
use crate::plugins::textdata::Tables;

/// The player's letters and how the page shows them.
#[derive(Resource, Default)]
pub struct Letters {
    /// In the server's order, oldest first: a letter's place here is its `index`
    /// on the wire.
    pub list: Vec<LetterEntry>,
    /// `list` is what the server has.
    pub loaded: bool,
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
    mut history: ResMut<ChatHistory>,
) {
    let ui_strings = &tables.ui_strings;
    for msg in reader.read() {
        match msg {
            FriendUpdate::Letter { .. } => letters.loaded = false,
            FriendUpdate::UnreadLetters { .. } => {}
            _ => continue,
        }
        if !state.shows(CommunityPage::Letter) {
            let key = "UIIT_MSG_LETTERERR_UNKNOWNLETTER";
            let text = ui_strings.get_or(key, "You have a new message.");
            history.push(ChatLine::system(text));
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

/// Apply 0xB309: a system line says that the letter is sent, or why not.
pub fn on_letter_sent(
    mut reader: MessageReader<LetterSendResponse>,
    tables: Res<Tables>,
    mut history: ResMut<ChatHistory>,
) {
    let ui_strings = &tables.ui_strings;
    for msg in reader.read() {
        match send_result(msg) {
            Some((key, fallback)) => {
                history.push(ChatLine::system(ui_strings.get_or(key, fallback)));
            }
            None => warn!("letters: 0xB309 has no text for {msg:?}"),
        }
    }
}

/// The textuisystem key and the English text (L2751-2768) for 0xB309
/// [F OpenVSRO, e404152d5]. The original tells the sender of a full mailbox in
/// words meant for its owner. The page itself refuses a letter without a receiver,
/// which is what the original has no text for.
fn send_result(msg: &LetterSendResponse) -> Option<(&'static str, &'static str)> {
    Some(match msg {
        LetterSendResponse::Sent => (
            "UIIT_MSG_LETTER_SENDOK",
            "The note has been sent successfully.",
        ),
        LetterSendResponse::Refused { code: 0x640D } => (
            "UIIT_MSG_MLEAVEERR_USERNOTEXIST",
            "The name of that character is not listed in the game.",
        ),
        LetterSendResponse::Refused { code: 0x6410 } => {
            ("UIIT_MSG_LETTERERR_SENDERR", "Failed to send the note")
        }
        LetterSendResponse::Refused { code: 0x6414 } => (
            "UIIT_MSG_LETTERERR_FULLLETTERBOX",
            "You cannot receive a note anymore because your box is full.",
        ),
        LetterSendResponse::Refused { .. } => return None,
    })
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
    use packets::agent::ingame::ServerTime;

    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::community::letter::LetterRow;
    use crate::plugins::hud::window_smoke::hud_app;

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
            .init_resource::<ChatHistory>()
            .init_resource::<CommunityState>()
            .init_resource::<Letters>()
            .add_message::<FriendUpdate>()
            .add_systems(Update, (on_letter_news, ask_for_letters).chain());
        app.world_mut().spawn((connection, AgentConnection));

        // What one frame sends, with the page shown or not and the list as it
        // was or answered meanwhile.
        let frame = |app: &mut App, open: bool, answered: bool, news: bool| {
            let world = app.world_mut();
            if world.resource::<CommunityState>().open != open {
                world.resource_mut::<CommunityState>().open = open;
            }
            if answered {
                world.resource_mut::<Letters>().loaded = true;
            }
            if news {
                world.write_message(FriendUpdate::Letter {
                    sender: "Devi".into(),
                    char_model: 1907,
                    sent: ServerTime { packed: 0 },
                });
            }
            app.update();
            let mut connections = app.world_mut().query::<&SilkroadConnection>();
            connections.single(app.world()).unwrap().queued()
        };
        let request = [(0x730B, vec![])];
        assert!(frame(&mut app, false, false, false).is_empty());
        assert_eq!(frame(&mut app, true, false, false), request);
        assert!(
            frame(&mut app, true, false, false).is_empty(),
            "asked twice"
        );
        assert!(frame(&mut app, true, true, false).is_empty());
        assert_eq!(frame(&mut app, true, false, true), request);
        assert_eq!(app.world().resource::<ChatHistory>().iter().count(), 0);

        // Out of sight, the player only hears of it.
        assert!(frame(&mut app, false, true, true).is_empty());
        let history = app.world().resource::<ChatHistory>();
        let lines: Vec<_> = history.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(lines, ["You have a new message."]);
        assert_eq!(frame(&mut app, true, false, false), request);
    }

    /// Through the whole HUD, so that the page and both windows are drawn.
    #[test]
    fn the_page_follows_the_answers() {
        let mut app = hud_app();
        app.world_mut().resource_mut::<CommunityState>().open = true;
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
            receiver: "Devi".into(),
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
}
