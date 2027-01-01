//! The quests that a character has only some time for, and those that are given only to a few, and
//! only by day or only by night.
//!
//! Idea: how long a character has left is in its journal, and gets less only while that is in the
//! world. It starts with the quest, or with the piece that it asks for where that spoils or holds a
//! monster alive ([`Captive`]). When such a monster gets away the quest goes on, and the character
//! can catch another. How many took a quest is the world's, and nothing keeps it: all places are
//! free when the part of the day begins in which it is given, and when the server starts
//! [F OpenVSRO, e404152d5].

use std::collections::btree_map::Entry;
use std::collections::BTreeMap;

use super::gather::hand_in;
use super::journal::{self, Journals};
use super::marks::look_again;
use super::tools::{call, find, tell};
use super::{abandon, quest};
use crate::clock;
use crate::quests::{Captive, Hours, Quest};
use crate::registrar::Registrar;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Given>();
    r.timer(Stage::Timers, tick);
    r.must_walk(must_walk);
    r.on_interrupt(dies);
}

const MINUTE: u64 = 60 * STEPS_PER_SECOND;

/// How far from the character the guards of its captive come up, at least and at most
/// [F OpenVSRO, e404152d5].
const BESIDE: [f32; 2] = [0.0, 20.0];

/// How many characters have a place in each quest that has [`Quest::places`], by its number.
#[derive(Default)]
struct Given(BTreeMap<u32, u32>);

/// The part of the day at the `step`.
fn hours(step: u64) -> Hours {
    Hours::of(clock::game_time(step).1)
}

/// Whether it is the part of the day in which `quest` is given.
pub(super) fn is_given(world: &World, quest: &Quest) -> bool {
    let places = quest.places.as_ref();
    places.is_none_or(|places| places.hours == hours(world.steps()))
}

/// Whether all places in `quest` are taken.
pub(super) fn is_full(world: &World, quest: &Quest) -> bool {
    let given = world.state::<Given>().0.get(&quest.id);
    let given = given.copied().unwrap_or(0);
    let places = quest.places.as_ref();
    places.is_some_and(|places| given >= places.most)
}

/// A character took the quest `id`.
pub(super) fn take_place(world: &mut World, id: u32) {
    if quest(world, id).is_some_and(|quest| quest.places.is_some()) {
        *world.state_mut::<Given>().0.entry(id).or_default() += 1;
    }
}

/// A character gave the quest `id` up, and another can have its place.
pub(super) fn leave_place(world: &mut World, id: u32) {
    if let Some(given) = world.state_mut::<Given>().0.get_mut(&id) {
        *given = given.saturating_sub(1);
    }
}

fn tick(world: &mut World) {
    let step = world.steps();
    if hours(step) != hours(step.saturating_sub(1)) {
        world.state_mut::<Given>().0.clear();
        let players: Vec<u32> = world.players().map(|(uid, _)| uid).collect();
        for uid in players {
            look_again(world, uid);
        }
    }
    if step.is_multiple_of(MINUTE) {
        for (uid, id, minutes) in pass_minute(world) {
            let held = captive(world, uid, id);
            if let Some((_, captive)) = &held {
                guard(world, uid, captive);
            }
            match minutes {
                0 => run_out(world, uid, id, held),
                _ => has_left(world, uid, id, minutes, held),
            }
        }
    }
}

/// Every character in the world has a minute less for its quests that have a limit. Gives how many
/// it has now.
fn pass_minute(world: &mut World) -> Vec<(u32, u32, u32)> {
    let players = world.players().map(|(uid, p)| (uid, p.character.id));
    let players: Vec<(u32, u32)> = players.collect();
    let journals = &mut world.state_mut::<Journals>().0;
    let mut left_now = Vec::new();
    for (uid, character) in players {
        if journals.get(character).is_none_or(|j| j.left.is_empty()) {
            continue;
        }
        let left = journals.get_mut(character).map(|journal| &mut journal.left);
        for (id, minutes) in left.into_iter().flatten() {
            *minutes = minutes.saturating_sub(1);
            left_now.push((uid, *id, *minutes));
        }
    }
    left_now
}

/// The character `uid` has `minutes` left for the quest `id`, which its client is told every ten:
/// so does the original. What it `held` alive has words of its own for that.
fn has_left(world: &mut World, uid: u32, id: u32, minutes: u32, held: Option<(u32, Captive)>) {
    if minutes.is_multiple_of(10) {
        journal::time_left(world, uid, id, Some(minutes));
    }
    let text = held.and_then(|(_, captive)| match minutes {
        10 => Some(captive.ten),
        5 => Some(captive.five),
        _ => None,
    });
    tell(world, uid, text);
}

/// The quests that the character `uid` took.
fn taken(world: &World, uid: u32) -> impl Iterator<Item = &Quest> {
    let character = world.player(uid).map(|player| player.character.id);
    let journals = &world.state::<Journals>().0;
    let journal = character.and_then(|character| journals.get(character));
    let taken = journal.into_iter().flat_map(|journal| journal.taken.keys());
    taken.filter_map(move |id| quest(world, *id))
}

/// The quests that the character `uid` took and whose piece spoils, with that piece.
fn spoiling(world: &World, uid: u32) -> impl Iterator<Item = (&Quest, u32)> {
    let spoils = |quest: &&Quest| {
        let limit = quest.limit.as_ref();
        limit.is_some_and(|limit| limit.spoils.is_some())
    };
    taken(world, uid).filter(spoils).flat_map(|quest| {
        let goals = journal::goals(quest);
        goals.filter_map(move |(_, goal)| Some((quest, goal.item()?)))
    })
}

/// The pieces that hold a monster alive and that quests of the character `uid` ask for, with these.
fn captives(world: &World, uid: u32) -> impl Iterator<Item = (&Quest, u32, &Captive)> {
    taken(world, uid).flat_map(|quest| {
        let tools = quest.tools();
        tools.filter_map(move |tool| Some((quest, tool.piece, tool.captive.as_ref()?)))
    })
}

/// The one that the quest `id` asks the character `uid` for.
fn captive(world: &World, uid: u32, id: u32) -> Option<(u32, Captive)> {
    let mut its = captives(world, uid).filter(|(quest, ..)| quest.id == id);
    its.next()
        .map(|(_, piece, captive)| (piece, captive.clone()))
}

/// The character `uid` has a piece of the item `ref_id`. If that spoils or holds a monster, the
/// time for its quest starts.
pub(super) fn found(world: &mut World, uid: u32, ref_id: u32) {
    let spoils = spoiling(world, uid)
        .filter_map(|(quest, piece)| Some((quest.id, piece, quest.limit.as_ref()?.minutes)));
    let held = captives(world, uid).map(|(quest, piece, its)| (quest.id, piece, its.minutes));
    let starts = spoils.chain(held).find(|(_, piece, _)| *piece == ref_id);
    let starts = starts.map(|(id, _, minutes)| (id, minutes));
    let character = world.player(uid).map(|player| player.character.id);
    let (Some((id, minutes)), Some(character)) = (starts, character) else {
        return;
    };
    let journals = &mut world.state_mut::<Journals>().0;
    let journal = journals.get_mut(character);
    if let Some(Entry::Vacant(left)) = journal.map(|journal| journal.left.entry(id)) {
        left.insert(minutes);
        journal::time_left(world, uid, id, Some(minutes));
    }
}

/// Whether the character `uid` has a piece that spoils: that comes by no gate building, scroll or
/// call to who asks for it [F OpenVSRO, e404152d5].
fn must_walk(world: &World, uid: u32) -> bool {
    world.player(uid).is_some_and(|player| {
        let bag = &player.character.bag;
        spoiling(world, uid).any(|(_, piece)| journal::pieces(bag, piece) > 0)
    })
}

/// The character `uid` has no time left for the quest `id`. What it `held` alive gets away, or the
/// quest goes like one that it gives up, but its place in it stays taken.
fn run_out(world: &mut World, uid: u32, id: u32, held: Option<(u32, Captive)>) {
    if let Some((piece, captive)) = held {
        return get_away(world, uid, (id, piece), captive.over);
    }
    let limit = quest(world, id).and_then(|quest| quest.limit.clone());
    abandon::give_up(world, uid, id);
    if let Some(limit) = limit {
        if let Some(item) = limit.spoils {
            find(world, uid, item);
        }
        tell(world, uid, Some(limit.over));
    }
}

/// What the `captive` of the character `uid` has to guard it comes up, if it has something: not in
/// a town.
fn guard(world: &mut World, uid: u32, captive: &Captive) {
    let Some((guard, player)) = captive.guard.zip(world.player(uid)) else {
        return;
    };
    let here = player.character.position.region;
    if world.refdata().is_battlefield(here) {
        call(world, uid, &[(guard, 1)], BESIDE);
    }
}

/// The character `uid` died, whatever of, and every monster that it has alive gets away. Who only
/// asks to log out keeps it.
fn dies(world: &mut World, uid: u32) {
    let Some(player) = world.player(uid).filter(|player| player.dead) else {
        return;
    };
    let bag = &player.character.bag;
    let held = captives(world, uid).filter(|(_, piece, _)| journal::pieces(bag, *piece) > 0);
    let held = held.map(|(quest, piece, its)| (quest.id, piece, its.owner_died.clone()));
    for (quest, piece, why) in held.collect::<Vec<_>>() {
        get_away(world, uid, (quest, piece), why);
    }
}

/// The monster that the character `uid` has in the `piece` for a `quest` gets away, and the player
/// reads `why`. It can catch another.
fn get_away(world: &mut World, uid: u32, (quest, piece): (u32, u32), why: String) {
    let Some(player) = world.player(uid) else {
        return;
    };
    let character = player.character.id;
    let had = journal::pieces(&player.character.bag, piece);
    hand_in(world, uid, &[piece]);
    if let Some(journal) = world.state_mut::<Journals>().0.get_mut(character) {
        journal.left.remove(&quest);
    }
    journal::changed(world, uid, |goal, now| match goal.item() == Some(piece) {
        true => had,
        false => now,
    });
    journal::time_left(world, uid, quest, None);
    tell(world, uid, Some(why));
}
