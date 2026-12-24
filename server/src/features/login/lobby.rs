//! Before the world: the client names itself, logs in with the ticket the
//! gateway gave it, and lists its characters.
//!
//! A session starts in [`Phase::Title`]. With a good ticket it waits in
//! [`Phase::Loading`] until the store has read the account, and reaches
//! [`Phase::Lobby`]. A ticket is good for one login, under the account name the
//! gateway checked the password of; a refused login closes the session.

use packets::agent::prelude::*;
use packets::global::{KeepAlive, ModuleIdentification};
use packets::Packet;

use crate::registrar::{Phases, Registrar};
use crate::store::Character;
use crate::world::{Phase, Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle_silent(keep_alive, Phases::ANY);
    r.handle(identify, Phases::TITLE);
    r.handle(login, Phases::TITLE);
    r.handle(lobby, Phases::LOBBY);
}

/// A heartbeat (0x2002) is taken in every phase and not answered, as by the
/// original: its game server has no handler for it [V original server], and
/// no capture carries an s2c 0x2002 [V capture, peer vSRO].
fn keep_alive(_: &mut World, _: SessionId, _: KeepAlive) {}

/// 0x2001. The agent names itself as the original does: `AgentServer` and a
/// zero [V capture, peer vSRO].
fn identify(world: &mut World, session: SessionId, _: ModuleIdentification) -> Result<(), Reason> {
    let me = ModuleIdentification {
        module: "AgentServer".to_owned(),
        tail: Some(0),
        extra: None,
    };
    world.send(session, Packet::ModuleIdentification(me));
    Ok(())
}

/// The client shows code 1 as "Failed to connect to server" [V original
/// handler]. It has no text for a bad ticket, and a code it does not know
/// leaves it waiting.
const BAD_TICKET: u8 = 1;
/// What the original's agent answers for an account that is logged in already
/// [F OpenVSRO, e404152d5]; the client has a text for it.
const ALREADY_CONNECTED: u8 = 3;

/// 0x6103. A good ticket has the account loaded, and the answer follows then:
/// what the account's last session changed is written before it is read. An
/// account is in the world once, so while it is there no other session gets
/// in, whatever tickets the gateway gave out before.
fn login(world: &mut World, session: SessionId, request: AgentLoginRequest) -> Result<(), Reason> {
    let ticket = world.take_ticket(request.token);
    let refused = match ticket.filter(|ticket| ticket.username == request.username) {
        Some(ticket) if !world.connected(ticket.account) => {
            world.load(session, ticket.account, welcome);
            return Ok(());
        }
        Some(_) => ALREADY_CONNECTED,
        None => BAD_TICKET,
    };
    let answer = AgentLoginResponse {
        result: 2,
        error_code: Some(refused),
        extra: None,
    };
    world.send(session, Packet::AgentLoginResponse(answer));
    world.enter(session, Phase::Closed);
    Ok(())
}

/// The account is loaded and `session` is in the lobby: `01`.
fn welcome(world: &mut World, session: SessionId) {
    let answer = AgentLoginResponse {
        result: 1,
        error_code: None,
        extra: None,
    };
    world.send(session, Packet::AgentLoginResponse(answer));
}

/// 0x7007. Listing is all this lobby does yet; creating, deleting, checking a
/// name and restoring come with writes to the store.
fn lobby(
    world: &mut World,
    session: SessionId,
    request: CharacterSelectionActionRequest,
) -> Result<(), Reason> {
    if request.action != CharacterSelectionAction::List {
        return Err(Reason::NotHandled);
    }
    let characters: Vec<LobbyCharacter> = world.characters(session).map(lobby_character).collect();
    let count = u8::try_from(characters.len()).expect("a lobby lists at most 255 characters");
    let answer = CharacterSelectionActionResponse {
        action: CharacterSelectionAction::List,
        result: 1,
        characters: Some(CharacterData { count, characters }),
        action6_string: None,
        error_code: None,
    };
    world.send(session, Packet::CharacterSelectionActionResponse(answer));
    Ok(())
}

/// No guild or academy yet: class 0, which 529 of the 531 characters in the
/// captured vSRO lists carry [V capture, peer vSRO]. The items it wears as
/// the spawn shows them ([`Character::shown_equipment`]).
fn lobby_character(c: &Character) -> LobbyCharacter {
    let listed = |items: Vec<(u32, u8)>| -> Vec<LobbyItem> {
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
        is_deleting: false,
        deletion_time: None,
        guild_member_class: 0,
        is_guild_rename_required: false,
        current_guild_name: None,
        academy_member_class: 0,
        char_items: listed(c.shown_equipment()),
        avatar_items: listed(c.shown_avatar()),
    }
}
