//! Who is in which guild. The members in the game are told of every change.

use std::collections::BTreeMap;

use packets::agent::guild::{
    EntityGuildRemove, GuildData, GuildMember, GuildPermissions, GuildUpdate, GUILD_CLASS_MASTER,
    GUILD_CLASS_MEMBER,
};
use packets::Packet;

use crate::registrar::Registrar;
use crate::store::Character;
use crate::world::{Player, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Guilds>();
}

/// The guilds by their number, which counts up from 1.
#[derive(Default)]
struct Guilds {
    last: u32,
    open: BTreeMap<u32, Guild>,
    /// The number of each member's guild, by the character's id in the store.
    of: BTreeMap<u32, u32>,
}

pub(super) struct Guild {
    pub name: String,
    level: u8,
    points: u32,
    pub members: Vec<GuildMember>,
}

/// [`GuildMember::fortress_position`] of the master.
const COMMANDER: u8 = 1;

/// The number of the guild the character `uid` is in, and its place in it.
pub(super) fn guild_of(world: &World, uid: u32) -> Option<(u32, usize)> {
    let character = world.player(uid)?.character.id;
    let number = *world.state::<Guilds>().of.get(&character)?;
    let mut members = guild(world, number).members.iter();
    let place = members.position(|m| m.member_id == character)?;
    Some((number, place))
}

/// The guild with the number `number`, which [`guild_of`] gave.
pub(super) fn guild(world: &World, number: u32) -> &Guild {
    let open = &world.state::<Guilds>().open;
    open.get(&number).expect("the guild is open")
}

pub(super) fn guild_mut(world: &mut World, number: u32) -> &mut Guild {
    let open = &mut world.state_mut::<Guilds>().open;
    open.get_mut(&number).expect("the guild is open")
}

/// The name of the guild the character is in, empty without one. `character` is
/// its id in the store.
pub(crate) fn name_of(world: &World, character: u32) -> &str {
    let number = world.state::<Guilds>().of.get(&character);
    number.map_or("", |number| &guild(world, *number).name)
}

/// Whether a guild has this name, in small letters or capital ones. That the
/// case makes no difference is ours [U].
pub(super) fn name_taken(world: &World, name: &str) -> bool {
    let mut open = world.state::<Guilds>().open.values();
    open.any(|guild| guild.name.eq_ignore_ascii_case(name))
}

/// The character `uid` founds the guild `name` and is its master; the guild's
/// number. It starts at level 1 [F OpenVSRO, 3fd41c714].
pub(super) fn found(world: &mut World, uid: u32, name: String) -> u32 {
    let master = GuildMember {
        class: GUILD_CLASS_MASTER,
        permissions: GuildPermissions::MASTER,
        fortress_position: COMMANDER,
        ..member(&player(world, uid).character)
    };
    let guilds = world.state_mut::<Guilds>();
    guilds.last += 1;
    let number = guilds.last;
    guilds.of.insert(master.member_id, number);
    let guild = Guild {
        name,
        level: 1,
        points: 0,
        members: vec![master],
    };
    guilds.open.insert(number, guild);
    number
}

/// The guild `number` is no more: its members hear it, and who sees one of them
/// sees no guild [F OpenVSRO, 3fd41c714].
pub(super) fn disband(world: &mut World, number: u32) {
    tell(world, number, GuildUpdate::Disbanded);
    let guild = world.state_mut::<Guilds>().open.remove(&number);
    for member in guild.expect("the guild is open").members {
        let_go(world, member.member_id);
    }
}

/// The character is in no guild any more, and who sees it is told so.
fn let_go(world: &mut World, character: u32) {
    if let Some(entity_id) = uid_of(world, character) {
        let observers = world.observers(entity_id);
        let gone = EntityGuildRemove { entity_id };
        world.broadcast(&observers, Packet::EntityGuildRemove(gone));
    }
    world.state_mut::<Guilds>().of.remove(&character);
}

/// The unique id of the character, if it is in the game.
fn uid_of(world: &World, character: u32) -> Option<u32> {
    let mut players = world.players().map(|(uid, p)| (uid, p.character.id));
    players.find(|(_, id)| *id == character).map(|(uid, _)| uid)
}

/// The character as a member without rights that is not in the game.
fn member(c: &Character) -> GuildMember {
    GuildMember {
        member_id: c.id,
        name: c.name.clone(),
        class: GUILD_CLASS_MEMBER,
        level: c.level,
        guild_points: 0,
        permissions: 0,
        contribution: 0,
        war_kills: 0,
        war_deaths: 0,
        nickname: String::new(),
        model_id: c.ref_id,
        fortress_position: 0,
        is_offline: true,
    }
}

/// The sessions of the members that are in the game. The client of one that
/// teleports takes no frame, and is sent the whole record when it is back.
pub(super) fn present(world: &World, number: u32) -> Vec<SessionId> {
    let of = &world.state::<Guilds>().of;
    let members = world
        .players()
        .filter(|(_, p)| of.get(&p.character.id) == Some(&number));
    members.map(|(_, player)| player.session).collect()
}

/// Sends `update` to the members that are in the game.
pub(super) fn tell(world: &mut World, number: u32, update: GuildUpdate) {
    let sessions = present(world, number);
    world.broadcast(&sessions, Packet::GuildUpdate(update));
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

    /// The whole guild as the wire has it. No notice, crest or mercenaries yet.
    pub fn record(&self, number: u32) -> GuildData {
        GuildData {
            guild_id: number,
            name: self.name.clone(),
            level: self.level,
            guild_points: self.points,
            notice: String::new(),
            message: String::new(),
            crest: 0,
            mercenary_attr: 0,
            member_count: self.members.len() as u8,
            members: self.members.clone(),
            candidates: Vec::new(),
        }
    }
}
