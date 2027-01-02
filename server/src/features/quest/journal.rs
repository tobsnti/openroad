//! What a character did for its quests: which it took, how many of their
//! monsters it killed, to which of their NPCs it went, and how often it finished
//! which.
//!
//! Idea: how far a quest is follows from that, from what lies in the character's bag and
//! from what the character leads, so it is not kept.

use std::collections::{BTreeMap, BTreeSet};

use packets::agent::character_data::{
    ActiveQuest, QuestObjective, OBJECTIVE_DONE, OBJECTIVE_OPEN, QUEST_HAS_NPCS,
    QUEST_HAS_OBJECTIVES, QUEST_HAS_STATE, QUEST_HAS_TIME,
};
use packets::agent::quest::{
    QuestJournalUpdate, QuestNotice, QUEST_UPDATE_ABANDON, QUEST_UPDATE_ADD, QUEST_UPDATE_END,
};
use packets::Packet;

use super::marks::look_again;
use super::news::{self, news};
use super::{catch, quest, steps, text};
use crate::clock;
use crate::persist::Kept;
use crate::quests::{Answer, Goal, Quest, Task, Text};
use crate::registrar::Registrar;
use crate::store::{Character, Item};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[
        include_str!("migrations/0001_quests.sql"),
        include_str!("migrations/0002_times.sql"),
        include_str!("migrations/0003_lost.sql"),
        include_str!("migrations/0004_minutes.sql"),
        include_str!("migrations/0005_days.sql"),
        include_str!("migrations/0006_refills.sql"),
    ];
    r.persist::<Journals>("quest", steps);
    r.record(|record| record.completed_quests.as_mut(), finished);
    r.record(|record| record.active_quests.as_mut(), taken);
    r.quest_to_do(to_do);
    r.shrine_quest(is_for_a_shrine);
    r.on_collected(|world, uid, theme| {
        changed(world, uid, |goal, now| match goal.task {
            Task::Collection(whole) if whole == theme => 0,
            _ => now,
        });
    });
    r.on_erase(|world, character| {
        world.state_mut::<Journals>().0.remove(character.id);
    });
}

/// The journals by the characters' ids in the store.
pub(super) struct Journals(pub Kept<Journal>);

#[derive(Clone, Default)]
pub(super) struct Journal {
    /// The quests it took and has not finished, and what it did for each.
    pub taken: BTreeMap<u32, Deeds>,
    pub finished: BTreeMap<u32, Finished>,
    /// The quests that are closed to it: it gave them up and cannot take them again, or one of
    /// its [`Answer`]s closed them.
    pub lost: BTreeSet<u32>,
    /// How many minutes it has left for those of the quests it took that have a [`Quest::limit`].
    pub left: BTreeMap<u32, u32>,
    /// On which day ([`today`]) it last got more of what it was paid for a quest
    /// ([`Quest::refill`]).
    pub refilled: BTreeMap<u32, u32>,
}

/// How often a character finished a quest, and the last time on which day ([`clock::today`]).
#[derive(Clone, Copy, Default)]
pub(super) struct Finished {
    pub times: u32,
    pub day: u32,
}

impl Journal {
    /// How often the character finished the quest `id`.
    pub fn times(&self, id: u32) -> u32 {
        self.finished.get(&id).map_or(0, |done| done.times)
    }

    /// Whether the character finished the quest `id` today.
    pub fn did_today(&self, id: u32) -> bool {
        let done = self.finished.get(&id);
        done.is_some_and(|done| done.day == clock::today())
    }

    /// How far the character `uid`, whose journal this is, is with each goal of `quest`, if
    /// it took it.
    pub fn counts(&self, world: &World, uid: u32, quest: &Quest) -> Option<Vec<u32>> {
        let deeds = self.taken.get(&quest.id)?;
        let character = &world.player(uid)?.character;
        let leads = |captive| world.leads(uid, captive);
        Some(count(world, character, quest, deeds, leads))
    }

    /// `quest` as the client of the character `uid`, whose journal this is, has it, if the
    /// character took it.
    pub fn record(&self, world: &World, uid: u32, quest: &Quest) -> Option<ActiveQuest> {
        let counts = self.counts(world, uid, quest)?;
        Some(self.timed(record(quest, self.times(quest.id), &counts)))
    }

    /// The `record` of a quest, with the time that the character has left for it, if it has a
    /// limit.
    fn timed(&self, mut record: ActiveQuest) -> ActiveQuest {
        if let Some(minutes) = self.left.get(&record.ref_id) {
            record.quest_type |= QUEST_HAS_TIME;
            record.time_remain = Some(news::time(*minutes));
        }
        record
    }
}

/// What a character did for a quest, by the numbers of the goals: how many monsters it
/// killed, and 1 where it was with the NPC. Where the NPC hands over what it takes
/// ([`Goal::supply`]) it is the day on which that was last ([`today`]).
pub(super) type Deeds = BTreeMap<u8, u32>;

/// How far `character` is with each goal of `quest`: what it did for it, the pieces in its bag,
/// whether it `leads` what it had to catch, or whether its collection book has the theme.
fn count(
    world: &World,
    character: &Character,
    quest: &Quest,
    deeds: &Deeds,
    leads: impl Fn(u32) -> bool,
) -> Vec<u32> {
    let count = |(number, goal): (u8, &Goal)| match &goal.task {
        Task::Catch(trap) => leads(trap.captive).into(),
        Task::Collection(theme) => world.has_collected(character.id, *theme).into(),
        _ => match goal.item() {
            Some(item) => pieces(&character.bag, item),
            None => deeds.get(&number).copied().unwrap_or(0),
        },
    };
    goals(quest).map(count).collect()
}

/// How many pieces of `item` there are in the `bag`.
pub(super) fn pieces(bag: &[Item], item: u32) -> u32 {
    let stacks = bag.iter().filter(|held| held.ref_id == item);
    stacks.map(|held| u32::from(held.count)).sum()
}

/// The state of the quest `id`, if the character `uid` took it and has not
/// finished it.
pub(super) fn state(world: &World, uid: u32, id: u32) -> Option<u8> {
    let character = &world.player(uid)?.character;
    let journal = world.state::<Journals>().0.get(character.id)?;
    journal.record(world, uid, quest(world, id)?)?.state
}

/// The goals that the character `uid` has not reached, each with its quest.
pub(super) fn open(world: &World, uid: u32) -> impl Iterator<Item = (&Quest, &Goal)> {
    let player = world.player(uid);
    let quests = player.into_iter().flat_map(move |player| {
        let journal = world.state::<Journals>().0.get(player.character.id);
        let quests = world.refdata().quests().iter();
        quests.filter_map(move |quest| Some((quest, journal?.counts(world, uid, quest)?)))
    });
    quests.flat_map(|(quest, counts)| left(quest, counts).map(move |(_, goal)| (quest, goal)))
}

/// The goals of `quest` with their numbers that the character can reach next, by how far it is with
/// each. Of a quest that leads it step by step that is the first of those that are left.
pub(super) fn left(
    quest: &Quest,
    counts: impl IntoIterator<Item = u32>,
) -> impl Iterator<Item = (u8, &Goal)> {
    let left = goals(quest).zip(counts);
    let left = left.filter(|((_, goal), count)| *count < goal.count);
    let most = match quest.steps.is_empty() {
        true => usize::MAX,
        false => 1,
    };
    left.take(most).map(|(goal, _)| goal)
}

/// How many quests a character can have at once [F OpenVSRO, e404152d5].
const MOST: usize = 33;

/// Whether the character `uid` can take no quest more before it is done with another.
pub(super) fn full(world: &World, uid: u32) -> bool {
    let journals = &world.state::<Journals>().0;
    let journal = world
        .player(uid)
        .and_then(|player| journals.get(player.character.id));
    journal.is_some_and(|journal| journal.taken.len() >= MOST)
}

/// The goals of `quest` with their numbers, which the client counts from 1.
pub(super) fn goals(quest: &Quest) -> impl Iterator<Item = (u8, &Goal)> {
    (1..).zip(&quest.goals)
}

/// The goal of `quest` with this `number`.
pub(super) fn goal(quest: &Quest, number: u8) -> Option<&Goal> {
    let mut goals = goals(quest);
    Some(goals.find(|(goal, _)| *goal == number)?.1)
}

// The states of a quest that a character took: with nothing yet of what it asks
// for, with some, and with all of it.
pub(super) const TAKEN: u8 = 1;
pub(super) const RUNNING: u8 = 7;
pub(super) const DONE: u8 = 8;

/// How often the character `uid` finished the quest with the code name `code`, if this server
/// gives it.
pub(super) fn times(world: &World, uid: u32, code: &str) -> Option<u32> {
    let mut quests = world.refdata().quests().iter();
    let quest = quests.find(|quest| quest.code == code)?;
    let character = &world.player(uid)?.character;
    let journal = world.state::<Journals>().0.get(character.id);
    Some(journal.map_or(0, |journal| journal.times(quest.id)))
}

/// Whether the character `uid` has the quest with the code name `code` to do, for those who ask
/// by name ([`Registrar::quest_to_do`]).
fn to_do(world: &World, uid: u32, code: &str) -> bool {
    times(world, uid, code) == Some(0)
}

/// Whether the character `uid` took a quest that gives points for a shrine
/// ([`Registrar::shrine_quest`]). One that it finished before does not count.
fn is_for_a_shrine(world: &World, uid: u32) -> bool {
    let journals = &world.state::<Journals>().0;
    let journal = world
        .player(uid)
        .and_then(|player| journals.get(player.character.id));
    let mut taken = journal.into_iter().flat_map(|journal| journal.taken.keys());
    taken.any(|&id| gives_points(world, id))
}

/// Whether the quest `id` gives points for a shrine.
fn gives_points(world: &World, id: u32) -> bool {
    quest(world, id).is_some_and(|quest| quest.shrine_points.is_some())
}

/// The quests the character finished, as its record has them. One that it does
/// again is not among them.
fn finished(world: &World, character: &Character) -> Vec<u32> {
    let Some(journal) = world.state::<Journals>().0.get(character.id) else {
        return Vec::new();
    };
    let over = |id: &u32| !journal.taken.contains_key(id);
    journal.finished.keys().copied().filter(over).collect()
}

/// The quests the character took, as its record has them. It is on its way to a place, so it
/// leads nobody.
fn taken(world: &World, character: &Character) -> Vec<ActiveQuest> {
    let Some(journal) = world.state::<Journals>().0.get(character.id) else {
        return Vec::new();
    };
    let quests = world.refdata().quests().iter();
    let taken = quests.filter_map(|quest| {
        let deeds = journal.taken.get(&quest.id)?;
        let counts = count(world, character, quest, deeds, |_| false);
        Some(journal.timed(record(quest, journal.times(quest.id), &counts)))
    });
    taken.collect()
}

/// A quest that a character finished `times` before, with how far it is with each
/// goal now ([`Journal::counts`]). It is named the NPCs that it is still sent to, and
/// once it has all, the one that pays.
pub(super) fn record(quest: &Quest, times: u32, counts: &[u32]) -> ActiveQuest {
    let lines = goals(quest).zip(counts);
    let objectives = lines.map(|((number, goal), &count)| QuestObjective {
        id: number,
        state: match count >= goal.count {
            true => OBJECTIVE_DONE,
            false => OBJECTIVE_OPEN,
        },
        name: goal.line.clone(),
        counted: true,
        tasks: vec![count],
    });
    let mut objectives: Vec<QuestObjective> = objectives.collect();
    if !quest.steps.is_empty() {
        objectives = steps::lines(quest, objectives);
    }
    let mut record = ActiveQuest {
        ref_id: quest.id,
        achievements: often(quest, times),
        quest_type: QUEST_HAS_STATE | QUEST_HAS_OBJECTIVES,
        state: Some(TAKEN),
        objectives,
        ..Default::default()
    };
    let mut lines = record.objectives.iter();
    if lines.all(|line| line.state == OBJECTIVE_DONE) {
        record.state = Some(DONE);
        record.target_npcs.clone_from(&quest.payers);
    } else {
        if counts.iter().any(|&count| count > 0) {
            record.state = Some(RUNNING);
        }
        for (_, goal) in left(quest, counts.iter().copied()) {
            match goal.visit() {
                Some(way) if quest.payers.contains(&way.npc) && quest.steps.is_empty() => {
                    record.target_npcs.extend(&quest.payers);
                }
                way => record.target_npcs.extend(way.map(|way| way.npc)),
            }
        }
    }
    if !record.target_npcs.is_empty() {
        record.quest_type |= QUEST_HAS_NPCS;
    }
    record
}

/// How often a character did `quest`, which are `times`, and how often it can, as the
/// client is told.
pub(super) fn often(quest: &Quest, times: u32) -> u8 {
    times.min(15) as u8 | quest.times << 4
}

/// The day of the world. The NPCs count in it when they hand something over a day
/// [F OpenVSRO, e404152d5].
pub(super) fn today(world: &World) -> u32 {
    clock::game_time(world.steps()).0.into()
}

/// The character `uid` takes the quest `id`, and has what its NPC hands over with it.
pub(super) fn take(world: &mut World, uid: u32, id: u32) {
    let (Some(player), Some(quest)) = (world.player(uid), quest(world, id)) else {
        return;
    };
    let (character, session) = (player.character.id, player.session);
    let journal = world.state::<Journals>().0.get(character);
    let mut journal = journal.cloned().unwrap_or_default();
    let today = today(world);
    let deed = |goal: &Goal| goal.supply().map_or(0, |_| today);
    let deeds = goals(quest).map(|(number, goal)| (number, deed(goal)));
    journal.taken.insert(id, deeds.collect());
    let limit = quest.limit.as_ref();
    let limit = limit.filter(|limit| limit.spoils.is_none());
    journal.left.extend(limit.map(|limit| (id, limit.minutes)));
    let record = journal.record(world, uid, quest);
    // A collection can be complete already.
    let done = record.as_ref().filter(|record| record.state == Some(DONE));
    let done = done.and_then(|_| text(quest, Text::Done));
    let told = text(quest, Text::Sent).into_iter().chain(done);
    let update = QuestJournalUpdate {
        kind: QUEST_UPDATE_ADD,
        quest_id: id,
        quest: record,
    };
    world.state_mut::<Journals>().0.insert(character, journal);
    world.send(session, Packet::QuestJournalUpdate(update));
    for text in told {
        world.send(session, QuestNotice { text }.into());
    }
    came_or_went(world, uid, id);
}

/// The quest `id` is closed to the character `uid` from now on, and none of the others that its
/// `answers` to the same offer close: it can say something else than before.
pub(super) fn close(world: &mut World, uid: u32, id: u32, answers: &[Answer]) {
    let Some(character) = world.player(uid).map(|player| player.character.id) else {
        return;
    };
    let journal = world.state::<Journals>().0.get(character);
    let mut journal = journal.cloned().unwrap_or_default();
    let of_others = |id: &u32| answers.iter().any(|answer| answer.closes == *id);
    journal.lost.retain(|id| !of_others(id));
    journal.lost.insert(id);
    world.state_mut::<Journals>().0.insert(character, journal);
    look_again(world, uid);
}

/// The quest `id` came into the journal of the character `uid` or left it, and its client knows.
fn came_or_went(world: &mut World, uid: u32, id: u32) {
    look_again(world, uid);
    if gives_points(world, id) {
        world.changed_shrine_quest(uid);
    }
}

/// The character `uid` did something for the quest `id`, which `change` notes. Its
/// client is told how far the quest is now.
pub(super) fn advance(world: &mut World, uid: u32, id: u32, change: impl Fn(&Quest, &mut Deeds)) {
    let (Some(player), Some(quest)) = (world.player(uid), quest(world, id)) else {
        return;
    };
    let (session, character) = (player.session, player.character.id);
    let Some(journal) = world.state::<Journals>().0.get(character) else {
        return;
    };
    let mut journal = journal.clone();
    let before = journal.counts(world, uid, quest);
    if let Some(deeds) = journal.taken.get_mut(&id) {
        change(quest, deeds);
    }
    let after = journal.counts(world, uid, quest);
    let told = before.zip(after);
    let told = told.map(|(before, after)| news(quest, journal.times(id), &before, &after));
    world.state_mut::<Journals>().0.insert(character, journal);
    for packet in told.into_iter().flatten() {
        world.send(session, packet);
    }
    look_again(world, uid);
}

/// The character `uid` has other things in its bag than before, or leads another captive:
/// `was` says how far it was with a goal, for which it is as far as the number now. Its client
/// is told how far its quests are.
pub(super) fn changed(world: &mut World, uid: u32, was: impl Fn(&Goal, u32) -> u32) {
    let Some(player) = world.player(uid) else {
        return;
    };
    let session = player.session;
    let Some(journal) = world.state::<Journals>().0.get(player.character.id) else {
        return;
    };
    let mut told = Vec::new();
    for quest in world.refdata().quests() {
        let Some(after) = journal.counts(world, uid, quest) else {
            continue;
        };
        let before = quest.goals.iter().zip(&after);
        let before: Vec<u32> = before.map(|(goal, now)| was(goal, *now)).collect();
        told.extend(news(quest, journal.times(quest.id), &before, &after));
    }
    for packet in told {
        world.send(session, packet);
    }
    look_again(world, uid);
}

/// The client of the character `uid` is told that it has `minutes` left for the quest
/// `id`, or as long as it likes.
pub(super) fn time_left(world: &mut World, uid: u32, id: u32, minutes: Option<u32>) {
    let (Some(player), Some(quest)) = (world.player(uid), quest(world, id)) else {
        return;
    };
    let journal = world.state::<Journals>().0.get(player.character.id);
    let times = journal.map_or(0, |journal| journal.times(id));
    let (session, told) = (player.session, news::time_left(quest, times, minutes));
    world.send(session, told);
}

/// The quest `id`, which the character `uid` took, is finished.
pub(super) fn finish(world: &mut World, uid: u32, id: u32) {
    let character = world.player(uid).map(|player| player.character.id);
    let refill = quest(world, id).and_then(|quest| quest.refill.as_ref());
    if refill.is_some_and(|refill| refill.paid) {
        refilled(world, uid, id);
    }
    let journals = &mut world.state_mut::<Journals>().0;
    if let Some(journal) = character.and_then(|character| journals.get_mut(character)) {
        let done = journal.finished.entry(id).or_default();
        done.times += 1;
        done.day = clock::today();
    }
    leave(world, uid, id, QUEST_UPDATE_END);
}

/// The NPC of the quest `id` hands over to the character `uid` what it pays for it.
pub(super) fn refilled(world: &mut World, uid: u32, id: u32) {
    let today = today(world);
    let character = world.player(uid).map(|player| player.character.id);
    let journals = &mut world.state_mut::<Journals>().0;
    if let Some(journal) = character.and_then(|character| journals.get_mut(character)) {
        journal.refilled.insert(id, today);
    }
}

/// The quest `id` leaves the journal of the character `uid`, whose client is told by
/// the `kind` whether it is finished or given up. What it caught for it goes. Some quests before it
/// have to be done again then.
pub(super) fn leave(world: &mut World, uid: u32, id: u32, kind: u8) {
    let Some(player) = world.player(uid) else {
        return;
    };
    let (character, session) = (player.character.id, player.session);
    let quest = quest(world, id);
    let lost = kind == QUEST_UPDATE_ABANDON && quest.is_some_and(|quest| quest.once);
    let again = quest.map(|quest| match kind {
        QUEST_UPDATE_ABANDON => quest.reopens.clone(),
        _ => quest.starts_over.clone(),
    });
    if let Some(journal) = world.state_mut::<Journals>().0.get_mut(character) {
        journal.taken.remove(&id);
        journal.left.remove(&id);
        if lost {
            journal.lost.insert(id);
        }
        for before in again.unwrap_or_default() {
            journal.finished.remove(&before);
        }
    }
    let update = QuestJournalUpdate {
        kind,
        quest_id: id,
        quest: None,
    };
    world.send(session, Packet::QuestJournalUpdate(update));
    catch::let_go(world, uid, id);
    came_or_went(world, uid, id);
}
