//! Who is whose friend and who is in the game, and what friends hear of each
//! other.

use std::collections::BTreeMap;

use packets::agent::friend::{
    FriendEntry, FriendListInfo, FriendRemoveRequest, FriendRemoveResponse, FriendUpdate,
};
use packets::Packet;

use super::{NOBODY, WRONG_ONE};
use crate::persist::Kept;
use crate::registrar::{Phases, Registrar};
use crate::store::Character;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_friends.sql")];
    r.persist::<Friends>("friends", steps);
    r.handle(part, Phases::GAME);
    r.on_enter(enters);
    r.on_leave(leaves);
    r.on_erase(erased);
}

/// How many friends a character can have.
const MOST: usize = 20;

pub(super) struct Friends {
    /// Whoever has a friend is one of that friend's too.
    pub lists: Kept<List>,
    /// Who is in the game. A character that teleports stays in it, as its friends
    /// hear nothing of that.
    pub present: BTreeMap<u32, Friend>,
}

/// The friends of one character.
#[derive(Clone, Default)]
pub(super) struct List(pub BTreeMap<u32, Friend>);

/// What the others are shown of a character.
#[derive(Clone)]
pub(super) struct Friend {
    pub name: String,
    pub ref_id: u32,
}

impl Friends {
    pub fn of(&self, character: u32) -> impl Iterator<Item = (u32, &Friend)> {
        let friends = self.lists.get(character).into_iter();
        friends.flat_map(|list| list.0.iter().map(|(id, friend)| (*id, friend)))
    }

    fn has(&self, character: u32, friend: u32) -> bool {
        self.of(character).any(|(id, _)| id == friend)
    }

    pub fn is_full(&self, character: u32) -> bool {
        self.of(character).count() >= MOST
    }

    fn add(&mut self, character: u32, friend: u32, shown: Friend) {
        let mut list = self.lists.remove(character).unwrap_or_default();
        list.0.insert(friend, shown);
        self.lists.insert(character, list);
    }
}

/// A character comes into the game, by its login or a teleport. Its client is
/// sent the list each time.
fn enters(world: &mut World, uid: u32) {
    let player = world.player(uid);
    let player = player.expect("who comes into the game has a player");
    let (session, me) = (player.session, player.character.id);
    let shown = Friend {
        name: player.character.name.clone(),
        ref_id: player.character.ref_id,
    };
    let friends = world.state_mut::<Friends>();
    let logs_in = friends.present.insert(me, shown).is_none();
    let entry = |(char_id, friend): (u32, &Friend)| FriendEntry {
        char_id,
        name: friend.name.clone(),
        char_model: friend.ref_id,
        is_offline: !friends.present.contains_key(&char_id),
    };
    let list = FriendListInfo {
        friends: friends.of(me).map(entry).collect(),
    };
    world.send(session, Packet::FriendListInfo(list));
    if logs_in {
        tell_presence(world, me, false);
    }
}

/// A character leaves the world. One that teleports is still in the game.
fn leaves(world: &mut World, uid: u32) {
    if world.session_of(uid).is_some() {
        return;
    }
    let player = world.player(uid);
    let me = player.expect("who leaves has a player").character.id;
    if world.state_mut::<Friends>().present.remove(&me).is_some() {
        tell_presence(world, me, true);
    }
}

fn tell_presence(world: &mut World, character: u32, is_offline: bool) {
    let update = FriendUpdate::Presence {
        char_id: character,
        is_offline,
    };
    for friend in friends_of(world, character) {
        tell(world, friend, Packet::FriendUpdate(update.clone()));
    }
}

/// The two are friends from now on, and hear it. Where that cannot be, as one has
/// no place left or they are friends already, nobody hears anything.
pub(super) fn befriend(world: &mut World, one: (u32, Friend), other: (u32, Friend)) {
    let friends = world.state_mut::<Friends>();
    if friends.has(one.0, other.0) || friends.is_full(one.0) || friends.is_full(other.0) {
        return;
    }
    for ((character, _), (friend, shown)) in [(&one, &other), (&other, &one)] {
        let friends = world.state_mut::<Friends>();
        friends.add(*character, *friend, shown.clone());
        let added = FriendUpdate::Added {
            char_id: *friend,
            name: shown.name.clone(),
            char_model: shown.ref_id,
        };
        tell(world, *character, Packet::FriendUpdate(added));
    }
}

/// 0x7304. A friendship ends for both at once.
fn part(world: &mut World, session: SessionId, request: FriendRemoveRequest) -> Result<(), Reason> {
    let player = world.player(world.uid(session)?);
    let me = player.ok_or(Reason::NotHandled)?.character.id;
    let friend = request.char_id;
    let answer = if friend == 0 {
        FriendRemoveResponse::Refused { code: NOBODY }
    } else if !world.state::<Friends>().has(me, friend) {
        FriendRemoveResponse::Refused { code: WRONG_ONE }
    } else {
        separate(world, me, friend);
        FriendRemoveResponse::Removed { char_id: friend }
    };
    world.send(session, Packet::FriendRemoveResponse(answer));
    Ok(())
}

fn erased(world: &mut World, character: &Character) {
    for friend in friends_of(world, character.id) {
        separate(world, character.id, friend);
    }
}

/// The two are no friends any more, and hear it.
fn separate(world: &mut World, one: u32, other: u32) {
    for (character, friend) in [(one, other), (other, one)] {
        let lists = &mut world.state_mut::<Friends>().lists;
        if let Some(list) = lists.get_mut(character) {
            list.0.remove(&friend);
        }
        let removed = FriendUpdate::Removed { char_id: friend };
        tell(world, character, Packet::FriendUpdate(removed));
    }
}

fn friends_of(world: &World, character: u32) -> Vec<u32> {
    let friends = world.state::<Friends>().of(character);
    friends.map(|(id, _)| id).collect()
}

/// Sends `packet` to the character, if it is in the game. The client of one that
/// teleports takes no frame, and is sent the whole list when it is back.
pub(super) fn tell(world: &mut World, character: u32, packet: Packet) {
    if let Some(session) = session_of(world, character) {
        world.send(session, packet);
    }
}

fn session_of(world: &World, character: u32) -> Option<SessionId> {
    let mut players = world.players();
    let player = players.find(|(_, player)| player.character.id == character);
    player.map(|(_, player)| player.session)
}
