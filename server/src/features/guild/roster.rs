//! Who is in which guild. The members in the game are told of every change.

use std::collections::BTreeMap;

use packets::agent::guild::{
    EntityGuildRemove, GuildData, GuildMember, GuildMemberChange, GuildPermissions, GuildUpdate,
    GUILD_CLASS_MASTER, GUILD_CLASS_MEMBER,
};
use packets::agent::guild_union::{UnionGuildChange, UnionLoss};
use packets::Packet;

use super::codes::MEMBER_FULL;
use super::crest::{self, Crest};
use super::election::Election;
use super::history::Spending;
use super::level::Level;
use super::storage::Holder;
use super::war::{self, War};
use super::{penalty, union};
use crate::persist::tables::Known;
use crate::persist::Kept;
use crate::registrar::{KnownGuild, Registrar};
use crate::store::{Character, Storage};
use crate::world::{Player, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    let steps = &[
        include_str!("migrations/0001_guilds.sql"),
        include_str!("migrations/0002_notice.sql"),
        include_str!("migrations/0003_points.sql"),
        include_str!("migrations/0004_storage.sql"),
        include_str!("migrations/0005_union.sql"),
        include_str!("migrations/0006_nicknames.sql"),
        include_str!("migrations/0007_spendings.sql"),
        include_str!("migrations/0008_wars.sql"),
        include_str!("migrations/0009_war_records.sql"),
        include_str!("migrations/0010_last_seen.sql"),
        include_str!("migrations/0011_siege_posts.sql"),
        include_str!("migrations/0012_crests.sql"),
        include_str!("migrations/0013_mercenaries.sql"),
    ];
    r.persist::<Guilds>("guild", steps);
    r.guilds(|world, uid| Some(guild_of(world, uid)?.0), shown, set_post);
    r.guild_name(name_of);
}

/// The guilds by their number.
pub(super) struct Guilds {
    pub open: Kept<Guild>,
    /// The wars, by numbers of their own ([`super::war`]).
    pub wars: Kept<War>,
    /// The number of each member's guild, by the character's id in the store.
    pub of: BTreeMap<u32, u32>,
    /// How the last guild of a character ended for it whose client loaded a
    /// place then, by the character's id in the store ([`missed`]). Not stored.
    pub missed: BTreeMap<u32, GuildUpdate>,
}

#[derive(Clone)]
pub(super) struct Guild {
    pub name: String,
    pub level: u8,
    pub points: u32,
    /// The notice's title and its text.
    pub notice: String,
    pub message: String,
    pub members: Vec<GuildMember>,
    /// When a member came into the game last or left it, in Unix time, by the
    /// character's id in the store.
    pub seen: BTreeMap<u32, u64>,
    /// The election of another master, if one runs ([`super::election`]). Not stored.
    pub election: Option<Election>,
    pub storage: Storage,
    /// What the mercenaries are good at, bits of [`packets::agent::guild_mercenary`].
    pub mercenaries: u8,
    /// What the points went for, the last at the end ([`super::history`]).
    pub spent: Vec<Spending>,
    /// Who has the storage open. Not stored.
    pub open_to: Option<Holder>,
    /// The number of the union's master guild, which has its own number here
    /// ([`union`]).
    pub union: Option<u32>,
    /// The gold it has won in wars and its master has not fetched.
    pub prize: u32,
    pub crest: Crest,
    /// The crest of the union that it is the master guild of.
    pub union_crest: Crest,
}

/// [`GuildMember::fortress_position`] of the master.
const COMMANDER: u8 = 1;

/// The number of the guild the character `uid` is in, and its place in it.
pub(super) fn guild_of(world: &World, uid: u32) -> Option<(u32, usize)> {
    place_of(world, world.player(uid)?.character.id)
}

/// [`guild_of`] by the character's id in the store: it need not be in the game.
pub(super) fn place_of(world: &World, character: u32) -> Option<(u32, usize)> {
    let number = *world.state::<Guilds>().of.get(&character)?;
    let mut members = guild(world, number).members.iter();
    let place = members.position(|m| m.member_id == character)?;
    Some((number, place))
}

/// The guild with the number `number`, which [`guild_of`] gave.
pub(super) fn guild(world: &World, number: u32) -> &Guild {
    let open = &world.state::<Guilds>().open;
    open.get(number).expect("the guild is open")
}

pub(super) fn guild_mut(world: &mut World, number: u32) -> &mut Guild {
    let open = &mut world.state_mut::<Guilds>().open;
    open.get_mut(number).expect("the guild is open")
}

/// For [`Registrar::member_class`]. `character` is its id in the store.
pub(super) fn class(world: &World, character: u32) -> u8 {
    match place_of(world, character) {
        None => 0,
        Some((number, place)) if guild(world, number).is_master(place) => 2,
        Some(_) => 1,
    }
}

/// For [`Registrar::guilds`].
fn shown(world: &World, number: u32) -> Option<KnownGuild<'_>> {
    let guild = world.state::<Guilds>().open.get(number)?;
    let master = guild.members.iter().find(|member| member.is_master())?;
    Some(KnownGuild {
        name: &guild.name,
        level: guild.level,
        master: &master.name,
        crest: guild.crest.revision(),
        union: guild.union.unwrap_or(0),
        union_crest: crest::of_union(world, number),
        members: &guild.members,
    })
}

/// For [`Registrar::guilds`]. The members in the game hear of it.
fn set_post(world: &mut World, number: u32, character: u32, post: u8) {
    let members = &mut guild_mut(world, number).members;
    let Some(member) = members.iter_mut().find(|m| m.member_id == character) else {
        return;
    };
    member.fortress_position = post;
    let change = GuildMemberChange::post(post);
    let member_id = character;
    tell(world, number, GuildUpdate::Member { member_id, change });
}

/// For [`Registrar::guild_name`]. `character` is its id in the store.
fn name_of(world: &World, character: u32) -> &str {
    let number = world.state::<Guilds>().of.get(&character);
    number.map_or("", |number| &guild(world, *number).name)
}

/// The number of the guild with this name, in small letters or capital ones. That the
/// case makes no difference is ours [U].
pub(super) fn named(world: &World, name: &str) -> Option<u32> {
    let mut open = world.state::<Guilds>().open.iter();
    let guild = open.find(|(_, guild)| guild.name.eq_ignore_ascii_case(name));
    guild.map(|(number, _)| number)
}

/// The character `uid` founds the guild `name` and is its master; the guild's
/// number. It starts at level 1 [F OpenVSRO, 3fd41c714].
pub(super) fn found(world: &mut World, uid: u32, name: String) -> u32 {
    let (id, who) = known(&player(world, uid).character);
    let master = member(id, who, GUILD_CLASS_MASTER, GuildPermissions::MASTER);
    let number = world.next_number("guild");
    let guilds = world.state_mut::<Guilds>();
    guilds.of.insert(id, number);
    let guild = Guild {
        name,
        level: 1,
        points: 0,
        notice: String::new(),
        message: String::new(),
        members: vec![master],
        seen: BTreeMap::new(),
        election: None,
        storage: Storage::default(),
        mercenaries: 0,
        spent: Vec::new(),
        open_to: None,
        union: None,
        prize: 0,
        crest: Crest::default(),
        union_crest: Crest::default(),
    };
    guilds.open.insert(number, guild);
    number
}

/// The character `uid` becomes a member of the guild `number`, without rights.
/// The others hear it [F OpenVSRO, 3fd41c714].
pub(super) fn join(world: &mut World, number: u32, uid: u32) {
    let (id, who) = known(&player(world, uid).character);
    let member = member(id, who, GUILD_CLASS_MEMBER, 0);
    let joined = GuildUpdate::Joined {
        member: member.clone(),
    };
    tell(world, number, joined);
    world.state_mut::<Guilds>().of.insert(id, number);
    guild_mut(world, number).members.push(member);
    tell_count(world, number);
}

/// The member at `place` of the guild `number` goes, for `reason`
/// ([`packets::agent::guild::GUILD_LEFT`]). All hear it, the member too, which
/// has the penalty from now on [F OpenVSRO, 3fd41c714].
pub(super) fn leave(world: &mut World, number: u32, place: usize, reason: u8) {
    let member_id = guild(world, number).members[place].member_id;
    let left = GuildUpdate::Left { member_id, reason };
    tell(world, number, left.clone());
    let guild = guild_mut(world, number);
    let member = guild.members.remove(place);
    guild.seen.remove(&member_id);
    let_go(world, &member, left);
    penalty::impose(world, member_id);
    tell_count(world, number);
}

/// The union of the guild `number` hears how many members it has now.
fn tell_count(world: &mut World, number: u32) {
    let count = guild(world, number).members.len() as u8;
    union::tell_others(world, UnionGuildChange::member_count(number, count));
}

/// The guild `number` is no more, and all its members hear it, after it has left
/// its union [F OpenVSRO, 3fd41c714]. No guild at war is disbanded, but one can end with
/// its master.
pub(super) fn disband(world: &mut World, number: u32) {
    war::lose_all(world, number);
    union::part(world, number, UnionLoss::Left { guild_id: number });
    tell(world, number, GuildUpdate::Disbanded);
    let guild = world.state_mut::<Guilds>().open.remove(number);
    for member in guild.expect("the guild is open").members {
        let_go(world, &member, GuildUpdate::Disbanded);
    }
}

/// `member` is in no guild any more, and who sees it is told so. `how` was told
/// to the members in the game; one that teleports takes no frame, and gets it
/// when it is back.
fn let_go(world: &mut World, member: &GuildMember, how: GuildUpdate) {
    let character = member.member_id;
    if let Some(entity_id) = uid_of(world, character) {
        let observers = world.observers(entity_id);
        let gone = EntityGuildRemove { entity_id };
        world.broadcast(&observers, Packet::EntityGuildRemove(gone));
    } else if !member.is_offline {
        world.state_mut::<Guilds>().missed.insert(character, how);
    }
    world.state_mut::<Guilds>().of.remove(&character);
}

/// How the character lost its guild while its client loaded a place, if it did.
/// It is given once.
pub(super) fn missed(world: &mut World, character: u32) -> Option<GuildUpdate> {
    world.state_mut::<Guilds>().missed.remove(&character)
}

/// The unique id of the character, if it is in the game.
pub(super) fn uid_of(world: &World, character: u32) -> Option<u32> {
    let mut players = world.players().map(|(uid, p)| (uid, p.character.id));
    players.find(|(_, id)| *id == character).map(|(uid, _)| uid)
}

/// The id of the character in the store, and what its guild shows of it.
fn known(c: &Character) -> (u32, Known) {
    (c.id, Known::of(c))
}

/// The character with the id `id` as a member that is not in the game.
pub(super) fn member(id: u32, who: Known, class: u8, permissions: u32) -> GuildMember {
    GuildMember {
        member_id: id,
        name: who.name,
        class,
        level: who.level,
        guild_points: 0,
        permissions,
        contribution: 0,
        war_kills: 0,
        war_deaths: 0,
        nickname: String::new(),
        model_id: who.ref_id,
        fortress_position: part_in_siege(class),
        is_offline: true,
    }
}

/// [`GuildMember::fortress_position`] of a member of this class.
pub(super) fn part_in_siege(class: u8) -> u8 {
    match class {
        GUILD_CLASS_MASTER => COMMANDER,
        _ => 0,
    }
}

/// The sessions of the members that are in the game. The client of one that
/// teleports takes no frame, and is sent the whole record when it is back.
pub(super) fn present(world: &World, number: u32) -> Vec<SessionId> {
    let members = here(world, number);
    members.map(|(_, player)| player.session).collect()
}

/// The members of the guild `number` that are in the game, by unique id.
pub(super) fn here(world: &World, number: u32) -> impl Iterator<Item = (u32, &Player)> {
    let of = &world.state::<Guilds>().of;
    let players = world.players();
    players.filter(move |(_, p)| of.get(&p.character.id) == Some(&number))
}

/// Sends `update` to the members that are in the game.
pub(super) fn tell(world: &mut World, number: u32, update: GuildUpdate) {
    let sessions = present(world, number);
    world.broadcast(&sessions, Packet::GuildUpdate(update));
}

/// Sends `update` to this member alone, if it is in the game. `character` is its
/// id in the store.
pub(super) fn tell_one(world: &mut World, character: u32, update: GuildUpdate) {
    if let Some(uid) = uid_of(world, character) {
        let session = player(world, uid).session;
        world.send(session, Packet::GuildUpdate(update));
    }
}

pub(super) fn player(world: &World, uid: u32) -> &Player {
    let player = world.player(uid);
    player.expect("a character in the game has a player")
}

impl Guild {
    /// Whether the member at `place` is the master.
    pub fn is_master(&self, place: usize) -> bool {
        self.members[place].is_master()
    }

    pub fn master(&self) -> &GuildMember {
        let master = self.members.iter().find(|m| m.is_master());
        master.expect("a guild has a master")
    }

    /// What the member at `place` may do.
    pub fn rights(&self, place: usize) -> GuildPermissions {
        self.members[place].permissions()
    }

    /// Whether one more may come in, or the code of a full guild.
    pub fn room(&self) -> Result<(), u16> {
        let room = Level::of(self.level).members;
        (self.members.len() < room).then_some(()).ok_or(MEMBER_FULL)
    }

    /// The whole guild as the wire has it at `step`. No mercenaries yet.
    pub fn record(&self, number: u32, step: u64) -> GuildData {
        let election = self.election.iter();
        GuildData {
            guild_id: number,
            name: self.name.clone(),
            level: self.level,
            guild_points: self.points,
            notice: self.notice.clone(),
            message: self.message.clone(),
            crest: self.crest.revision(),
            mercenary_attr: self.mercenaries,
            member_count: self.members.len() as u8,
            members: self.members.clone(),
            elections: election.map(|e| e.shown(number, step)).collect(),
        }
    }
}
