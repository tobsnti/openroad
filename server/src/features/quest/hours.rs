//! The quests that a character has only some time for, and those that are given only to a few, and
//! only by day or only by night.
//!
//! Idea: how long a character has left is in its journal, and gets less only while that is in the
//! world. It starts with the quest, or with the piece that it asks for where that spoils. How many
//! took a quest is the world's, and nothing keeps it: all places are free when the part of the day
//! begins in which it is given, and when the server starts [F OpenVSRO, e404152d5].

use std::collections::btree_map::Entry;
use std::collections::BTreeMap;

use super::journal::{self, Journals};
use super::marks::look_again;
use super::tools::{find, tell};
use super::{abandon, quest};
use crate::clock;
use crate::quests::{Hours, Quest};
use crate::registrar::Registrar;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Given>();
    r.timer(Stage::Timers, tick);
    r.must_walk(must_walk);
}

const MINUTE: u64 = 60 * STEPS_PER_SECOND;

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
            match minutes {
                0 => run_out(world, uid, id),
                _ => journal::time_left(world, uid, id, Some(minutes)),
            }
        }
    }
}

/// Every character in the world has a minute less for its quests that have a limit. Gives those
/// that have none left, and those whose clients are told how many: the original does that every ten.
fn pass_minute(world: &mut World) -> Vec<(u32, u32, u32)> {
    let players = world.players().map(|(uid, p)| (uid, p.character.id));
    let players: Vec<(u32, u32)> = players.collect();
    let journals = &mut world.state_mut::<Journals>().0;
    let mut told = Vec::new();
    for (uid, character) in players {
        if journals.get(character).is_none_or(|j| j.left.is_empty()) {
            continue;
        }
        let left = journals.get_mut(character).map(|journal| &mut journal.left);
        for (id, minutes) in left.into_iter().flatten() {
            *minutes = minutes.saturating_sub(1);
            if minutes.is_multiple_of(10) {
                told.push((uid, *id, *minutes));
            }
        }
    }
    told
}

/// The quests that the character `uid` took and whose piece spoils, with that piece.
fn spoiling(world: &World, uid: u32) -> impl Iterator<Item = (&Quest, u32)> {
    let character = world.player(uid).map(|player| player.character.id);
    let journals = &world.state::<Journals>().0;
    let journal = character.and_then(|character| journals.get(character));
    let taken = journal.into_iter().flat_map(|journal| journal.taken.keys());
    let taken = taken.filter_map(move |id| quest(world, *id));
    let spoils = |quest: &&Quest| {
        let limit = quest.limit.as_ref();
        limit.is_some_and(|limit| limit.spoils.is_some())
    };
    taken.filter(spoils).flat_map(|quest| {
        let goals = journal::goals(quest);
        goals.filter_map(move |(_, goal)| Some((quest, goal.item()?)))
    })
}

/// The character `uid` has a piece of the item `ref_id`. If that spoils, the time for its quest
/// starts.
pub(super) fn found(world: &mut World, uid: u32, ref_id: u32) {
    let starts = spoiling(world, uid).find(|(_, piece)| *piece == ref_id);
    let starts = starts.and_then(|(quest, _)| Some((quest.id, quest.limit.as_ref()?.minutes)));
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

/// The character `uid` has no time left for the quest `id`, which goes like one that it gives up,
/// but its place in it stays taken.
fn run_out(world: &mut World, uid: u32, id: u32) {
    let limit = quest(world, id).and_then(|quest| quest.limit.clone());
    abandon::give_up(world, uid, id);
    if let Some(limit) = limit {
        if let Some(item) = limit.spoils {
            find(world, uid, item);
        }
        tell(world, uid, Some(limit.over));
    }
}
