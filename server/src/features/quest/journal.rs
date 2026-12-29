//! What a character did for its quests: which it took, how many of their
//! monsters it killed, to which of their NPCs it went, and how often it finished
//! which.
//!
//! Idea: how far a quest is follows from that and from what lies in the
//! character's bag, so it is not kept.

use std::collections::{BTreeMap, BTreeSet};

use packets::agent::character_data::{
    ActiveQuest, QuestObjective, OBJECTIVE_DONE, OBJECTIVE_OPEN, QUEST_HAS_NPCS,
    QUEST_HAS_OBJECTIVES, QUEST_HAS_STATE,
};
use packets::agent::quest::{
    QuestJournalUpdate, QuestNotice, QUEST_UPDATE_ABANDON, QUEST_UPDATE_ADD, QUEST_UPDATE_END,
};
use packets::Packet;

use super::marks::look_again;
use super::news::{self, news};
use super::{quest, text};
use crate::persist::Kept;
use crate::quests::{Goal, Quest, Text};
use crate::registrar::Registrar;
use crate::store::{Character, Item};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[
        include_str!("migrations/0001_quests.sql"),
        include_str!("migrations/0002_times.sql"),
        include_str!("migrations/0003_lost.sql"),
    ];
    r.persist::<Journals>("quest", steps);
    r.record(|record| record.completed_quests.as_mut(), finished);
    r.record(|record| record.active_quests.as_mut(), taken);
    r.quest_to_do(to_do);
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
    /// How often it finished a quest.
    pub finished: BTreeMap<u32, u32>,
    /// The quests it gave up and cannot take again.
    pub lost: BTreeSet<u32>,
}

impl Journal {
    /// How often the character finished the quest `id`.
    pub fn times(&self, id: u32) -> u32 {
        self.finished.get(&id).copied().unwrap_or(0)
    }

    /// How far the character is with each goal of `quest`, if it took it: what it
    /// did for it, or the pieces in its `bag`.
    pub fn counts(&self, quest: &Quest, bag: &[Item]) -> Option<Vec<u32>> {
        let deeds = self.taken.get(&quest.id)?;
        let count = |(number, goal): (u8, &Goal)| match goal.item() {
            Some(item) => pieces(bag, item),
            None => deeds.get(&number).copied().unwrap_or(0),
        };
        Some(goals(quest).map(count).collect())
    }

    /// `quest` as the client of the character with this `bag` has it, if the
    /// character took it.
    pub fn record(&self, quest: &Quest, bag: &[Item]) -> Option<ActiveQuest> {
        let counts = self.counts(quest, bag)?;
        Some(record(quest, self.times(quest.id), &counts))
    }
}

/// What a character did for a quest, by the numbers of the goals: how many monsters it
/// killed, and 1 where it was with the NPC.
pub(super) type Deeds = BTreeMap<u8, u32>;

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
    journal.record(quest(world, id)?, &character.bag)?.state
}

/// The goals that the character `uid` has not reached, each with its quest.
pub(super) fn open(world: &World, uid: u32) -> impl Iterator<Item = (&Quest, &Goal)> {
    let player = world.player(uid);
    let quests = player.into_iter().flat_map(move |player| {
        let character = &player.character;
        let journal = world.state::<Journals>().0.get(character.id);
        let quests = world.refdata().quests().iter();
        quests.filter_map(move |quest| Some((quest, journal?.counts(quest, &character.bag)?)))
    });
    quests.flat_map(|(quest, counts)| {
        let goals = quest.goals.iter().zip(counts);
        let open = goals.filter(|(goal, count)| *count < goal.count);
        open.map(move |(goal, _)| (quest, goal))
    })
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

// The states of a quest that a character took: with nothing yet of what it asks
// for, with some, and with all of it.
pub(super) const TAKEN: u8 = 1;
pub(super) const RUNNING: u8 = 7;
pub(super) const DONE: u8 = 8;

/// Whether the character `uid` has the quest with the code name `code` to do, for those who ask
/// by name ([`Registrar::quest_to_do`]): this server gives it, and the character did not finish
/// it.
fn to_do(world: &World, uid: u32, code: &str) -> bool {
    let unfinished = || {
        let quests = world.refdata().quests();
        let quest = quests.iter().find(|quest| quest.code == code)?;
        let character = &world.player(uid)?.character;
        let journal = world.state::<Journals>().0.get(character.id);
        Some(journal.is_none_or(|journal| journal.times(quest.id) == 0))
    };
    unfinished().unwrap_or(false)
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

/// The quests the character took, as its record has them.
fn taken(world: &World, character: &Character) -> Vec<ActiveQuest> {
    let Some(journal) = world.state::<Journals>().0.get(character.id) else {
        return Vec::new();
    };
    let quests = world.refdata().quests().iter();
    let taken = quests.filter_map(|quest| journal.record(quest, &character.bag));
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
    let mut record = ActiveQuest {
        ref_id: quest.id,
        achievements: often(quest, times),
        quest_type: QUEST_HAS_STATE | QUEST_HAS_OBJECTIVES,
        state: Some(TAKEN),
        objectives: objectives.collect(),
        ..Default::default()
    };
    let mut lines = record.objectives.iter();
    if lines.all(|line| line.state == OBJECTIVE_DONE) {
        record.state = Some(DONE);
        record.target_npcs = vec![quest.payer];
    } else {
        if counts.iter().any(|&count| count > 0) {
            record.state = Some(RUNNING);
        }
        let ways = quest.goals.iter().zip(counts);
        let ways = ways.filter(|(_, &count)| count == 0);
        let npcs = ways.filter_map(|(goal, _)| Some(goal.visit()?.npc));
        record.target_npcs = npcs.collect();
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

/// The character `uid` takes the quest `id`.
pub(super) fn take(world: &mut World, uid: u32, id: u32) {
    let (Some(player), Some(quest)) = (world.player(uid), quest(world, id)) else {
        return;
    };
    let (character, session) = (player.character.id, player.session);
    let journal = world.state::<Journals>().0.get(character);
    let mut journal = journal.cloned().unwrap_or_default();
    let deeds = goals(quest).map(|(number, _)| (number, 0)).collect();
    journal.taken.insert(id, deeds);
    let update = QuestJournalUpdate {
        kind: QUEST_UPDATE_ADD,
        quest_id: id,
        quest: journal.record(quest, &player.character.bag),
    };
    let sent = text(quest, Text::Sent);
    world.state_mut::<Journals>().0.insert(character, journal);
    world.send(session, Packet::QuestJournalUpdate(update));
    if let Some(text) = sent {
        world.send(session, QuestNotice { text }.into());
    }
    look_again(world, uid);
}

/// The character `uid` did something for the quest `id`, which `change` notes. Its
/// client is told how far the quest is now.
pub(super) fn advance(world: &mut World, uid: u32, id: u32, change: impl Fn(&Quest, &mut Deeds)) {
    let (Some(player), Some(quest)) = (world.player(uid), quest(world, id)) else {
        return;
    };
    let (session, character) = (player.session, &player.character);
    let Some(journal) = world.state::<Journals>().0.get(character.id) else {
        return;
    };
    let mut journal = journal.clone();
    let before = journal.counts(quest, &character.bag);
    if let Some(deeds) = journal.taken.get_mut(&id) {
        change(quest, deeds);
    }
    let after = journal.counts(quest, &character.bag);
    let told = before.zip(after);
    let told = told.map(|(before, after)| news(quest, journal.times(id), &before, &after));
    let character = character.id;
    world.state_mut::<Journals>().0.insert(character, journal);
    for packet in told.into_iter().flatten() {
        world.send(session, packet);
    }
    look_again(world, uid);
}

/// The client of the character `uid` is told that it has `minutes` left for the quest
/// `id`.
pub(super) fn time_left(world: &mut World, uid: u32, id: u32, minutes: u32) {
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
    let journals = &mut world.state_mut::<Journals>().0;
    if let Some(journal) = character.and_then(|character| journals.get_mut(character)) {
        *journal.finished.entry(id).or_default() += 1;
    }
    leave(world, uid, id, QUEST_UPDATE_END);
}

/// The quest `id` leaves the journal of the character `uid`, whose client is told by
/// the `kind` whether it is finished or given up.
pub(super) fn leave(world: &mut World, uid: u32, id: u32, kind: u8) {
    let Some(player) = world.player(uid) else {
        return;
    };
    let (character, session) = (player.character.id, player.session);
    let once = quest(world, id).is_some_and(|quest| quest.once);
    if let Some(journal) = world.state_mut::<Journals>().0.get_mut(character) {
        journal.taken.remove(&id);
        if once && kind == QUEST_UPDATE_ABANDON {
            journal.lost.insert(id);
        }
    }
    let update = QuestJournalUpdate {
        kind,
        quest_id: id,
        quest: None,
    };
    world.send(session, Packet::QuestJournalUpdate(update));
    look_again(world, uid);
}
