//! What a member, its guild and those who see it are told while it comes and
//! goes, and who hears a line to the guild.

use bytes::Bytes;
use packets::agent::chat::chat_type;
use packets::agent::entity_spawn::{SpawnKind, SpawnedEntity};
use packets::agent::guild::{
    EntityGuild, GuildDataBegin, GuildDataBody, GuildDataEnd, GuildMemberChange, GuildUpdate,
};
use packets::agent::spawn_reader::GuildTag;
use packets::Packet;

use super::codes::NO_GUILD_TO_TALK_TO;
use super::roster::{self, guild, guild_mut, guild_of, player, tell};
use super::{crest, union, war};
use crate::clock::unix_now;
use crate::registrar::Registrar;
use crate::tick::Stage;
use crate::world::{Player, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.look(look);
    r.on_enter(enters);
    r.on_leave(leaves);
    r.channel(chat_type::GUILD, hearers);
    r.timer(Stage::Timers, tell_levels);
}

/// A character is in the game, by its login or a teleport, or it has just
/// joined. The client of a member is sent the whole record each time, and its
/// union and its wars behind it [F OpenVSRO, e404152d5] [V capture, peer vSRO: 16
/// logins without either]. The record fits one frame: 50 members and the longest
/// notice are about 5,000 bytes.
pub(super) fn enters(world: &mut World, uid: u32) {
    let player = player(world, uid);
    let (session, character) = (player.session, player.character.id);
    let Some((number, place)) = guild_of(world, uid) else {
        if let Some(how) = roster::missed(world, character) {
            world.send(session, Packet::GuildUpdate(how));
        }
        return;
    };
    let data = Bytes::from(guild(world, number).record(number, world.steps()));
    world.send(session, Packet::GuildDataBegin(GuildDataBegin));
    world.send(session, Packet::GuildDataBody(GuildDataBody { data }));
    world.send(session, Packet::GuildDataEnd(GuildDataEnd));
    if let Some(union) = guild(world, number).union {
        let union = union::record(world, union);
        world.send(session, Packet::UnionData(union));
    }
    if let Some(wars) = war::record(world, number) {
        world.send(session, Packet::GuildWarInfo(wars));
    }
    comes_in(world, uid, number, place);
}

/// The member at `place`, the character `uid`, is in the game: who sees it is
/// told its guild, and the members hear of it unless it was in the game before.
/// It hears that of itself too [V capture, peer vSRO].
pub(super) fn comes_in(world: &mut World, uid: u32, number: u32, place: usize) {
    let at_peace = war::at_peace(world, number);
    let union_crest = crest::of_union(world, number);
    let guild = guild_mut(world, number);
    let member = &mut guild.members[place];
    let was_offline = std::mem::replace(&mut member.is_offline, false);
    let member_id = member.member_id;
    if was_offline {
        guild.seen.insert(member_id, unix_now());
    }
    let shown = EntityGuild {
        entity_id: uid,
        guild_id: number,
        name: guild.name.clone(),
        nickname: member.nickname.clone(),
        crest: guild.crest.revision(),
        union_id: guild.union.unwrap_or(0),
        union_crest,
        fortress_position: member.fortress_position,
        at_peace,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::EntityGuild(shown));
    if was_offline {
        let change = GuildMemberChange::offline(false);
        tell(world, number, GuildUpdate::Member { member_id, change });
    }
}

/// A character leaves the world. A member that teleports is still in the game;
/// of one whose session ends the others hear that it is not.
fn leaves(world: &mut World, uid: u32) {
    if world.session_of(uid).is_some() {
        return;
    }
    let character = player(world, uid).character.id;
    roster::missed(world, character);
    let Some((number, place)) = guild_of(world, uid) else {
        return;
    };
    let guild = guild_mut(world, number);
    if std::mem::replace(&mut guild.members[place].is_offline, true) {
        return;
    }
    guild.seen.insert(character, unix_now());
    let change = GuildUpdate::Member {
        member_id: character,
        change: GuildMemberChange::offline(true),
    };
    tell(world, number, change);
}

/// Tells the guilds which of their members have another level since the last
/// step [F OpenVSRO, 3fd41c714].
fn tell_levels(world: &mut World) {
    let changed = |(uid, player): (u32, &Player)| {
        let (number, place) = guild_of(world, uid)?;
        let level = player.character.level;
        let told = guild(world, number).members[place].level;
        (level != told).then_some((number, place, level))
    };
    let changed: Vec<(u32, usize, u8)> = world.players().filter_map(changed).collect();
    for (number, place, level) in changed {
        let member = &mut guild_mut(world, number).members[place];
        member.level = level;
        let member_id = member.member_id;
        let change = GuildMemberChange::level(level);
        tell(world, number, GuildUpdate::Member { member_id, change });
    }
}

/// Adds its guild to how others are shown the character `uid`.
fn look(world: &World, uid: u32, shown: &mut SpawnedEntity) {
    let Some((number, place)) = guild_of(world, uid) else {
        return;
    };
    let guild = guild(world, number);
    let member = &guild.members[place];
    shown.guild = Some(GuildTag {
        name: guild.name.clone(),
        granted_nick: member.nickname.clone(),
    });
    if let SpawnKind::Player {
        guild_after_name,
        guild_tail,
        ..
    } = &mut shown.kind
    {
        *guild_after_name = number;
        guild_tail[..4].copy_from_slice(&guild.crest.revision().to_le_bytes());
        guild_tail[4..8].copy_from_slice(&guild.union.unwrap_or(0).to_le_bytes());
        guild_tail[8..12].copy_from_slice(&crest::of_union(world, number).to_le_bytes());
        let at_peace = war::at_peace(world, number);
        guild_tail[12..].copy_from_slice(&[at_peace, member.fortress_position]);
    }
}

/// Who hears a line of the character `uid` to its guild: the members that are
/// in the game. The code for who has none is that of a line to the union; what
/// the original gives here is not known [U].
fn hearers(world: &World, uid: u32) -> Result<Vec<SessionId>, u16> {
    let (number, _) = guild_of(world, uid).ok_or(NO_GUILD_TO_TALK_TO)?;
    Ok(roster::present(world, number))
}
