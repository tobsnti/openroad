//! The fortresses: which guild holds which one, and what stands in them ([`structures`]).
//! Whoever comes into the world is told of all of them, and everybody of one that a guild takes
//! (0x385F).
//!
//! Idea: the number of a guild is all that is kept of who holds a fortress. Its name, its master
//! and its union are asked for whenever a client is told ([`World::known_guild`]). So they are
//! never out of date, and a guild that is no more holds nothing. A fortress changes hands in
//! the war for them ([`war`]), or by the admin command `fortress`.

pub(crate) mod api;
mod build;
mod officers;
mod structures;
mod tables;
#[cfg(test)]
mod tests;
mod war;

use packets::agent::siege::{FortressStatus, SiegeUpdate};
use packets::Packet;

use crate::persist::Kept;
use crate::registrar::Registrar;
use crate::world::{SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.persist::<Holders>("siege", &[include_str!("migrations/0001_holders.sql")]);
    r.on_enter(tell_all);
    build::register(r);
    officers::register(r);
    structures::register(r);
    war::register(r);
}

/// By the fortresses' ids. One that nobody holds has no entry.
struct Holders(Kept<Holder>);

/// The number of the guild.
#[derive(Clone)]
struct Holder(u32);

/// The client is told of all fortresses, with the one of the character's own guild behind them:
/// when it comes into the world, and when somebody has taken one in the war, as only this says
/// how long that one is shut [F OpenVSRO, e404152d5] [V capture, peer vSRO: 117 times, held by
/// nobody].
fn tell_all(world: &mut World, uid: u32) {
    let ids = world.refdata().fortresses().iter().map(|row| row.id);
    let fortresses: Vec<FortressStatus> = ids.map(|id| status(world, id)).collect();
    let (Some(session), Some(_)) = (world.session_of(uid), fortresses.first()) else {
        return;
    };
    let guild = world.guild_of(uid);
    let own = fortresses.iter().find(|held| Some(held.guild_id) == guild);
    let list = SiegeUpdate::Fortresses {
        own_fortress: own.map_or(0, |held| held.fortress_id),
        // No applications and no taxes yet.
        phases: u8::from(war::is_on(world)),
        fortresses,
    };
    world.send(session, Packet::SiegeUpdate(list));
}

/// The guild of the character `uid`, which is in the game, holds the fortress from now on, and
/// everybody is told [F OpenVSRO, e404152d5]. Whether there is such a fortress and such a guild.
pub fn give(world: &mut World, fortress_id: u32, uid: u32) -> bool {
    let mut fortresses = world.refdata().fortresses().iter();
    let there = fortresses.any(|row| row.id == fortress_id);
    let (true, Some(guild)) = (there, world.guild_of(uid)) else {
        return false;
    };
    hold(world, fortress_id, guild);
    true
}

/// The guild with the number `guild` holds the fortress from now on, and everybody is told.
fn hold(world: &mut World, fortress_id: u32, guild: u32) {
    let holders = &mut world.state_mut::<Holders>().0;
    let before = holders.get(fortress_id).map(|holder| holder.0);
    holders.insert(fortress_id, Holder(guild));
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

fn tell_those_in(world: &mut World, fortress: u32, update: SiegeUpdate) {
    let sessions = those_in(world, fortress).filter_map(|uid| world.session_of(uid));
    let sessions: Vec<SessionId> = sessions.collect();
    world.broadcast(&sessions, Packet::SiegeUpdate(update));
}

/// Whether the character `uid` is in the guild that holds the fortress, or in its union.
fn defends(world: &World, uid: u32, fortress: u32) -> bool {
    let holder = world.state::<Holders>().0.get(fortress);
    let own = world.guild_of(uid);
    holder
        .zip(own)
        .is_some_and(|(holder, own)| kin(world, holder.0, own))
}

/// Whether two guilds, by their numbers, are one or in one union.
fn kin(world: &World, a: u32, b: u32) -> bool {
    let union = |guild| Some(world.known_guild(guild)?.union).filter(|union| *union != 0);
    a == b || union(a).is_some_and(|of| union(b) == Some(of))
}

/// The fortress and who holds it. No guild has a crest here yet, and none can write a greeting.
fn status(world: &World, fortress_id: u32) -> FortressStatus {
    let [closed_for, heart_guarded_for] = war::waits(world, fortress_id);
    let nobodys = FortressStatus {
        fortress_id,
        closed_for,
        heart_guarded_for,
        ..FortressStatus::default()
    };
    let Some(&Holder(guild_id)) = world.state::<Holders>().0.get(fortress_id) else {
        return nobodys;
    };
    let Some(guild) = world.known_guild(guild_id) else {
        return nobodys;
    };
    FortressStatus {
        guild: guild.name.to_owned(),
        guild_id,
        master: guild.master.to_owned(),
        union_id: guild.union,
        ..nobodys
    }
}
