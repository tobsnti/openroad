//! What the guild says to the scrolls of its mercenaries: how many it lets its master call
//! ([`Registrar::mercenaries`]), the guild points that a store takes of it for a scroll
//! ([`Registrar::purse`]), and the abilities its master has given them all (0x7259).
//!
//! Idea: the guild alone knows its level, its master and its union, so it answers what the others
//! ask through hooks of the registrar and keeps nothing of its own.

use packets::agent::guild::{GuildChange, GuildUpdate};
use packets::agent::guild_leadership::GP_FOR_GOODS;
use packets::agent::guild_mercenary::{
    GuildMercenaryAbilityAck, GuildMercenaryAbilityRequest, MERCENARY_ATTACK, MERCENARY_DEFENCE,
    MERCENARY_HEALTH, MERCENARY_HIT,
};
use packets::Packet;
use sro_textdata::shops::ShopCurrency;

use super::codes::*;
use super::found::GUILD_OPTION;
use super::history;
use super::roster::{guild, guild_mut, guild_of, player, tell};
use crate::features::inventory::api::tell_gold;
use crate::registrar::{Phases, Registrar};
use crate::talk::counter;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.mercenaries(may_call, abilities);
    r.purse(ShopCurrency::GuildPoints, may_pay, pay);
    r.handle(strengthen, Phases::GAME);
}

/// Why a scroll of the guild is not used by who is no master, with a guild or without
/// [F OpenVSRO, e404152d5: CGObjPC::OnUseItemReq], and why a store sells it to no other
/// [F OpenVSRO, e404152d5: CGShop::CheckPayment].
const NOT_THE_MASTER: u16 = 0x18CB;
const NO_BUYER: u16 = 0x18C4;
/// The store's refusal of a guild with too few points, and the generic one.
const TOO_FEW_POINTS: u16 = 0x18C5;
const NOT_NOW: u16 = 5;

/// The lowest level of a guild that may call mercenaries, and how many it calls at its level from
/// there on, more for the guild that leads a union [F OpenVSRO, e404152d5:
/// CGObjPC_COSManager::CanSummon, CGuild::GetMercenaryCount].
const LOWEST_LEVEL: u8 = 3;
const CALLED: [u8; 3] = [1, 3, 6];
const CALLED_BY_A_UNION_MASTER: [u8; 3] = [1, 5, 10];

/// For [`Registrar::mercenaries`].
fn may_call(world: &World, uid: u32) -> Result<u8, u16> {
    let (number, place) = guild_of(world, uid).ok_or(NOT_THE_MASTER)?;
    let guild = guild(world, number);
    if !guild.is_master(place) {
        return Err(NOT_THE_MASTER);
    }
    let from = guild.level.checked_sub(LOWEST_LEVEL).ok_or(NOT_NOW)?;
    let leads_a_union = guild.union == Some(number);
    let called = if leads_a_union {
        CALLED_BY_A_UNION_MASTER
    } else {
        CALLED
    };
    called.get(usize::from(from)).copied().ok_or(NOT_NOW)
}

/// The guild of the character `uid` is of this level, for the tests of whoever asks what it lets
/// its master call.
#[cfg(test)]
pub(crate) fn raise_to(world: &mut World, uid: u32, level: u8) {
    let (number, _) = guild_of(world, uid).expect("it is in a guild");
    guild_mut(world, number).level = level;
}

/// And its mercenaries have `abilities`.
#[cfg(test)]
pub(crate) fn train_to(world: &mut World, uid: u32, abilities: u8) {
    let (number, _) = guild_of(world, uid).expect("it is in a guild");
    guild_mut(world, number).mercenaries = abilities;
}

/// Whether the character `uid` can pay `cost` guild points: its guild pays them, for the master's
/// purchase, which the master's gold does not.
fn may_pay(world: &World, uid: u32, cost: u64) -> Result<(), u16> {
    let (number, place) = guild_of(world, uid).ok_or(NO_BUYER)?;
    let guild = guild(world, number);
    if !guild.is_master(place) {
        return Err(NO_BUYER);
    }
    if cost > u64::from(guild.points) {
        return Err(TOO_FEW_POINTS);
    }
    Ok(())
}

/// The guild of the character `uid`, which [`may_pay`] let pay, has `cost` points less, and
/// all its members see that. What it spent them on is in its history.
fn pay(world: &mut World, uid: u32, cost: u64) {
    let (number, _) = guild_of(world, uid).expect("it is the master of a guild with the points");
    let guild = guild_mut(world, number);
    guild.points -= cost as u32;
    let change = GuildChange::points(guild.points);
    history::note(world, number, uid, cost as u32, GP_FOR_GOODS);
    tell(world, number, GuildUpdate::Guild { change });
}

/// The lowest level of a guild whose mercenaries are given abilities, and how many they have at
/// most [F OpenVSRO, e404152d5: CGuildManager::RequestB259, CGuild::HasTwoMercenaryAttrs].
const LOWEST_FOR_ABILITIES: u8 = 4;
const MOST_ABILITIES: u32 = 2;

/// What an ability costs, or having none again: the gold of the master and the points of the
/// guild. The original's server takes 10000 points for the latter, though its client's text says
/// 100000. It also sells a fifth ability, which does nothing and which its client does not offer
/// [F OpenVSRO, e404152d5: CGuild::GetMercenaryAttrCost].
fn price(ability: u8) -> Option<(u64, u32)> {
    match ability {
        0 => Some((500_000, 10_000)),
        MERCENARY_DEFENCE | MERCENARY_ATTACK | MERCENARY_HIT | MERCENARY_HEALTH => {
            Some((500_000, 50_000))
        }
        _ => None,
    }
}

/// For [`Registrar::mercenaries`]: those that are out are as good as the guild of the character
/// `uid` has them now.
fn abilities(world: &World, uid: u32) -> u8 {
    guild_of(world, uid).map_or(0, |(number, _)| guild(world, number).mercenaries)
}

/// 0x7259, at an NPC for guilds. Only a refusal is answered.
fn strengthen(
    world: &mut World,
    session: SessionId,
    request: GuildMercenaryAbilityRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    if let Err(code) = give(world, uid, &request) {
        let answer = GuildMercenaryAbilityAck::refused(code);
        world.send(session, Packet::GuildMercenaryAbilityAck(answer));
    }
    Ok(())
}

fn give(world: &mut World, uid: u32, request: &GuildMercenaryAbilityRequest) -> Result<(), u16> {
    if counter(world, uid, request.npc_unique_id, GUILD_OPTION).is_err() {
        return Err(WRONG_NPC);
    }
    let ability = request.ability;
    let (number, place) = guild_of(world, uid).ok_or(NOT_IN_A_GUILD)?;
    let guild = guild(world, number);
    if guild.level < LOWEST_FOR_ABILITIES {
        return Err(TOO_LOW_FOR_ABILITIES);
    }
    if !guild.is_master(place) {
        return Err(PERMISSION_DENIED);
    }
    let (gold, points) = price(ability).ok_or(ABILITIES_STAY)?;
    if player(world, uid).character.gold < gold {
        return Err(NOT_ENOUGH_GOLD);
    }
    let left = guild.points.checked_sub(points).ok_or(NOT_ENOUGH_POINTS)?;
    let has = guild.mercenaries;
    let is_full = ability != 0 && has.count_ones() >= MOST_ABILITIES;
    if has != ability && has & ability != 0 {
        return Err(HAS_THE_ABILITY);
    }
    if has == ability || is_full {
        return Err(ABILITIES_STAY);
    }
    let now = if ability == 0 { 0 } else { has | ability };
    let guild = guild_mut(world, number);
    (guild.mercenaries, guild.points) = (now, left);
    let change = GuildChange::mercenaries(now, left);
    tell(world, number, GuildUpdate::Guild { change });
    let master = world.player_mut(uid).expect("it has the gold");
    master.character.gold -= gold;
    tell_gold(world, uid, 0);
    Ok(())
}
