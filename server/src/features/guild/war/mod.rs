//! Wars between two guilds. The master of one declares it and the master of the other
//! takes it on, and both lay down the same gold ([`declare`]). From then on their members
//! are enemies, and who kills one of the others brings its guild points ([`fight`]). Once
//! the war is over ([`end`]), the winner gets the gold of both ([`prize`])
//! [F OpenVSRO, e404152d5].
//!
//! Idea: a war is one record with two sides, and no guild has a list of its own. Whose
//! wars are asked for, all are looked through: there are few.

mod declare;
mod end;
mod fight;
mod prize;

use packets::agent::guild_war::{
    GuildRelationUpdate, GuildWar, GuildWarEntry, GuildWarInfo, GUILD_WAR_ENDLESS,
};
use packets::Packet;

pub(super) use self::end::lose_all;
use super::roster::{guild, guild_of, here, Guilds};
use crate::clock::unix_now;
use crate::registrar::Registrar;
use crate::world::{SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    declare::register(r);
    fight::register(r);
    end::register(r);
    prize::register(r);
    r.bars_match(|world, uid| {
        let guild = guild_of(world, uid);
        guild.is_some_and(|(number, _)| is_at_war(world, number))
    });
}

/// Gold of a war in the item log, with the original's numbers
/// [F OpenVSRO, e404152d5].
const STAKE: u8 = 10;
const PRIZE: u8 = 11;

#[derive(Clone)]
pub(super) struct War {
    /// The guild that declared it, and the one that took it on.
    pub guilds: [u32; 2],
    /// What the members of each have won.
    pub points: [u32; 2],
    /// The place in [`GUILD_WAR_GOALS`](packets::agent::guild_war::GUILD_WAR_GOALS) of
    /// the points that win the war at once.
    pub goal: u8,
    /// What both laid down.
    pub prize: u32,
    /// In Unix time, if it has an end.
    pub ends: Option<u64>,
    /// Who wins because the other guild gave up, and the step the war is over then.
    /// Not stored.
    pub given_up: Option<(u32, u64)>,
}

impl War {
    /// The guild that the guild `number` fights in it.
    fn enemy_of(&self, number: u32) -> u32 {
        let [declarer, defender] = self.guilds;
        if number == declarer {
            defender
        } else {
            declarer
        }
    }

    /// `None` without an end.
    fn seconds_left(&self) -> Option<u32> {
        let left = self.ends?.saturating_sub(unix_now());
        Some(u32::try_from(left).unwrap_or(u32::MAX))
    }
}

/// The wars of the guild `number`, by their own numbers.
fn wars(world: &World, number: u32) -> impl Iterator<Item = (u32, &War)> {
    let all = world.state::<Guilds>().wars.iter();
    all.filter(move |(_, war)| war.guilds.contains(&number))
}

/// The number of the war that the two guilds fight against each other.
fn between(world: &World, number: u32, other: u32) -> Option<u32> {
    let mut wars = wars(world, number);
    let war = wars.find(|(_, war)| war.enemy_of(number) == other);
    war.map(|(id, _)| id)
}

pub(super) fn are_enemies(world: &World, number: u32, other: u32) -> bool {
    between(world, number, other).is_some()
}

/// Whether the guild `number` is at war with another.
pub(super) fn is_at_war(world: &World, number: u32) -> bool {
    wars(world, number).next().is_some()
}

/// [`EntityGuild::at_peace`](packets::agent::guild::EntityGuild) of the guild `number`.
pub(super) fn at_peace(world: &World, number: u32) -> u8 {
    u8::from(!is_at_war(world, number))
}

/// The wars of the guild `number` for a member that comes in, if there are any.
pub(super) fn record(world: &World, number: u32) -> Option<GuildWarInfo> {
    let wars = wars(world, number);
    let entry = |(id, war)| GuildWarEntry(Some(shown(world, id, war, number)));
    let wars: Vec<GuildWarEntry> = wars.map(entry).collect();
    (!wars.is_empty()).then_some(GuildWarInfo { wars })
}

/// The war `id` as the members of the guild `number` are shown it.
fn shown(world: &World, id: u32, war: &War, number: u32) -> GuildWar {
    let ([declarer, defender], points) = (war.guilds, war.points);
    GuildWar {
        war_id: id,
        seconds_left: war.seconds_left().unwrap_or(GUILD_WAR_ENDLESS),
        goal: war.goal,
        prize: war.prize,
        declarer,
        defender,
        declarer_points: points[0],
        defender_points: points[1],
        enemy: guild(world, war.enemy_of(number)).name.clone(),
    }
}

/// Whoever sees a member of the guild `number` hears whether it fights any other. The
/// original tells it each of them once for every member it sees.
fn tell_peace(world: &mut World, number: u32) {
    let members = here(world, number);
    let observers = members.flat_map(|(uid, _)| world.observers(uid));
    let mut sessions: Vec<SessionId> = observers.collect();
    sessions.sort_unstable();
    sessions.dedup();
    let told = GuildRelationUpdate {
        at_peace: at_peace(world, number),
        guild_id: number,
    };
    world.broadcast(&sessions, Packet::GuildRelationUpdate(told));
}
