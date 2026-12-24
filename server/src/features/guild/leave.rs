//! Leaving one's guild (0x70F2) and throwing a member out (0x70F4). The checks,
//! their order and their codes are the original's [F OpenVSRO, 3fd41c714].

use packets::agent::guild::{
    GuildKickAck, GuildKickRequest, GuildLeaveAck, GuildLeaveRequest, GUILD_EXPELLED, GUILD_LEFT,
};
use packets::Packet;

use super::codes::*;
use super::roster::{self, guild, guild_of};
use crate::features::npc::api as npc;
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(leave, Phases::GAME);
    r.handle(expel, Phases::GAME);
}

/// 0x70F2. Any NPC will do that stands near, without a talk. Who has no guild
/// gets no answer, and neither does the master, which can only disband it.
fn leave(world: &mut World, session: SessionId, request: GuildLeaveRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let (number, place) = guild_of(world, uid).ok_or(Reason::NotHandled)?;
    let outcome = if npc::near(world, uid, request.npc_unique_id).is_err() {
        Err(WRONG_NPC)
    } else if guild(world, number).is_master(place) {
        return Err(Reason::NotHandled);
    } else {
        roster::leave(world, number, place, GUILD_LEFT);
        Ok(())
    };
    let answer = GuildLeaveAck::of(outcome);
    world.send(session, Packet::GuildLeaveAck(answer));
    Ok(())
}

/// 0x70F4. The member need not be in the game. Who has no guild gets no answer,
/// and neither does who names somebody that is not in it.
fn expel(world: &mut World, session: SessionId, request: GuildKickRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let (number, place) = guild_of(world, uid).ok_or(Reason::NotHandled)?;
    let guild = guild(world, number);
    let mut members = guild.members.iter();
    let target = members.position(|m| m.name == request.member_name);
    let outcome = if !guild.rights(place).can_kick() {
        Err(PERMISSION_DENIED)
    } else {
        match target.ok_or(Reason::NotHandled)? {
            target if target == place => Err(CANT_EXPEL_ONESELF),
            target if guild.is_master(target) => Err(CANT_EXPEL_MASTER),
            target => {
                roster::leave(world, number, target, GUILD_EXPELLED);
                Ok(())
            }
        }
    };
    let answer = GuildKickAck::of(outcome);
    world.send(session, Packet::GuildKickAck(answer));
    Ok(())
}
