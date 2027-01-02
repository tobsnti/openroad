//! The fortresses: which guild holds which one, and what stands in them ([`structures`]).
//! Whoever comes into the world is told of all of them, and everybody of one that a guild takes
//! (0x385F).
//!
//! Idea: the number of a guild is all that is kept of who holds a fortress. Its name, its master
//! and its union are asked for whenever a client is told ([`World::known_guild`]). So they are
//! never out of date, and a guild that is no more holds nothing. A fortress changes hands in
//! the war for them ([`war`]), or by the admin command `fortress`. The war comes when its plan
//! says ([`calendar`]), for the guilds that applied for it ([`applications`]), and whoever dies in
//! it comes back to its side ([`rise`]). Who kills enough of the others there gets a rank
//! ([`ranks`]). Who holds one has the taxes of its town ([`taxes`]),
//! and those who work in it once they are hired ([`helpers`]), and its guild puts guards into it
//! ([`guards`]), opens its cave ([`cave`]) and repairs what stands in it in a war ([`tools`]).

pub(crate) mod api;
mod applications;
mod auras;
mod blessing;
mod build;
mod calendar;
mod cave;
mod deeds;
mod flags;
mod forge;
mod greeting;
mod guards;
mod helpers;
mod officers;
mod portal;
mod ranks;
mod reward;
mod rise;
mod structures;
mod tables;
mod taxes;
#[cfg(test)]
mod tests;
mod tools;
mod upgrade;
mod war;
mod winch;

use packets::agent::siege::{FortressStatus, SiegeUpdate};
use packets::Packet;

use crate::persist::Kept;
use crate::registrar::{KnownGuild, Registrar, WarPart};
use crate::world::{SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.persist::<Holders>("siege", &[include_str!("migrations/0001_holders.sql")]);
    r.on_enter(tell_all);
    applications::register(r);
    build::register(r);
    calendar::register(r);
    cave::register(r);
    forge::register(r);
    greeting::register(r);
    guards::register(r);
    flags::register(r);
    auras::register(r);
    helpers::register(r);
    officers::register(r);
    portal::register(r);
    rise::register(r);
    structures::register(r);
    taxes::register(r);
    tools::register(r);
    war::register(r);
    ranks::register(r);
    deeds::register(r);
}

/// By the fortresses' ids. One that nobody holds has no entry.
struct Holders(Kept<Holder>);

/// The number of the guild.
#[derive(Clone)]
struct Holder(u32);

/// The client is told of all fortresses, with the one that the character's own guild holds, or
/// has applied for, behind them: when it comes into the world, and when somebody has taken one in
/// the war, as only this says how long that one is shut [F OpenVSRO, e404152d5] [V capture, peer
/// vSRO: 117 times, held by nobody].
fn tell_all(world: &mut World, uid: u32) {
    let ids = world.refdata().fortresses().iter().map(|row| row.id);
    let fortresses: Vec<FortressStatus> = ids.map(|id| status(world, id)).collect();
    let (Some(session), Some(_)) = (world.session_of(uid), fortresses.first()) else {
        return;
    };
    let guild = world.guild_of(uid);
    let held = fortresses.iter().find(|held| Some(held.guild_id) == guild);
    let applied = guild.and_then(|guild| applications::of(world, guild));
    let held = held.map(|held| held.fortress_id);
    let phases = u8::from(war::is_on(world))
        | u8::from(calendar::takes_applications(world)) << 1
        | u8::from(calendar::takes_taxes(world)) << 2;
    let list = SiegeUpdate::Fortresses {
        own_fortress: held.or(applied.map(|its| its.fortress)).unwrap_or(0),
        phases,
        fortresses,
    };
    world.send(session, Packet::SiegeUpdate(list));
}

/// The guild of the character `uid`, which is in the game, holds the fortress from now on, whose
/// structures stand as at first, and everybody is told [F OpenVSRO, e404152d5]. Whether there is
/// such a fortress and such a guild.
pub fn give(world: &mut World, fortress_id: u32, uid: u32) -> bool {
    let mut fortresses = world.refdata().fortresses().iter();
    let there = fortresses.any(|row| row.id == fortress_id);
    let (true, Some(guild)) = (there, world.guild_of(uid)) else {
        return false;
    };
    hold(world, fortress_id, guild);
    renew(world, fortress_id);
    true
}

/// A new holder has the fortress as at first.
fn renew(world: &mut World, fortress_id: u32) {
    structures::renew(world, fortress_id);
    forge::clear(world, fortress_id);
}

/// The guild with the number `guild` holds the fortress from now on, and everybody is told.
fn hold(world: &mut World, fortress_id: u32, guild: u32) {
    let holders = &mut world.state_mut::<Holders>().0;
    let before = holders.get(fortress_id).map(|holder| holder.0);
    holders.insert(fortress_id, Holder(guild));
    helpers::dismiss(world, fortress_id);
    guards::dismiss(world, fortress_id);
    greeting::wipe(world, fortress_id);
    announce(world, fortress_id);
    if let Some(before) = before.filter(|before| !holds(world, *before)) {
        officers::dismiss(world, before);
    }
}

/// Whether the guild with this number holds a fortress.
fn holds(world: &World, guild: u32) -> bool {
    let mut holders = world.state::<Holders>().0.iter();
    holders.any(|(_, holder)| holder.0 == guild)
}

/// The part of the guild with this number in the war. That another guild of its union has one
/// gives it none [F OpenVSRO, e404152d5].
fn part(world: &World, guild: u32) -> Option<WarPart> {
    let holds = holds(world, guild);
    let is_on = war::is_on(world);
    (holds || applications::of(world, guild).is_some()).then_some(WarPart { holds, is_on })
}

/// Everybody is told which guild has taken the fortress.
fn announce(world: &mut World, fortress_id: u32) {
    let held = status(world, fortress_id);
    let taken = SiegeUpdate::Taken {
        fortress_id,
        guild: held.guild,
        master: held.master,
        greeting: held.greeting,
        guild_id: held.guild_id,
        crest: held.crest,
        union_id: held.union_id,
        union_crest: held.union_crest,
    };
    tell_everybody(world, taken);
}

fn tell_everybody(world: &mut World, update: SiegeUpdate) {
    let everyone: Vec<SessionId> = world.players().map(|(_, p)| p.session).collect();
    world.broadcast(&everyone, Packet::SiegeUpdate(update));
}

/// The characters in the fortress.
fn those_in(world: &World, fortress: u32) -> impl Iterator<Item = u32> + '_ {
    let refdata = world.refdata();
    let is_in = move |region| refdata.fortress_at(region) == Some(fortress);
    let players = world.players();
    players.filter_map(move |(uid, p)| is_in(p.character.position.region).then_some(uid))
}

/// The fortress that the character `uid` is in.
fn fortress_of(world: &World, uid: u32) -> Option<u32> {
    let position = world.player(uid)?.character.position;
    world.refdata().fortress_at(position.region)
}

fn tell_those_in(world: &mut World, fortress: u32, update: SiegeUpdate) {
    let sessions = those_in(world, fortress).filter_map(|uid| world.session_of(uid));
    let sessions: Vec<SessionId> = sessions.collect();
    world.broadcast(&sessions, Packet::SiegeUpdate(update));
}

/// The number of the guild that holds the fortress.
fn holder(world: &World, fortress: u32) -> Option<u32> {
    let holder = world.state::<Holders>().0.get(fortress)?;
    Some(holder.0)
}

/// The guilds that defend the fortress: the one that holds it, and those of its union that have
/// applied for the war.
fn defenders(world: &World, fortress: u32) -> Vec<u32> {
    let Some(holder) = holder(world, fortress) else {
        return Vec::new();
    };
    let applied = applications::guilds(world, fortress);
    let allies = applied.filter(|guild| *guild != holder && kin(world, holder, *guild));
    std::iter::once(holder).chain(allies).collect()
}

/// Whether the guild of the character `uid` defends the fortress.
fn defends(world: &World, uid: u32, fortress: u32) -> bool {
    let own = world.guild_of(uid);
    own.is_some_and(|own| defenders(world, fortress).contains(&own))
}

/// Whether the character `uid` is the master of this guild.
fn leads(world: &World, uid: u32, guild: &KnownGuild) -> bool {
    let player = world.player(uid);
    player.is_some_and(|player| player.character.name == guild.master)
}

/// Whether two guilds, by their numbers, are one or in one union.
fn kin(world: &World, a: u32, b: u32) -> bool {
    let union = |guild| Some(world.known_guild(guild)?.union).filter(|union| *union != 0);
    a == b || union(a).is_some_and(|of| union(b) == Some(of))
}

/// Whether two characters are of one guild or of one union.
fn are_kin(world: &World, a: u32, b: u32) -> bool {
    match (world.guild_of(a), world.guild_of(b)) {
        (Some(a), Some(b)) => kin(world, a, b),
        _ => false,
    }
}

/// The fortress and who holds it.
fn status(world: &World, fortress_id: u32) -> FortressStatus {
    let [closed_for, heart_guarded_for] = war::waits(world, fortress_id);
    let nobodys = FortressStatus {
        fortress_id,
        closed_for,
        heart_guarded_for,
        ..FortressStatus::default()
    };
    let Some(guild_id) = holder(world, fortress_id) else {
        return nobodys;
    };
    let Some(guild) = world.known_guild(guild_id) else {
        return nobodys;
    };
    FortressStatus {
        guild: guild.name.to_owned(),
        guild_id,
        crest: guild.crest,
        master: guild.master.to_owned(),
        greeting: greeting::of(world, fortress_id),
        union_id: guild.union,
        union_crest: guild.union_crest,
        ..nobodys
    }
}
