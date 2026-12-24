//! Founding a guild (0x70F0) and disbanding it (0x70F1), both in a talk with an
//! NPC that is there for guilds. The checks, their order and their codes are
//! the original's, as far as this server has the states they read
//! [F OpenVSRO, 3fd41c714].

use packets::agent::guild::{
    GuildCreateRequest, GuildCreatedData, GuildDisbandAck, GuildDisbandRequest,
    GUILD_SECESSION_PENALTY,
};
use packets::agent::ingame::CharacterPointsUpdate;
use packets::Packet;

use super::codes::*;
use super::roster::{self, guild, guild_of, player};
use super::{penalty, presence};
use crate::features::npc::api as npc;
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(found, Phases::GAME);
    r.handle(disband, Phases::GAME);
}

/// What an NPC for guilds offers to talk about ([`crate::placed::options`]).
const GUILD_OPTION: u8 = 0x0F;

/// What a guild costs, and the lowest level that founds one
/// [F OpenVSRO, 3fd41c714].
const PRICE: u64 = 500_000;
const MIN_LEVEL: u8 = 20;

/// 0x70F0. The founder is told its gold, then the record, where it is not in
/// the game yet, and then what a member is told that comes in
/// [V capture, peer vSRO].
fn found(world: &mut World, session: SessionId, request: GuildCreateRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    if let Err(code) = may_found(world, uid, &request) {
        let penalty = || penalty::left(world, uid).unwrap_or(0);
        let refused = GuildCreatedData {
            result: 2,
            data: None,
            error_code: Some(code),
            penalty_time: (code == GUILD_SECESSION_PENALTY).then(penalty),
        };
        world.send(session, Packet::GuildCreatedData(refused));
        return Ok(());
    }
    let player = world.player_mut(uid).ok_or(Reason::NotHandled)?;
    player.character.gold -= PRICE;
    let gold = CharacterPointsUpdate::Gold {
        amount: player.character.gold,
        display: 0,
    };
    world.send(session, Packet::CharacterPointsUpdate(gold));
    let number = roster::found(world, uid, request.name);
    let founded = GuildCreatedData {
        result: 1,
        data: Some(guild(world, number).record(number)),
        error_code: None,
        penalty_time: None,
    };
    world.send(session, Packet::GuildCreatedData(founded));
    presence::comes_in(world, uid, number, 0);
    Ok(())
}

fn may_found(world: &World, uid: u32, request: &GuildCreateRequest) -> Result<(), u16> {
    let character = &player(world, uid).character;
    if character.level < MIN_LEVEL {
        return Err(TOO_LOW_CREATOR_LEVEL);
    }
    if character.gold < PRICE {
        return Err(NOT_ENOUGH_GOLD);
    }
    if penalty::left(world, uid).is_some() {
        return Err(GUILD_SECESSION_PENALTY);
    }
    if guild_of(world, uid).is_some() {
        return Err(MEMBER_OF_ANOTHER_GUILD);
    }
    if !npc::talks_to(world, uid, request.npc_unique_id, GUILD_OPTION) {
        return Err(WRONG_NPC);
    }
    if !(2..=12).contains(&request.name.len()) {
        return Err(INVALID_NAME_LENGTH);
    }
    if !is_allowed(&request.name) {
        return Err(NAME_NOT_ALLOWED);
    }
    match roster::name_taken(world, &request.name) {
        true => Err(SAME_NAME_EXISTS),
        false => Ok(()),
    }
}

/// The original takes no blank, nothing its guard against SQL finds and no word
/// of its abuse list [F OpenVSRO, 3fd41c714]. This server takes ASCII letters,
/// digits and `_`; the abuse list is open.
fn is_allowed(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// 0x70F1. The master disbands its guild, however many are in it, and has the
/// penalty of who leaves one. Who has no guild gets no answer
/// [F OpenVSRO, 3fd41c714].
fn disband(
    world: &mut World,
    session: SessionId,
    request: GuildDisbandRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let (number, place) = guild_of(world, uid).ok_or(Reason::NotHandled)?;
    let error_code = if !guild(world, number).is_master(place) {
        Some(PERMISSION_DENIED)
    } else if !npc::talks_to(world, uid, request.npc_unique_id, GUILD_OPTION) {
        Some(WRONG_NPC)
    } else {
        None
    };
    if error_code.is_none() {
        let master = player(world, uid).character.id;
        roster::disband(world, number);
        penalty::impose(world, master);
    }
    let answer = GuildDisbandAck {
        result: if error_code.is_none() { 1 } else { 2 },
        error_code,
    };
    world.send(session, Packet::GuildDisbandAck(answer));
    Ok(())
}
