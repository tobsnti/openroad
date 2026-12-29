//! Founding a guild (0x70F0) and disbanding it (0x70F1), both at an NPC that is
//! there for guilds. The checks, their order and their codes are the original's,
//! as far as this server has the states they read [F OpenVSRO, 3fd41c714].

use packets::agent::guild::{
    GuildCreateRequest, GuildCreatedData, GuildDisbandAck, GuildDisbandRequest,
    GUILD_SECESSION_PENALTY,
};
use packets::Packet;

use super::codes::*;
use super::roster::{self, guild, guild_of, player};
use super::{penalty, presence, war};
use crate::features::inventory::api::tell_gold;
use crate::names;
use crate::outfit::in_suit;
use crate::registrar::{Phases, Registrar};
use crate::talk::counter;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(found, Phases::GAME);
    r.handle(disband, Phases::GAME);
}

/// What an NPC for guilds offers to talk about ([`crate::placed::options`]).
pub(super) const GUILD_OPTION: u8 = 0x0F;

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
    tell_gold(world, uid, 0);
    let number = roster::found(world, uid, request.name);
    let founded = GuildCreatedData {
        result: 1,
        data: Some(guild(world, number).record(number, world.steps())),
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
    if in_suit(character) {
        return Err(FOUNDER_IN_SUIT);
    }
    if penalty::left(world, uid).is_some() {
        return Err(GUILD_SECESSION_PENALTY);
    }
    if guild_of(world, uid).is_some() {
        return Err(MEMBER_OF_ANOTHER_GUILD);
    }
    if counter(world, uid, request.npc_unique_id, GUILD_OPTION).is_err() {
        return Err(WRONG_NPC);
    }
    if !(2..=12).contains(&request.name.len()) {
        return Err(INVALID_NAME_LENGTH);
    }
    if !names::is_allowed(&request.name) {
        return Err(NAME_NOT_ALLOWED);
    }
    match roster::named(world, &request.name) {
        Some(_) => Err(SAME_NAME_EXISTS),
        None => Ok(()),
    }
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
    let outcome = if !guild(world, number).is_master(place) {
        Err(PERMISSION_DENIED)
    } else if let Some(part) = world.war_part(number) {
        Err(match part.holds {
            true => CANT_DISBAND_WITH_FORTRESS,
            false => CANT_DISBAND_APPLICANT,
        })
    } else if counter(world, uid, request.npc_unique_id, GUILD_OPTION).is_err() {
        Err(WRONG_NPC)
    } else if war::is_at_war(world, number) {
        Err(CANT_DISBAND_AT_WAR)
    } else if guild(world, number).holder().is_some() {
        Err(STORAGE_IN_USE)
    } else {
        let master = player(world, uid).character.id;
        roster::disband(world, number);
        penalty::impose(world, master);
        Ok(())
    };
    let answer = GuildDisbandAck::of(outcome);
    world.send(session, Packet::GuildDisbandAck(answer));
    Ok(())
}
