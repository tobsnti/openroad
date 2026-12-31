//! The leader of a party asks an NPC in a copy of a world who of it can be called there
//! (0x7519).
//!
//! What keeps a member from coming is looked for in the original's order, with its codes. No
//! capture shows it; all of it is [F OpenVSRO, e404152d5].

use packets::agent::party_call::{
    Callable, CallableMember, PartyCallListRequest, PartyCallListResponse,
};
use packets::Packet;

use super::entry::{may_enter, wait};
use crate::layer::Layer;
use crate::outfit::wears_cape;
use crate::placed::PARTY_CALL;
use crate::registrar::{Group, Phases, Registrar};
use crate::talk::counter;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(list, Phases::GAME);
}

const NOT_POSSIBLE: u16 = 2;
const NOT_THERE: u16 = 3;
const TRADES: u16 = 0x1C0B;
const HAS_TO_WAIT: u16 = 0x1C32;
const NO_PARTY: u16 = 0x1C33;
const NOT_LEADER: u16 = 0x1C34;
const DEAD: u16 = 0x1C36;
/// It is in no town.
const OUTSIDE: u16 = 0x1C37;
const IN_CAPE: u16 = 0x1C38;
const IN_GUILD_WAR: u16 = 0x1C39;

/// 0x7519: who of the party can come.
fn list(
    world: &mut World,
    session: SessionId,
    request: PartyCallListRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = match members(world, uid, request.npc_unique_id) {
        Ok(members) => PartyCallListResponse::Members { members },
        Err(code) => PartyCallListResponse::Refused { code },
    };
    world.send(session, Packet::PartyCallListResponse(answer));
    Ok(())
}

fn members(world: &World, uid: u32, npc: u32) -> Result<Vec<CallableMember>, u16> {
    counter(world, uid, npc, PARTY_CALL).map_err(|_| NOT_THERE)?;
    let others = others(world, uid)?;
    let copy = layer_of(world, uid).ok_or(NOT_THERE)?;
    let member = |uid: u32| {
        let state = if layer_of(world, uid)? == copy {
            Callable::IsHere
        } else if may_come(world, uid, copy).is_ok() {
            Callable::Yes
        } else {
            Callable::No
        };
        Some(CallableMember {
            member_id: world.jid(uid)?,
            state,
            level: world.player(uid)?.character.level,
            minutes: (wait(world, uid, copy) / 60) as u16,
        })
    };
    let mut members: Vec<_> = others.into_iter().filter_map(member).collect();
    members.sort_unstable_by_key(|member| member.member_id);
    Ok(members)
}

/// The members of the party that the character `uid` leads, without itself.
fn others(world: &World, uid: u32) -> Result<Vec<u32>, u16> {
    let character = world.player(uid).ok_or(NOT_THERE)?.character.id;
    match world.member_class(Group::Party, character) {
        0 => return Err(NO_PARTY),
        1 => return Err(NOT_LEADER),
        _ => {}
    }
    let mut others = world.comrades(uid);
    others.retain(|other| *other != uid);
    if others.is_empty() {
        return Err(NOT_POSSIBLE);
    }
    Ok(others)
}

fn layer_of(world: &World, uid: u32) -> Option<Layer> {
    Some(world.player(uid)?.character.position.layer)
}

/// Whether the character `uid` can be called into the copy `copy`, or the code for what is in
/// its way. How long it is kept out of the copy is not looked at.
fn may_come(world: &World, uid: u32, copy: Layer) -> Result<(), u16> {
    let player = world.player(uid).ok_or(NOT_THERE)?;
    let at = player.character.position;
    let refuse = |there: bool, code: u16| if there { Err(code) } else { Ok(()) };
    refuse(world.refdata().is_battlefield(at.region), OUTSIDE)?;
    match may_enter(world, uid, copy) {
        Err(code) if code != HAS_TO_WAIT => return Err(code),
        _ => {}
    }
    refuse(wears_cape(world, uid), IN_CAPE)?;
    let guild = world
        .guild_of(uid)
        .and_then(|guild| world.known_guild(guild));
    refuse(guild.is_some_and(|guild| guild.at_war), IN_GUILD_WAR)?;
    refuse(at.layer != Layer::SHARED, OUTSIDE)?;
    refuse(player.dead, DEAD)?;
    refuse(world.occupation(uid) != 0, TRADES)
}
