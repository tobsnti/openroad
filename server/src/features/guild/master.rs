//! What the master alone does: it sets the rights of the members (0x7104) and
//! makes one of them the master in its place (0x7103). The checks, their order
//! and their codes are the original's [F OpenVSRO, 3fd41c714].

use packets::agent::guild::{
    GuildMember, GuildMemberChange, GuildMembersChange, GuildPermissionChange,
    GuildPermissionUpdateAck, GuildPermissionUpdateRequest, GuildPermissions, GuildUpdate,
    GUILD_CLASS_MASTER, GUILD_CLASS_MEMBER,
};
use packets::agent::guild_leadership::{GuildMasterTransferAck, GuildMasterTransferRequest};
use packets::agent::guild_union::UnionGuildChange;
use packets::Packet;

use super::codes::*;
use super::found::GUILD_OPTION;
use super::roster::{guild, guild_mut, guild_of, part_in_siege, player, tell, tell_one};
use super::union;
use crate::placed::options;
use crate::registrar::{Phases, Registrar};
use crate::talk;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(set_rights, Phases::GAME);
    r.handle(hand_over, Phases::GAME);
}

/// How many members may talk to the union, the master included.
const UNION_SPEAKERS: usize = 12;

/// 0x7104. Who is named and is no member is left out; a server of the original
/// takes such a request too [V capture, peer vSRO].
fn set_rights(
    world: &mut World,
    session: SessionId,
    request: GuildPermissionUpdateRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let outcome = mastered_by(world, uid)
        .and_then(|(number, master)| grant(world, number, master, request.changes));
    let answer = GuildPermissionUpdateAck::of(outcome);
    world.send(session, Packet::GuildPermissionUpdateAck(answer));
    Ok(())
}

/// The number of the guild the character `uid` is the master of, and its place
/// in it.
pub(super) fn mastered_by(world: &World, uid: u32) -> Result<(u32, usize), u16> {
    let (number, place) = guild_of(world, uid).ok_or(NOT_IN_A_GUILD)?;
    let is_master = guild(world, number).is_master(place);
    is_master
        .then_some((number, place))
        .ok_or(PERMISSION_DENIED)
}

/// Each member that `changes` name hears of its own, then the master of all,
/// then all do [V capture, peer vSRO].
fn grant(
    world: &mut World,
    number: u32,
    master: usize,
    mut changes: Vec<GuildPermissionChange>,
) -> Result<(), u16> {
    let mut members = guild(world, number).members.clone();
    changes.retain(|change| {
        let member = members.iter_mut().find(|m| m.member_id == change.member_id);
        member.map(|m| m.permissions = change.permissions).is_some()
    });
    let speakers = members.iter().filter(|m| m.permissions().can_union_chat());
    if speakers.count() > UNION_SPEAKERS {
        return Err(UNION_CHAT_FULL);
    }
    let holder = guild(world, number).holder().map(|m| m.member_id);
    let holder = members.iter().find(|m| Some(m.member_id) == holder);
    if holder.is_some_and(|m| !m.permissions().can_use_storage()) {
        return Err(RIGHT_IN_USE);
    }
    if changes.is_empty() {
        return Ok(());
    }
    let master = members[master].member_id;
    guild_mut(world, number).members = members;
    let mut named = Vec::new();
    for change in &changes {
        let member_id = change.member_id;
        let change = GuildMemberChange::permissions(change.permissions);
        named.push((member_id, change.clone()));
        tell_one(world, member_id, GuildUpdate::Member { member_id, change });
    }
    let named = GuildMembersChange(named);
    tell_one(world, master, GuildUpdate::Members { changes: named });
    tell(world, number, GuildUpdate::Permissions { changes });
    Ok(())
}

/// 0x7103, near an NPC for guilds, without a talk.
fn hand_over(
    world: &mut World,
    session: SessionId,
    request: GuildMasterTransferRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let outcome = replace_master(world, uid, request);
    let answer = GuildMasterTransferAck::of(outcome);
    world.send(session, Packet::GuildMasterTransferAck(answer));
    Ok(())
}

/// A guild that elects a master is not handed over.
fn replace_master(
    world: &mut World,
    uid: u32,
    request: GuildMasterTransferRequest,
) -> Result<(), u16> {
    let npc = talk::near(world, uid, request.npc_unique_id);
    let offers = npc.is_ok_and(|npc| options(world.refdata(), npc.ref_id).contains(&GUILD_OPTION));
    if !offers {
        return Err(WRONG_NPC);
    }
    if request.member_id == player(world, uid).character.id {
        return Err(MASTER_ALREADY);
    }
    let (number, _) = mastered_by(world, uid)?;
    let guild = guild(world, number);
    if guild.election.is_some() {
        return Err(PERMISSION_DENIED);
    }
    if world.guild_in_war(number) {
        return Err(CANT_HAND_OVER_IN_SIEGE);
    }
    let mut ids = guild.members.iter().map(|m| m.member_id);
    let new = ids.position(|id| id == request.member_id);
    take_over(world, number, new.ok_or(NO_SUCH_MEMBER)?);
    Ok(())
}

/// The member at `new` is the master of the guild `number` from now on, and who was that has no
/// rights any more. All hear of the two, and the new master what rights the others have.
pub(super) fn take_over(world: &mut World, number: u32, new: usize) {
    let members = &mut guild_mut(world, number).members;
    let old = members.iter().position(GuildMember::is_master);
    let old = old.expect("a guild has a master");
    let roles = [
        (new, GUILD_CLASS_MASTER, GuildPermissions::MASTER),
        (old, GUILD_CLASS_MEMBER, 0),
    ];
    let roles = roles.map(|(place, class, permissions)| {
        let member = &mut members[place];
        member.class = class;
        member.permissions = permissions;
        member.fortress_position = part_in_siege(class);
        (member.member_id, GuildMemberChange::role(member))
    });
    let others = members.iter().filter(|m| !m.is_master());
    let rights = others.map(|m| (m.member_id, GuildMemberChange::permissions(m.permissions)));
    let rights = GuildMembersChange(rights.collect());
    let roles = GuildMembersChange(roles.to_vec());
    let (id, ref_id) = (members[new].member_id, members[new].model_id);
    let name = members[new].name.clone();
    tell(world, number, GuildUpdate::Members { changes: roles });
    tell_one(world, id, GuildUpdate::Members { changes: rights });
    union::tell_others(world, UnionGuildChange::master(number, name, ref_id));
}
