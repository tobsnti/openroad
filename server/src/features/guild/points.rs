//! The guild's points, which it pays for levels with. A member gives it skill
//! points for them (0x7258). The checks, their order and their codes are the
//! original's [F OpenVSRO, 3fd41c714].

use packets::agent::guild::{
    GuildChange, GuildDonateAck, GuildDonateRequest, GuildMemberChange, GuildUpdate,
};
use packets::agent::ingame::CharacterPointsUpdate;
use packets::Packet;

use super::codes::*;
use super::roster::{guild_mut, guild_of, player, tell};
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

/// A guild has fewer points than this, and so has a member given.
const TOO_MANY: u32 = i32::MAX as u32;

pub(super) fn register(r: &mut Registrar) {
    r.handle(donate, Phases::GAME);
}

/// 0x7258, wherever the character is.
fn donate(
    world: &mut World,
    session: SessionId,
    request: GuildDonateRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let outcome = give(world, uid, request.amount);
    let answer = GuildDonateAck::of(outcome.map(|()| request.amount));
    world.send(session, Packet::GuildDonateAck(answer));
    Ok(())
}

/// Each skill point of the character `uid` is one for its guild.
fn give(world: &mut World, uid: u32, amount: u32) -> Result<(), u16> {
    if amount == 0 {
        return Err(NOTHING_GIVEN);
    }
    guild_of(world, uid).ok_or(NOT_IN_A_GUILD)?;
    let held = player(world, uid).character.skill_points;
    let left = held.checked_sub(amount).ok_or(NOT_ENOUGH_POINTS)?;
    add(world, uid, amount)?;
    let player = world.player_mut(uid).expect("it gives points");
    player.character.skill_points = left;
    let session = player.session;
    let sp = CharacterPointsUpdate::Sp {
        amount: left,
        display: 0,
    };
    world.send(session, Packet::CharacterPointsUpdate(sp));
    Ok(())
}

/// The guild of the character `uid` has `amount` points more. What a member has
/// given stays with its name when the guild pays for a level.
fn add(world: &mut World, uid: u32, amount: u32) -> Result<(), u16> {
    let (number, place) = guild_of(world, uid).ok_or(NOT_IN_A_GUILD)?;
    let guild = guild_mut(world, number);
    let member = &mut guild.members[place];
    let with = |points: u32| points.checked_add(amount).filter(|sum| *sum < TOO_MANY);
    let sums = with(guild.points).zip(with(member.guild_points));
    let (points, given) = sums.ok_or(TOO_MANY_POINTS)?;
    guild.points = points;
    member.guild_points = given;
    let member_id = member.member_id;
    let change = GuildChange::points(points);
    tell(world, number, GuildUpdate::Guild { change });
    let change = GuildMemberChange::points(given);
    tell(world, number, GuildUpdate::Member { member_id, change });
    Ok(())
}
