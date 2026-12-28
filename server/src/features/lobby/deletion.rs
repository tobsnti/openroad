//! Deleting a character (0x7007 action 3) and taking that back (action 5).
//!
//! A deleted character stays in the lobby's list, with the minutes it has left.
//! It keeps its name and its place among the four of the account, and cannot
//! come into the game. For 7 days its player can take the deletion back. Then
//! the character is erased [F OpenVSRO, e404152d5].

use super::tables::{Deletion, Lobby};
use super::NO_SUCH_CHARACTER;
use crate::clock::unix_now;
use crate::persist::ask_content;
use crate::registrar::Group;
use crate::store::{AccountId, Character};
use crate::tick::{fires, STEPS_PER_SECOND};
use crate::world::{SessionId, World};

/// In seconds [F OpenVSRO, e404152d5].
const TIME_TO_TAKE_BACK: u64 = 7 * 24 * 60 * 60;

/// It is deleted already, or is in a guild or an academy.
const CANNOT_BE_DELETED: u16 = 0x402;
const NOT_DELETED: u16 = 0x419;

impl Deletion {
    /// The whole minutes that are left, but never 0, as the 79 deleted
    /// characters in the captured lists have them [V capture, peer vSRO].
    pub fn minutes_left(&self, now: u64) -> u32 {
        let left = (self.at + TIME_TO_TAKE_BACK).saturating_sub(now) / 60;
        u32::try_from(left).unwrap_or(u32::MAX).max(1)
    }

    fn is_over(&self, now: u64) -> bool {
        now >= self.at + TIME_TO_TAKE_BACK
    }
}

/// Whether the character `id` was deleted and cannot come into the game.
pub(super) fn is_deleted(world: &World, id: u32) -> bool {
    world.state::<Lobby>().deletions.get(id).is_some()
}

/// Who is in a guild or an academy has to leave it first: the original client asks the
/// server for nobody who is [F OpenVSRO, e404152d5: CPSCharacterSelect::OnDeleteClicked].
/// The client asks for the list again after either answer.
pub(super) fn delete(
    world: &mut World,
    (session, account): (SessionId, AccountId),
    name: &str,
) -> Result<(), u16> {
    let id = id_of(world, session, name).ok_or(NO_SUCH_CHARACTER)?;
    let is_in = |group| world.member_class(group, id) != 0;
    if is_deleted(world, id) || is_in(Group::Guild) || is_in(Group::Academy) {
        return Err(CANNOT_BE_DELETED);
    }
    let at = unix_now();
    let deletions = &mut world.state_mut::<Lobby>().deletions;
    deletions.insert(id, Deletion { account, at });
    Ok(())
}

pub(super) fn restore(world: &mut World, session: SessionId, name: &str) -> Result<(), u16> {
    let id = id_of(world, session, name).ok_or(NOT_DELETED)?;
    let deletions = &mut world.state_mut::<Lobby>().deletions;
    deletions.remove(id).map(drop).ok_or(NOT_DELETED)
}

fn id_of(world: &World, session: SessionId, name: &str) -> Option<u32> {
    let mut characters = world.characters(session);
    Some(characters.find(|c| c.name == name)?.id)
}

/// Whether its time is over. The character of a player who is connected waits
/// until he has gone, as his client lists it.
fn is_due(world: &World, deletion: &Deletion) -> bool {
    deletion.is_over(unix_now()) && !world.connected(deletion.account)
}

/// Once a minute, asks the store for the characters that are due.
pub(super) fn erase_due(world: &mut World) {
    if !fires(world.steps(), 60 * STEPS_PER_SECOND) {
        return;
    }
    let deletions = world.state::<Lobby>().deletions.iter();
    let due = deletions.filter(|(_, deletion)| is_due(world, deletion));
    let due: Vec<(u32, AccountId)> = due.map(|(id, d)| (id, d.account)).collect();
    for (id, account) in due {
        world.ask(ask_content(account, move |world, characters, _| {
            erase(world, id, &characters);
        }));
    }
}

/// `characters` are the account's as the store has them. Meanwhile the player
/// may have come, and even have taken the character back.
fn erase(world: &mut World, id: u32, characters: &[Character]) {
    let deletion = world.state::<Lobby>().deletions.get(id);
    let due = deletion.filter(|deletion| is_due(world, deletion));
    let Some(account) = due.map(|deletion| deletion.account) else {
        return;
    };
    let character = characters.iter().find(|c| c.id == id);
    let character = character.expect("only this erases a character");
    world.erase_character(account, character);
}
