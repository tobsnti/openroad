//! Unions of guilds. The master of a guild asks the master of another one into
//! its union (0x70FB) through the 0x3080 popup, or takes its guild out of one
//! (0x70FC), and the master of the master guild throws another guild out (0x70FD).
//! The checks, their order and their codes are the original's, as far as this
//! server has the states they read [F OpenVSRO, 3fd41c714].
//!
//! Idea: nobody founds a union. It begins with the first yes, and the guild that
//! asked is its master guild until it ends. So a union is no record of its own:
//! each of its guilds has the number of the master guild ([`Guild::union`]), and
//! that is the number of the union too. The original counts its unions.

use packets::agent::chat::chat_type;
use packets::agent::guild::GuildUpdate;
use packets::agent::guild_union::{
    UnionData, UnionExpelAck, UnionExpelRequest, UnionGuild, UnionGuildChange, UnionInviteAck,
    UnionInviteRequest, UnionLeaveAck, UnionLeaveRequest, UnionLoss,
};
use packets::agent::ingame::{InvitePetition, PETITION_UNION};
use packets::Packet;

use super::codes::*;
use super::master::mastered_by;
use super::roster::{guild, guild_mut, guild_of, player, present, tell, Guild, Guilds};
use super::war;
use crate::question::{self, End, Question};
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(invite, Phases::GAME);
    r.handle(leave, Phases::GAME);
    r.handle(expel, Phases::GAME);
    r.channel(chat_type::UNION, hearers);
}

/// How many guilds a union has at most, and the level each of them needs. Both
/// are in the original's code, and in no table [F OpenVSRO, 3fd41c714].
const GUILDS: usize = 8;
const FROM_LEVEL: u8 = 2;

/// 0x70FB: ask the guild of the character `target_unique_id` in, however far it
/// is; a refusal is 0xB0FB `{2, code}`.
fn invite(
    world: &mut World,
    session: SessionId,
    request: UnionInviteRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    if let Err(code) = ask(world, uid, request.target_unique_id) {
        world.send(session, not_invited(code));
    }
    Ok(())
}

fn ask(world: &mut World, uid: u32, target: u32) -> Result<(), u16> {
    world.session_of(target).ok_or(INVALID_TARGET)?;
    if in_siege(world, uid) || in_siege(world, target) {
        return Err(CANT_ALLY_IN_SIEGE);
    }
    let number = may_ask(world, uid)?;
    if player(world, target).dead {
        return Err(INVALID_TARGET);
    }
    may_join(world, number, target)?;
    let petition = InvitePetition::new(PETITION_UNION, uid);
    question::ask(world, target, petition, answered).map_err(|_| INVALID_TARGET)
}

/// Whether the guild of the character `uid` is in the war for a fortress. Until the end of it
/// nothing changes its union, whoever wants that.
fn in_siege(world: &World, uid: u32) -> bool {
    guild_of(world, uid).is_some_and(|(number, _)| world.guild_in_war(number))
}

/// The guild of the character `uid`, if that is its master and may ask others
/// into its union, or into a new one.
fn may_ask(world: &World, uid: u32) -> Result<u32, u16> {
    let (number, _) = mastered_by(world, uid)?;
    let guild = guild(world, number);
    if guild.union.is_some_and(|union| union != number) {
        return Err(PERMISSION_DENIED);
    }
    match guild.level >= FROM_LEVEL {
        true => Ok(number),
        false => Err(TOO_LOW_FOR_UNION),
    }
}

/// The guild of the character `uid`, if that is its master and the guild may come
/// into the union of the guild `asking`.
fn may_join(world: &World, asking: u32, uid: u32) -> Result<u32, u16> {
    let (number, place) = guild_of(world, uid).ok_or(CANT_FIND_TARGET_GUILD)?;
    if war::are_enemies(world, asking, number) {
        return Err(CANT_ALLY_TO_ENEMY);
    }
    if number == asking {
        return Err(CANT_ALLY_TO_OWN_GUILD);
    }
    let guild = guild(world, number);
    if guild.level < FROM_LEVEL {
        return Err(TARGET_TOO_LOW_FOR_UNION);
    }
    if guild.union.is_some() {
        return Err(TARGET_GUILD_HAS_UNION);
    }
    match guild.is_master(place) {
        true => Ok(number),
        false => Err(TARGET_PERMISSION_DENIED),
    }
}

/// The end of the question. Only the answer byte 1 is a yes, and a no is told
/// with one code, whatever the client gave for it. The original says nothing
/// about a yes that comes to nothing; that the asker is told why is ours.
fn answered(world: &mut World, question: Question, end: End) {
    let joined = match end {
        End::Answer(1) => join(world, &question),
        End::Answer(_) | End::Refusal(_) => Err(JOIN_UNION_REFUSED),
        End::Expired => Err(TIMEOUT),
    };
    if let (Err(code), Some(session)) = (joined, world.session_of(question.asker())) {
        world.send(session, not_invited(code));
    }
}

/// What was checked before the question may be otherwise by the yes. Who is new to
/// the union gets all of it, and the others the new guild.
fn join(world: &mut World, question: &Question) -> Result<(), u16> {
    let union = may_ask(world, question.asker())?;
    let new = may_join(world, union, question.target)?;
    let others = guilds(world, union);
    if others.len() == GUILDS {
        return Err(UNION_FULL);
    }
    for number in [union, new] {
        guild_mut(world, number).union = Some(union);
    }
    let guild = guild(world, new).brief(new);
    for number in &others {
        let joined = GuildUpdate::UnionJoined {
            guild: guild.clone(),
        };
        tell(world, *number, joined);
    }
    let record = record(world, union);
    let mut sessions = present(world, new);
    if others.is_empty() {
        sessions.extend(present(world, union));
    }
    world.broadcast(&sessions, Packet::UnionData(record));
    Ok(())
}

/// 0x70FC. The master guild takes the whole union with it.
fn leave(world: &mut World, session: SessionId, _: UnionLeaveRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let outcome = if in_siege(world, uid) {
        Err(CANT_LEAVE_UNION_IN_SIEGE)
    } else {
        own_union(world, uid).map(|(number, _)| {
            part(world, number, UnionLoss::Left { guild_id: number });
        })
    };
    let answer = UnionLeaveAck::of(outcome);
    world.send(session, Packet::UnionLeaveAck(answer));
    Ok(())
}

/// 0x70FD. The master guild may name itself, which ends the union.
fn expel(world: &mut World, session: SessionId, request: UnionExpelRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let guild_id = request.guild_id;
    let outcome = if in_siege(world, uid) || world.guild_in_war(guild_id) {
        Err(CANT_EXPEL_GUILD_IN_SIEGE)
    } else {
        throw_out(world, uid, guild_id)
    };
    let answer = UnionExpelAck::of(outcome);
    world.send(session, Packet::UnionExpelAck(answer));
    Ok(())
}

fn throw_out(world: &mut World, uid: u32, guild_id: u32) -> Result<(), u16> {
    let (number, union) = own_union(world, uid)?;
    if number != union {
        return Err(PERMISSION_DENIED);
    }
    if !guilds(world, union).contains(&guild_id) {
        return Err(NOT_IN_THE_UNION);
    }
    part(world, guild_id, UnionLoss::Expelled { guild_id });
    Ok(())
}

/// The guild the character `uid` is the master of, and its union.
fn own_union(world: &World, uid: u32) -> Result<(u32, u32), u16> {
    let (number, _) = mastered_by(world, uid)?;
    let union = guild(world, number).union.ok_or(NO_UNION)?;
    Ok((number, union))
}

/// The guild `number` goes out of its union, if it is in one, and `loss` says how.
/// All its guilds hear it, this one too. Without its master guild, or with one
/// guild left, the union is no more [F OpenVSRO, 3fd41c714], nor its crest.
pub(super) fn part(world: &mut World, number: u32, loss: UnionLoss) {
    let Some(union) = guild(world, number).union else {
        return;
    };
    let guilds = guilds(world, union);
    let (gone, loss) = match number == union || guilds.len() <= 2 {
        true => (guilds.clone(), UnionLoss::Dissolved),
        false => (vec![number], loss),
    };
    for number in guilds {
        tell(world, number, GuildUpdate::UnionLost { loss: loss.clone() });
    }
    for number in gone {
        let guild = guild_mut(world, number);
        guild.union = None;
        guild.union_crest.picture = None;
    }
}

/// The other guilds in the union of the guild that `change` names hear of it.
/// The clients of its own members see to it by what they are told of the guild
/// [F OpenVSRO, e404152d5].
pub(super) fn tell_others(world: &mut World, change: UnionGuildChange) {
    let Some(union) = guild(world, change.guild_id).union else {
        return;
    };
    for number in guilds(world, union) {
        if number != change.guild_id {
            let change = change.clone();
            tell(world, number, GuildUpdate::UnionChanged { change });
        }
    }
}

/// The union `union` as the wire has it.
pub(super) fn record(world: &World, union: u32) -> UnionData {
    let guilds = guilds(world, union).into_iter();
    UnionData {
        union_id: union,
        crest: guild(world, union).union_crest.revision(),
        master_guild: union,
        guilds: guilds
            .map(|number| guild(world, number).brief(number))
            .collect(),
    }
}

/// Who hears a line of the character `uid` to its union: the members of all its
/// guilds that are in the game.
fn hearers(world: &World, uid: u32) -> Result<Vec<SessionId>, u16> {
    let (number, place) = guild_of(world, uid).ok_or(NO_GUILD_TO_TALK_TO)?;
    let guild = guild(world, number);
    let union = guild.union.ok_or(NO_UNION_TO_TALK_TO)?;
    if !guild.rights(place).can_union_chat() {
        return Err(UNION_CHAT_DENIED);
    }
    let guilds = guilds(world, union).into_iter();
    let sessions = guilds.flat_map(|number| present(world, number));
    Ok(sessions.collect())
}

/// The numbers of the guilds in the union `union`.
pub(super) fn guilds(world: &World, union: u32) -> Vec<u32> {
    let open = world.state::<Guilds>().open.iter();
    let inside = open.filter(|(_, guild)| guild.union == Some(union));
    inside.map(|(number, _)| number).collect()
}

fn not_invited(code: u16) -> Packet {
    Packet::UnionInviteAck(UnionInviteAck::of(Err(code)))
}

impl Guild {
    /// What its union knows of the guild, whose number is `number`.
    fn brief(&self, number: u32) -> UnionGuild {
        let master = self.master();
        UnionGuild {
            guild_id: number,
            name: self.name.clone(),
            level: self.level,
            master: master.name.clone(),
            master_ref_id: master.model_id,
            member_count: self.members.len() as u8,
        }
    }
}
