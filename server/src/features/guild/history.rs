//! What a guild has spent its points on, for its members to look up at an NPC for
//! guilds (0x7501). What it was given is not there. The checks, their codes and how
//! much is kept are the original's [F OpenVSRO, e404152d5].

use packets::agent::guild::{GuildChange, GuildUpdate};
use packets::agent::guild_leadership::{
    GuildGpHistoryEntry, GuildGpHistoryRequest, GuildGpHistoryResponse,
};
use packets::Packet;

use super::codes::*;
use super::found::GUILD_OPTION;
use super::roster::{guild, guild_mut, guild_of, player, tell};
use crate::clock::unix_now;
use crate::registrar::{Phases, Registrar};
use crate::talk::counter;
use crate::world::{Reason, SessionId, World};

/// The last so many are kept, and each for 30 days.
const MOST: usize = 100;
const LASTS: u64 = 30 * 24 * 60 * 60;

/// Points that went at once.
#[derive(Clone)]
pub(super) struct Spending {
    pub id: u32,
    /// In Unix time.
    pub at: u64,
    /// The name of the character that spent them.
    pub by: String,
    pub points: u32,
    /// See [`GuildGpHistoryEntry::reason`].
    pub reason: u8,
}

pub(super) fn register(r: &mut Registrar) {
    r.handle(list, Phases::GAME);
}

/// The guild `number` has `points` less, which it has: the character `uid` spent them, and all
/// its members see that.
pub(super) fn spend(world: &mut World, number: u32, uid: u32, points: u32, reason: u8) {
    let guild = guild_mut(world, number);
    guild.points -= points;
    let change = GuildChange::points(guild.points);
    note(world, number, uid, points, reason);
    tell(world, number, GuildUpdate::Guild { change });
}

/// The character `uid` spent `points` of the guild `number`, which has paid them.
pub(super) fn note(world: &mut World, number: u32, uid: u32, points: u32, reason: u8) {
    let spending = Spending {
        id: world.next_number("guild_spending"),
        at: unix_now(),
        by: player(world, uid).character.name.clone(),
        points,
        reason,
    };
    let spent = &mut guild_mut(world, number).spent;
    spent.push(spending);
    spent.retain(is_kept);
    let over = spent.len().saturating_sub(MOST);
    spent.drain(..over);
}

fn is_kept(spending: &Spending) -> bool {
    spending.at + LASTS >= unix_now()
}

/// 0x7501, for any member.
fn list(
    world: &mut World,
    session: SessionId,
    request: GuildGpHistoryRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let outcome = entries(world, uid, request.npc_unique_id);
    let answer = GuildGpHistoryResponse::of(outcome);
    world.send(session, Packet::GuildGpHistoryResponse(answer));
    Ok(())
}

fn entries(world: &World, uid: u32, npc: u32) -> Result<Vec<GuildGpHistoryEntry>, u16> {
    if counter(world, uid, npc, GUILD_OPTION).is_err() {
        return Err(WRONG_NPC);
    }
    let (number, _) = guild_of(world, uid).ok_or(NOT_IN_A_GUILD)?;
    Ok(spent(world, number))
}

/// For [`Registrar::guilds`]. The last first.
pub(super) fn spent(world: &World, number: u32) -> Vec<GuildGpHistoryEntry> {
    let spent = guild(world, number).spent.iter().rev();
    let entry = |spending: &Spending| GuildGpHistoryEntry {
        timestamp: spending.at as u32,
        member_name: spending.by.clone(),
        gp: spending.points,
        reason: spending.reason,
    };
    spent.filter(|s| is_kept(s)).map(entry).collect()
}
