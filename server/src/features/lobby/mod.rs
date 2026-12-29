//! The lobby: what a player does with the characters of the account (0x7007)
//! before one of them comes into the game (0x7001). It lists them, asks whether
//! a name is free, makes a new one, deletes one and takes that back.
//!
//! The names of all characters ([`World::character_named`]) and the deletions are
//! in memory. So each request is answered at once, and no two characters can get
//! the same name. The original has to ask its database, and refuses what comes
//! meanwhile (0x40E) [F OpenVSRO, e404152d5].

mod creation;
mod deletion;
mod join;
mod looks;
mod tables;
#[cfg(test)]
mod tests;

use packets::agent::prelude::*;
use packets::Packet;

use crate::clock::unix_now;
use crate::registrar::{Group, Phases, Registrar};
use crate::store::Character;
use crate::tick::Stage;
use crate::world::{Phase, Reason, SessionId, World};
use tables::Lobby;

/// The account has no character of the name.
const NO_SUCH_CHARACTER: u16 = 0x40B;

pub(crate) fn register(r: &mut Registrar) {
    r.persist::<Lobby>("lobby", &[include_str!("migrations/0001_deletions.sql")]);
    r.handle(manage, Phases::LOBBY);
    r.handle(join::join, Phases::LOBBY);
    looks::register(r);
    r.timer(Stage::Timers, deletion::erase_due);
    r.on_erase(|world, erased| {
        world.state_mut::<Lobby>().deletions.remove(erased.id);
    });
}

/// 0x7007.
fn manage(
    world: &mut World,
    session: SessionId,
    request: CharacterSelectionActionRequest,
) -> Result<(), Reason> {
    use CharacterSelectionAction::{CheckName, Create, Delete, List, Restore};
    let Some(Phase::Lobby(account)) = world.phase(session) else {
        return Err(Reason::NotHandled);
    };
    let name = request.name.as_deref().unwrap_or_default();
    let done = match (&request.action, &request.create) {
        (List, _) => Ok(()),
        (CheckName, _) => creation::check_name(world, name),
        (Create, Some(wish)) => creation::create(world, session, wish),
        (Delete, _) => deletion::delete(world, (session, account), name),
        (Restore, _) => deletion::restore(world, session, name),
        _ => return Err(Reason::NotHandled),
    };
    let characters = (request.action == List).then(|| list(world, session));
    let answer = CharacterSelectionActionResponse {
        action: request.action,
        result: if done.is_ok() { 1 } else { 2 },
        characters,
        action6_string: None,
        error_code: done.err(),
    };
    world.send(session, Packet::CharacterSelectionActionResponse(answer));
    Ok(())
}

/// The characters of the account in the order they were made, the deleted ones
/// among them.
fn list(world: &World, session: SessionId) -> CharacterData {
    let (deletions, now) = (&world.state::<Lobby>().deletions, unix_now());
    let characters = world.characters(session).map(|c| {
        let left = deletions.get(c.id).map(|d| d.minutes_left(now));
        listed(world, c, left)
    });
    let characters: Vec<LobbyCharacter> = characters.collect();
    let count = u8::try_from(characters.len()).expect("a lobby lists at most 255 characters");
    CharacterData { count, characters }
}

/// The captured lists have a guild's master with class 2, and all others with 0
/// [V capture, peer vSRO]. The items it wears as the spawn shows them
/// ([`Character::shown_equipment`]). `minutes_left` are those of a deleted character.
fn listed(world: &World, c: &Character, minutes_left: Option<u32>) -> LobbyCharacter {
    let shown = |items: Vec<(u32, u8)>| -> Vec<LobbyItem> {
        items
            .into_iter()
            .map(|(id, plus)| LobbyItem { id, plus })
            .collect()
    };
    LobbyCharacter {
        ref_obj_id: c.ref_id,
        name: c.name.clone(),
        scale: c.scale,
        level: c.level,
        exp_offset: c.exp,
        str: c.strength,
        int: c.intellect,
        stat_points: c.stat_points,
        hp: c.hp,
        mp: c.mp,
        is_deleting: minutes_left.is_some(),
        deletion_time: minutes_left,
        guild_member_class: world.member_class(Group::Guild, c.id),
        is_guild_rename_required: false,
        current_guild_name: None,
        academy_member_class: world.member_class(Group::Academy, c.id),
        char_items: shown(c.shown_equipment()),
        avatar_items: shown(c.shown_avatar()),
    }
}
