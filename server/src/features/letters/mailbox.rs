//! The letters of each character: how its client lists, reads and deletes them,
//! and how it hears of new ones.

use std::collections::BTreeMap;

use packets::agent::friend::FriendUpdate;
use packets::agent::letter::{
    LetterDeleteRequest, LetterDeleteResponse, LetterEntry, LetterListRequest, LetterListResponse,
    LetterReadRequest, LetterReadResponse, MOST_LETTERS,
};
use packets::Packet;

use crate::clock::server_time;
use crate::persist::Kept;
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_letters.sql")];
    r.persist::<Letters>("letters", steps);
    r.handle(list, Phases::GAME);
    r.handle(read, Phases::GAME);
    r.handle(delete, Phases::GAME);
    r.on_enter(enters);
    r.on_leave(leaves);
    r.on_erase(|world, character| {
        world.state_mut::<Letters>().mailboxes.remove(character.id);
    });
}

pub(super) struct Letters {
    pub mailboxes: Kept<Mailbox>,
    /// Who is on a teleport, and how many of its letters its client knows of.
    pub away: BTreeMap<u32, usize>,
}

/// The letters of one character, the newest last. Their numbers only order them:
/// a client names a letter by its place among the others.
#[derive(Clone, Default)]
pub(super) struct Mailbox(pub BTreeMap<u32, Letter>);

#[derive(Clone)]
pub(super) struct Letter {
    /// A name and no id: the letter stays when its sender is erased [U].
    pub sender: String,
    /// The sender's row in the reference data.
    pub ref_id: u32,
    /// In seconds since 1970.
    pub sent: u64,
    pub text: String,
    pub is_read: bool,
}

impl Letters {
    pub fn of(&self, character: u32) -> impl Iterator<Item = &Letter> {
        let mailbox = self.mailboxes.get(character).into_iter();
        mailbox.flat_map(|mailbox| mailbox.0.values())
    }

    fn add(&mut self, character: u32, letter: Letter) {
        let mut mailbox = self.mailboxes.remove(character).unwrap_or_default();
        let last = mailbox.0.last_key_value();
        let number = last.map_or(1, |(number, _)| number + 1);
        mailbox.0.insert(number, letter);
        self.mailboxes.insert(character, mailbox);
    }
}

/// 0x730B.
fn list(world: &mut World, session: SessionId, _: LetterListRequest) -> Result<(), Reason> {
    let me = character(world, session)?;
    let entry = |letter: &Letter| LetterEntry {
        sender: letter.sender.clone(),
        char_model: letter.ref_id,
        sent: server_time(letter.sent),
        is_read: letter.is_read,
    };
    let letters = world.state::<Letters>().of(me).map(entry).collect();
    let answer = LetterListResponse::Letters { letters };
    world.send(session, Packet::LetterListResponse(answer));
    Ok(())
}

/// 0x7308.
fn read(world: &mut World, session: SessionId, request: LetterReadRequest) -> Result<(), Reason> {
    let (me, index) = (character(world, session)?, request.index);
    let mailbox = world.state_mut::<Letters>().mailboxes.get_mut(me);
    let letter = mailbox.and_then(|mailbox| mailbox.0.values_mut().nth(index.into()));
    let answer = match letter {
        Some(letter) => {
            letter.is_read = true;
            let text = letter.text.clone();
            LetterReadResponse::Text { index, text }
        }
        None => LetterReadResponse::Refused {
            code: nothing_at(index),
        },
    };
    world.send(session, Packet::LetterReadResponse(answer));
    Ok(())
}

/// 0x730A.
fn delete(
    world: &mut World,
    session: SessionId,
    request: LetterDeleteRequest,
) -> Result<(), Reason> {
    let (me, index) = (character(world, session)?, request.index);
    let mailbox = world.state_mut::<Letters>().mailboxes.get_mut(me);
    let deleted = mailbox.and_then(|mailbox| {
        let number = *mailbox.0.keys().nth(index.into())?;
        mailbox.0.remove(&number)
    });
    let answer = match deleted {
        Some(_) => LetterDeleteResponse::Deleted { index },
        None => LetterDeleteResponse::Refused {
            code: nothing_at(index),
        },
    };
    world.send(session, Packet::LetterDeleteResponse(answer));
    Ok(())
}

/// The code for a place without a letter.
fn nothing_at(index: u8) -> u16 {
    match usize::from(index) < MOST_LETTERS {
        true => 0x6412,
        false => 0x6411,
    }
}

/// The id in the store of the character `session` plays.
fn character(world: &World, session: SessionId) -> Result<u32, Reason> {
    let player = world.player(world.uid(session)?);
    Ok(player.ok_or(Reason::NotHandled)?.character.id)
}

/// The character has a new letter, and hears of it if it is in the game.
pub(super) fn deliver(world: &mut World, character: u32, letter: Letter) {
    let told = news(&letter);
    world.state_mut::<Letters>().add(character, letter);
    let session = world
        .players()
        .find(|(_, player)| player.character.id == character)
        .map(|(_, player)| player.session);
    if let Some(session) = session {
        world.send(session, told);
    }
}

fn news(letter: &Letter) -> Packet {
    Packet::FriendUpdate(FriendUpdate::Letter {
        sender: letter.sender.clone(),
        char_model: letter.ref_id,
        sent: server_time(letter.sent),
    })
}

/// A character comes into the game. At its login its client is told how many
/// letters are not read yet, and after a teleport of those that came meanwhile:
/// it asks for the list only once, and would take the next letter for one of
/// them.
fn enters(world: &mut World, uid: u32) {
    let player = world.player(uid);
    let player = player.expect("who comes into the game has a player");
    let (session, me) = (player.session, player.character.id);
    let letters = world.state_mut::<Letters>();
    if let Some(known) = letters.away.remove(&me) {
        let missed: Vec<Packet> = letters.of(me).skip(known).map(news).collect();
        for letter in missed {
            world.send(session, letter);
        }
        return;
    }
    let unread = letters.of(me).filter(|letter| !letter.is_read).count();
    if unread > 0 {
        let count = u8::try_from(unread).expect("nobody has more than 20 letters");
        let unread = FriendUpdate::UnreadLetters { count };
        world.send(session, Packet::FriendUpdate(unread));
    }
}

/// A character leaves the world. Only one that teleports comes back without a
/// login.
fn leaves(world: &mut World, uid: u32) {
    let teleports = world.session_of(uid).is_some();
    let player = world.player(uid);
    let me = player.expect("who leaves has a player").character.id;
    let letters = world.state_mut::<Letters>();
    letters.away.remove(&me);
    if teleports {
        let known = letters.of(me).count();
        letters.away.insert(me, known);
    }
}
