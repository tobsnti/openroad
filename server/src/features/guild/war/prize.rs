//! The gold a guild has won in its wars, at an NPC for guilds: a member asks how much there
//! is (0x7114), and the master fetches it (0x7113). The checks, their order and their codes
//! are the original's [F OpenVSRO, e404152d5].

use packets::agent::guild_war::{
    GuildWarPrizeAck, GuildWarPrizeRequest, GuildWarRewardAck, GuildWarRewardRequest,
    GUILD_WAR_NO_COMPENSATION,
};
use packets::Packet;

use super::PRIZE;
use crate::features::guild::codes::*;
use crate::features::guild::found::GUILD_OPTION;
use crate::features::guild::master::mastered_by;
use crate::features::guild::roster::{guild, guild_mut, guild_of};
use crate::features::inventory::api::tell_gold;
use crate::registrar::{Phases, Registrar};
use crate::talk::counter;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(ask, Phases::GAME);
    r.handle(fetch, Phases::GAME);
}

/// 0x7114.
fn ask(
    world: &mut World,
    session: SessionId,
    request: GuildWarRewardRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = GuildWarRewardAck::of(there_is(world, uid, request.npc_unique_id));
    world.send(session, Packet::GuildWarRewardAck(answer));
    Ok(())
}

fn there_is(world: &World, uid: u32, npc: u32) -> Result<u32, u16> {
    if counter(world, uid, npc, GUILD_OPTION).is_err() {
        return Err(WRONG_NPC);
    }
    let (number, _) = guild_of(world, uid).ok_or(NOT_IN_A_GUILD)?;
    won(world, number)
}

fn won(world: &World, number: u32) -> Result<u32, u16> {
    let prize = guild(world, number).prize;
    (prize > 0)
        .then_some(prize)
        .ok_or(GUILD_WAR_NO_COMPENSATION)
}

/// 0x7113. The master has all of it.
fn fetch(
    world: &mut World,
    session: SessionId,
    request: GuildWarPrizeRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = GuildWarPrizeAck::of(take(world, uid, request.npc_unique_id));
    world.send(session, Packet::GuildWarPrizeAck(answer));
    Ok(())
}

fn take(world: &mut World, uid: u32, npc: u32) -> Result<(), u16> {
    if counter(world, uid, npc, GUILD_OPTION).is_err() {
        return Err(WRONG_NPC);
    }
    let (number, _) = mastered_by(world, uid)?;
    let prize = u64::from(won(world, number)?);
    guild_mut(world, number).prize = 0;
    let master = world.player_mut(uid).expect("it is in the game");
    master.character.gold += prize;
    tell_gold(world, uid, 0);
    world.log_gold_of_guild(PRIZE, (uid, number), prize);
    Ok(())
}
