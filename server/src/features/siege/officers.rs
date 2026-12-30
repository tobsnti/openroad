//! The posts that the members of a guild have in the war for a fortress: its master gives and
//! takes them (0x70FF), and the guild keeps them. The checks, their order, their codes and how
//! many members have a post are the original's [F OpenVSRO, e404152d5].

use packets::agent::guild_war::{
    SiegeAuthorityUpdate, SiegeAuthorityUpdateAck, SiegeAuthorityUpdateRequest, SiegePost,
};
use packets::Packet;

use super::{holds, leads};
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

/// The master's post, and no one else's.
const COMMANDER: u8 = 0x01;
const DEPUTY: u8 = 0x02;
/// The administrators of the war, of the production and of the training. Only a guild that
/// holds a fortress has them.
const ADMINISTRATORS: [u8; 3] = [0x04, 0x08, 0x10];
const ENGINEER: u8 = 0x20;

/// Ours for what is no post. The original gives a member any number that it is sent.
const NO_SUCH_POST: u16 = 2;
const NO_SUCH_MEMBER: u16 = 3;
const NO_GUILD: u16 = 0x4C0D;
const NOT_THE_MASTER: u16 = 0x4C1E;
const THE_COMMANDER: u16 = 0x4C58;
const ALL_GIVEN: u16 = 0x4C59;
const HAS_A_POST: u16 = 0x4C5A;
const NO_FORTRESS: u16 = 0x4C5B;
const HAS_NO_POST: u16 = 0x4C5C;
const AT_WAR: u16 = 0x4C5D;

pub(super) fn register(r: &mut Registrar) {
    r.handle(give_post, Phases::GAME);
}

/// 0x70FF. The post 0 takes the member's away.
fn give_post(
    world: &mut World,
    session: SessionId,
    request: SiegeAuthorityUpdateRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let SiegeAuthorityUpdateRequest { char_id, authority } = request;
    let given = may_give(world, uid, char_id, authority);
    let post = given.map(|guild_id| SiegePost {
        guild_id,
        char_id,
        authority,
    });
    let answer = SiegeAuthorityUpdateAck::of(post);
    world.send(session, Packet::SiegeAuthorityUpdateAck(answer));
    if let Ok(guild_id) = given {
        appoint(world, guild_id, char_id, authority);
    }
    Ok(())
}

/// The bits of the posts that the character `uid` has in its guild; `None` without a guild.
pub(super) fn post_of(world: &World, uid: u32) -> Option<u8> {
    let member_id = world.player(uid)?.character.id;
    let guild = world.known_guild(world.guild_of(uid)?)?;
    let member = guild.members.iter().find(|m| m.member_id == member_id)?;
    Some(member.fortress_position)
}

/// The number of the guild whose master the character `uid` is, if its member `character` can
/// have this post, or lose the one it has if `post` is 0.
fn may_give(world: &World, uid: u32, character: u32, post: u8) -> Result<u32, u16> {
    let number = world.guild_of(uid).ok_or(NO_GUILD)?;
    let guild = world.known_guild(number).ok_or(NO_GUILD)?;
    if !leads(world, uid, &guild) {
        return Err(NOT_THE_MASTER);
    }
    if world.guild_in_war(number) {
        return Err(AT_WAR);
    }
    let members = guild.members;
    let has_fortress = holds(world, number);
    let member = members.iter().find(|member| member.member_id == character);
    let places = match (post, member.ok_or(NO_SUCH_MEMBER)?.fortress_position) {
        (0, 0) => return Err(HAS_NO_POST),
        (0, COMMANDER) => return Err(THE_COMMANDER),
        (0, _) => return Ok(number),
        (_, 1..) => return Err(HAS_A_POST),
        (COMMANDER, _) => return Err(THE_COMMANDER),
        (DEPUTY, _) => 4,
        (ENGINEER, _) => 10,
        _ if !ADMINISTRATORS.contains(&post) => return Err(NO_SUCH_POST),
        _ if !has_fortress => return Err(NO_FORTRESS),
        _ => 1,
    };
    let given = members.iter().filter(|m| m.fortress_position == post);
    (given.count() < places).then_some(number).ok_or(ALL_GIVEN)
}

/// The member has the post from now on, none if it is 0. The guild hears of it, and everybody
/// who sees the member.
fn appoint(world: &mut World, guild_id: u32, char_id: u32, authority: u8) {
    world.set_siege_post(guild_id, char_id, authority);
    let there = world.uid_of(char_id);
    let Some((uid, player)) = there.and_then(|uid| Some((uid, world.player(uid)?))) else {
        return;
    };
    let shown = SiegeAuthorityUpdate {
        guild_id,
        name: player.character.name.clone(),
        authority,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::SiegeAuthorityUpdate(shown));
}

/// The guild holds no fortress any more, so it has no administrators.
pub(super) fn dismiss(world: &mut World, guild_id: u32) {
    let members = world.known_guild(guild_id).map_or(&[][..], |g| g.members);
    let of_fortress = members
        .iter()
        .filter(|m| ADMINISTRATORS.contains(&m.fortress_position));
    let gone: Vec<u32> = of_fortress.map(|m| m.member_id).collect();
    for char_id in gone {
        appoint(world, guild_id, char_id, 0);
    }
}
