//! The way of a quest to an NPC that hears of it, takes something from the character
//! or gives it something.

use packets::agent::quest::QuestNotice;

use super::gather::{hand_in, lose};
use super::journal::{self, DONE};
use super::talk::{self, Matter};
use super::{reward, steps};
use crate::features::inventory::api::give;
use crate::quests::{Quest, Stack, Supply, Visit};
use crate::store::Item;
use crate::world::World;

/// The visit of `quest` that is the goal `number`.
pub(super) fn of(quest: &Quest, number: u8) -> Option<&Visit> {
    journal::goal(quest, number)?.visit()
}

/// What the NPC hands over for the goal `number` of `quest`, or without one to who did it.
pub(super) fn supply(quest: &Quest, number: Option<u8>) -> Option<&Supply> {
    match number {
        Some(number) => journal::goal(quest, number)?.supply(),
        None => Some(&quest.refill.as_ref()?.supply),
    }
}

/// Whether the `bag` has all of these `things`.
pub(super) fn carries(bag: &[Item], things: &[Stack]) -> bool {
    things.iter().all(|(item, _)| {
        let same = things.iter().filter(|(other, _)| other == item);
        let needed: u32 = same.map(|(_, count)| u32::from(*count)).sum();
        journal::pieces(bag, *item) >= needed
    })
}

/// An NPC hands the character `uid` these `things`, but none if its bag has no room for
/// all of them. Whether it did.
pub(super) fn hand_over(world: &mut World, uid: u32, things: &[Stack]) -> bool {
    let player = world.player(uid);
    let free = player.map_or(0, |player| player.character.free_slots().count());
    if free < things.len() {
        return false;
    }
    for &(item, count) in things {
        give(world, uid, Item::new(0, item, count)).expect("there is room");
    }
    true
}

/// The character `uid` heard all that the NPC has to say of the quest `id`, and gets once
/// more what it has none left of.
pub(super) fn refill(world: &mut World, uid: u32, id: u32) {
    let due = match talk::matter_with(world, uid, id) {
        Some((quest, Matter::Refill(goal))) => supply(quest, goal).map(|supply| (goal, supply)),
        _ => None,
    };
    let Some((goal, supply)) = due.map(|(goal, supply)| (goal, supply.clone())) else {
        return crate::talk::dismiss(world, uid);
    };
    if !hand_over(world, uid, &supply.things) {
        return talk::last_word(world, uid, supply.full.last().cloned());
    }
    let today = journal::today(world);
    match goal {
        Some(goal) => journal::advance(world, uid, id, |_, deeds| {
            deeds.insert(goal, today);
        }),
        None => journal::refilled(world, uid, id),
    }
    crate::talk::dismiss(world, uid);
}

/// The character `uid` heard all that the NPC has to say for the quest `id`. The NPC
/// takes what it is brought, which makes room for what it gives, and pays for the way, and the
/// talk ends.
pub(super) fn arrive(world: &mut World, uid: u32, id: u32) {
    let Some((quest, Matter::Visit { goal, last })) = talk::matter_with(world, uid, id) else {
        return crate::talk::dismiss(world, uid);
    };
    let mut way = of(quest, goal).cloned().unwrap_or_default();
    if !last && !way.last.is_empty() {
        way.gives.clear();
    }
    let takes: Vec<u32> = way.takes.iter().map(|(item, _)| *item).collect();
    let (Some(npc), Some(player)) = (crate::talk::partner(world, uid), world.player(uid)) else {
        return;
    };
    let character = &player.character;
    way.gives
        .extend(steps::chosen(world.refdata(), character, &way.pays));
    let taken = character.bag.iter();
    let taken = taken.filter(|held| takes.contains(&held.ref_id)).count();
    if character.free_slots().count() + taken < way.gives.len() {
        return talk::last_word(world, uid, way.no_room.pop());
    }
    hand_in(world, uid, &takes);
    for (item, count) in way.wants {
        lose(world, uid, item, count.into());
    }
    hand_over(world, uid, &way.gives);
    reward::earn(world, uid, npc, way.pays.gold, [way.pays.exp, 0]);
    journal::advance(world, uid, id, |_, deeds| {
        deeds.insert(goal, 1);
    });
    let next = way.told.pop();
    let next = next.filter(|_| journal::state(world, uid, id) != Some(DONE));
    if let (Some(text), Some(session)) = (next, world.session_of(uid)) {
        world.send(session, QuestNotice { text }.into());
    }
    crate::talk::dismiss(world, uid);
}
