//! The fortresses: which guild holds which one, and what stands in them ([`structures`]).
//! Whoever comes into the world is told of all of them, and everybody of one that a guild takes
//! (0x385F).
//!
//! Idea: the number of a guild is all that is kept of who holds a fortress. Its name, its master
//! and its union are asked for whenever a client is told ([`World::known_guild`]). So they are
//! never out of date, and a guild that is no more holds nothing. The war for the fortresses is
//! still to come: until then the admin command `fortress` gives one to a guild.

pub(crate) mod api;
mod structures;
mod tables;
#[cfg(test)]
mod tests;

use packets::agent::siege::{FortressStatus, SiegeUpdate};
use packets::Packet;

use crate::persist::Kept;
use crate::registrar::Registrar;
use crate::world::{SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.persist::<Holders>("siege", &[include_str!("migrations/0001_holders.sql")]);
    r.on_enter(enters);
    structures::register(r);
}

/// By the fortresses' ids. One that nobody holds has no entry.
struct Holders(Kept<Holder>);

/// The number of the guild.
#[derive(Clone)]
struct Holder(u32);

/// The client is told of all fortresses, with the one of the character's own guild behind them
/// [F OpenVSRO, e404152d5] [V capture, peer vSRO: 117 times, held by nobody].
fn enters(world: &mut World, uid: u32) {
    let ids = world.refdata().fortresses().iter().map(|row| row.id);
    let fortresses: Vec<FortressStatus> = ids.map(|id| status(world, id)).collect();
    let (Some(session), Some(_)) = (world.session_of(uid), fortresses.first()) else {
        return;
    };
    let guild = world.guild_of(uid);
    let own = fortresses.iter().find(|held| Some(held.guild_id) == guild);
    let list = SiegeUpdate::Fortresses {
        own_fortress: own.map_or(0, |held| held.fortress_id),
        // No war, no applications and no taxes yet.
        phases: 0,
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
    let holders = &mut world.state_mut::<Holders>().0;
    holders.insert(fortress_id, Holder(guild));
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
    let everyone: Vec<SessionId> = world.players().map(|(_, p)| p.session).collect();
    world.broadcast(&everyone, Packet::SiegeUpdate(taken));
    true
}

/// The fortress and who holds it. No guild has a crest here yet, and none can write a greeting.
fn status(world: &World, fortress_id: u32) -> FortressStatus {
    let nobodys = FortressStatus {
        fortress_id,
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
