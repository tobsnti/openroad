//! The nickname the master gives a member (0x7256), which stands behind the name of
//! the guild over its head. The checks, their order and their codes are the
//! original's [F OpenVSRO, e404152d5].

use packets::agent::guild_leadership::{
    GuildNickname, GuildNicknameAck, GuildNicknameRequest, GuildNicknameUpdate,
};
use packets::Packet;

use super::codes::*;
use super::roster::{guild, guild_mut, guild_of, present, uid_of};
use crate::names;
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(give, Phases::GAME);
}

/// The level a guild gives nicknames from, and how long one is at most, in bytes.
const FROM_LEVEL: u8 = 4;
const LONGEST: usize = 12;

/// 0x7256, wherever the master is. The member need not be in the game.
fn give(
    world: &mut World,
    session: SessionId,
    request: GuildNicknameRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let outcome = name_member(world, uid, request);
    let answer = GuildNicknameAck::of(outcome);
    world.send(session, Packet::GuildNicknameAck(answer));
    Ok(())
}

/// The guild hears of it, and who sees the member. The original tells who is both
/// twice.
fn name_member(
    world: &mut World,
    uid: u32,
    request: GuildNicknameRequest,
) -> Result<GuildNickname, u16> {
    let (number, place) = guild_of(world, uid).ok_or(NOT_IN_A_GUILD)?;
    if guild(world, number).level < FROM_LEVEL {
        return Err(TOO_LOW_FOR_NICKNAMES);
    }
    if !guild(world, number).is_master(place) {
        return Err(PERMISSION_DENIED);
    }
    let GuildNicknameRequest {
        member_id,
        nickname,
    } = request;
    if nickname.len() > LONGEST || !names::is_allowed(&nickname) {
        return Err(NICKNAME_NOT_ALLOWED);
    }
    let mut members = guild_mut(world, number).members.iter_mut();
    let member = members.find(|m| m.member_id == member_id);
    let member = member.ok_or(NO_SUCH_MEMBER)?;
    member.nickname.clone_from(&nickname);
    let told = GuildNicknameUpdate {
        guild_id: number,
        member: member.name.clone(),
        nickname: nickname.clone(),
    };
    let mut sessions = present(world, number);
    if let Some(member) = uid_of(world, member_id) {
        sessions.extend(world.observers(member));
    }
    sessions.sort_unstable();
    sessions.dedup();
    world.broadcast(&sessions, Packet::GuildNicknameUpdate(told));
    Ok(GuildNickname {
        guild_id: number,
        member_id,
        nickname,
    })
}
