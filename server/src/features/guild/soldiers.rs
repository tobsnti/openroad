//! What the guild says to the scrolls of its mercenaries: how many it lets its master call, and
//! the points that a store takes of it for a scroll (`features/cos/mercenary.rs`,
//! `features/npc/shop.rs`).
//!
//! Idea: the guild alone knows its level, its master and its union, so it answers what the others
//! ask through two hooks of the registrar and keeps nothing of its own.

use packets::agent::guild::{GuildChange, GuildUpdate};

use super::roster::{guild, guild_mut, guild_of, tell};
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.mercenaries(may_call);
    r.guild_points(pay);
}

/// Why a scroll of the guild is not used by who is no master, with a guild or without
/// [F OpenVSRO, e404152d5: CGObjPC::OnUseItemReq], and why a store sells it to no other
/// [F OpenVSRO, e404152d5: CGShop::CheckPayment].
const NOT_THE_MASTER: u16 = 0x18CB;
const NOT_QUALIFIED: u16 = 0x18C4;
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

/// For [`Registrar::guild_points`]: the guild pays for the master's purchase, which the master's
/// gold does not.
fn pay(world: &mut World, uid: u32, points: u32) -> Result<(), u16> {
    let (number, place) = guild_of(world, uid).ok_or(NOT_QUALIFIED)?;
    if !guild(world, number).is_master(place) {
        return Err(NOT_QUALIFIED);
    }
    let held = guild(world, number).points;
    let left = held.checked_sub(points).ok_or(TOO_FEW_POINTS)?;
    guild_mut(world, number).points = left;
    let change = GuildChange::points(left);
    tell(world, number, GuildUpdate::Guild { change });
    Ok(())
}
