//! What each character has done in the war for a fortress: whom it killed in it, and how often it
//! died there. So many kills bring a rank (`siegefortressbattlerank.txt`), and a rank a buff for
//! some minutes.
//!
//! Idea: all of this is of one war and gone with it. A character keeps the rank it has got and the
//! step it got it in, as one kill brings one rank at most, and the buff runs from then on.
//! Nothing here casts that: [`earned`] says who has which one, and the buffs do the rest.
//!
//! All of it is the original's [F OpenVSRO, e404152d5]. **Stated deviations:** a companion kills
//! for its owner here, and for nobody there. A buff comes and goes within a second. And all
//! buffs end with the war, there only those of who is in the fortress then.

use std::collections::BTreeMap;

use packets::agent::ingame::CharacterDied;
use packets::agent::siege::{SiegeRank, SiegeUpdate};
use packets::Packet;

use super::{are_kin, fortress_of, those_in};
use crate::registrar::{Death, Registrar};
use crate::tick;
use crate::walk::distance;
use crate::world::{SessionId, World};

/// So far from who kills somebody the others of its party share in it.
const SHARED_WITHIN: f32 = 1000.0;

/// The skills of all ranks, from SKILL_FORT_ASSAULTING_SOILDER to SKILL_FORT_COMBAT_COMMANDER
/// [V PK2]. Which rank has which one, the user's data says.
static BUFFS: [u32; 6] = [21234, 21235, 21236, 21237, 21238, 21239];

pub(super) fn register(r: &mut Registrar) {
    r.state::<Records>();
    r.on_death(died);
    r.on_enter(come_in);
    r.earned_buffs(&BUFFS, earned);
}

/// By the ids of the characters in the store, as who leaves the game may come back into the war.
#[derive(Default)]
struct Records(BTreeMap<u32, Record>);

#[derive(Clone, Copy, Default)]
struct Record {
    kills: u32,
    deaths: u32,
    /// 0 for none.
    rank: u8,
    /// The step in which it got that rank.
    since: u64,
}

/// The war is over.
pub(super) fn forget(world: &mut World) {
    world.state_mut::<Records>().0.clear();
}

/// A character killed another in the war. Nobody else has a record of what it kills.
fn died(world: &mut World, death: Death) {
    let Death { uid, by, cause, .. } = death;
    if cause != CharacterDied::FORTRESS_WAR || world.player(by).is_none() {
        return;
    }
    let Some(fortress) = fortress_of(world, uid) else {
        return;
    };
    record_mut(world, uid).deaths += 1;
    tell(world, uid, fortress);
    for uid in sharers(world, by) {
        record_mut(world, uid).kills += 1;
        promote(world, uid, fortress);
        tell(world, uid, fortress);
    }
}

/// The character `by`, and those alive of its party around it.
pub(super) fn sharers(world: &World, by: u32) -> Vec<u32> {
    let own = world.player(by).expect("it is there").character.position;
    let is_near = |uid: &u32| {
        let other = world.player(*uid);
        other.is_some_and(|p| !p.dead && distance(own, p.character.position) <= SHARED_WITHIN)
    };
    let mut all = world.comrades(by);
    all.retain(|uid| *uid == by || is_near(uid));
    all
}

/// The character gets the next rank if it has killed enough for it, but no other by the same
/// kill. Its side in the fortress hears of the last rank there is, and of any other it alone.
fn promote(world: &mut World, uid: u32, fortress: u32) {
    let (now, ranks) = (world.steps(), &world.refdata().battle_ranks().0);
    let last = ranks.keys().next_back().copied();
    let Some(record) = record(world, uid) else {
        return;
    };
    let rank = record.rank + 1;
    let is_reached = |points| record.kills >= points;
    if !ranks.get(&rank).is_some_and(|row| is_reached(row.points)) {
        return;
    }
    let of_all = last == Some(rank);
    let hearers: Vec<u32> = if of_all {
        let inside = those_in(world, fortress);
        inside.filter(|other| are_kin(world, uid, *other)).collect()
    } else {
        vec![uid]
    };
    let hearers = hearers.iter().filter_map(|uid| world.session_of(*uid));
    let hearers: Vec<SessionId> = hearers.collect();
    let own = world.player(uid).filter(|_| of_all);
    let gained = SiegeRank {
        own: u8::from(!of_all),
        name: own.map(|player| player.character.name.clone()),
        rank,
    };
    let own = record_mut(world, uid);
    (own.rank, own.since) = (rank, now);
    let update = SiegeUpdate::Rank { gained };
    world.broadcast(&hearers, Packet::SiegeUpdate(update));
}

/// The buff of the rank that the character has, until its time is over.
fn earned(world: &World, uid: u32) -> &'static [u32] {
    let refdata = world.refdata();
    let runs = |skill: &u32| {
        let lasts = refdata.buff(*skill)?.dura_ms?;
        Some(world.steps() < record(world, uid)?.since + tick::steps(lasts))
    };
    let row = record(world, uid).and_then(|own| refdata.battle_ranks().0.get(&own.rank));
    let own = row.and_then(|row| BUFFS.iter().find(|skill| **skill == row.skill_id));
    let own = own.filter(|skill| runs(skill) == Some(true));
    own.map_or(&[], std::slice::from_ref)
}

/// Whoever comes into a fortress in the war hears what it has done in it, if that is anything.
fn come_in(world: &mut World, uid: u32) {
    if let Some(fortress) = fortress_of(world, uid) {
        tell(world, uid, fortress);
    }
}

fn tell(world: &mut World, uid: u32, fortress_id: u32) {
    let hearer = world.session_of(uid).zip(record(world, uid));
    if let Some((session, Record { kills, deaths, .. })) = hearer {
        let score = SiegeUpdate::Score {
            fortress_id,
            kills,
            deaths,
        };
        world.send(session, Packet::SiegeUpdate(score));
    }
}

fn record(world: &World, uid: u32) -> Option<Record> {
    let id = world.player(uid)?.character.id;
    world.state::<Records>().0.get(&id).copied()
}

/// The record of the character `uid`, who is in the game.
fn record_mut(world: &mut World, uid: u32) -> &mut Record {
    let id = world.player(uid).expect("it is in the game").character.id;
    world.state_mut::<Records>().0.entry(id).or_default()
}
