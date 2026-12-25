//! What a character did for its quests: which it took, how many of their
//! monsters it killed, and how often it finished which.
//!
//! Idea: how far a quest is follows from its kills, so it is not kept.

use std::collections::BTreeMap;

use packets::agent::character_data::{
    ActiveQuest, QuestObjective, OBJECTIVE_DONE, OBJECTIVE_OPEN, QUEST_HAS_NPCS,
    QUEST_HAS_OBJECTIVES, QUEST_HAS_STATE,
};
use packets::agent::quest::{QuestJournalUpdate, QUEST_UPDATE_ADD, QUEST_UPDATE_END};
use packets::Packet;

use super::quest;
use crate::persist::Kept;
use crate::quests::{Goal, Quest};
use crate::registrar::Registrar;
use crate::store::Character;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[
        include_str!("migrations/0001_quests.sql"),
        include_str!("migrations/0002_times.sql"),
    ];
    r.persist::<Journals>("quest", steps);
    r.record(|record| record.completed_quests.as_mut(), finished);
    r.record(|record| record.active_quests.as_mut(), taken);
    r.on_erase(|world, character| {
        world.state_mut::<Journals>().0.remove(character.id);
    });
}

/// The journals by the characters' ids in the store.
pub(super) struct Journals(pub Kept<Journal>);

#[derive(Clone, Default)]
pub(super) struct Journal {
    /// The quests it took and has not finished: how many monsters it killed for
    /// each goal, by the goal's number.
    pub taken: BTreeMap<u32, Kills>,
    /// How often it finished a quest.
    pub finished: BTreeMap<u32, u32>,
}

impl Journal {
    /// How often the character finished the quest `id`.
    pub fn times(&self, id: u32) -> u32 {
        self.finished.get(&id).copied().unwrap_or(0)
    }

    /// `quest` as the client has it, if the character took it.
    pub fn record(&self, quest: &Quest) -> Option<ActiveQuest> {
        let kills = self.taken.get(&quest.id)?;
        Some(record(quest, self.times(quest.id), kills))
    }
}

/// How many monsters a character killed for a quest, by the number of the goal.
pub(super) type Kills = BTreeMap<u8, u32>;

/// The state of the quest `id`, if the character `uid` took it and has not
/// finished it.
pub(super) fn state(world: &World, uid: u32, id: u32) -> Option<u8> {
    let character = world.player(uid)?.character.id;
    let journal = world.state::<Journals>().0.get(character)?;
    journal.record(quest(world, id)?)?.state
}

/// The goals of `quest` with their numbers, which the client counts from 1.
pub(super) fn goals(quest: &Quest) -> impl Iterator<Item = (u8, &Goal)> {
    (1..).zip(&quest.goals)
}

// The states of a quest that a character took: without a kill, with one, and with
// all that it asks for.
pub(super) const TAKEN: u8 = 1;
pub(super) const HUNTING: u8 = 7;
pub(super) const DONE: u8 = 8;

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
    quests.filter_map(|quest| journal.record(quest)).collect()
}

/// A quest that a character finished `times` before, with its `kills` for it now.
/// Once these are all, it names the NPC to go to.
pub(super) fn record(quest: &Quest, times: u32, kills: &Kills) -> ActiveQuest {
    let killed = |number| kills.get(&number).copied().unwrap_or(0);
    let done = |(number, goal): (u8, &Goal)| killed(number) >= goal.count;
    let objectives = goals(quest).map(|(number, goal)| QuestObjective {
        id: number,
        state: match done((number, goal)) {
            true => OBJECTIVE_DONE,
            false => OBJECTIVE_OPEN,
        },
        name: goal.line.clone(),
        counted: true,
        tasks: vec![killed(number)],
    });
    let mut record = ActiveQuest {
        ref_id: quest.id,
        achievements: times.min(15) as u8 | quest.times << 4,
        quest_type: QUEST_HAS_STATE | QUEST_HAS_OBJECTIVES,
        state: Some(TAKEN),
        objectives: objectives.collect(),
        ..Default::default()
    };
    if goals(quest).all(done) {
        record.state = Some(DONE);
        record.quest_type |= QUEST_HAS_NPCS;
        record.target_npcs = vec![quest.npc];
    } else if goals(quest).any(|(number, _)| killed(number) > 0) {
        record.state = Some(HUNTING);
    }
    record
}

/// The character `uid` takes the quest `id`.
pub(super) fn take(world: &mut World, uid: u32, id: u32) {
    let (Some(player), Some(quest)) = (world.player(uid), quest(world, id)) else {
        return;
    };
    let (character, session) = (player.character.id, player.session);
    let journal = world.state::<Journals>().0.get(character);
    let mut journal = journal.cloned().unwrap_or_default();
    let kills = goals(quest).map(|(number, _)| (number, 0)).collect();
    journal.taken.insert(id, kills);
    let update = QuestJournalUpdate {
        kind: QUEST_UPDATE_ADD,
        quest_id: id,
        quest: journal.record(quest),
    };
    world.state_mut::<Journals>().0.insert(character, journal);
    world.send(session, Packet::QuestJournalUpdate(update));
}

/// The quest `id`, which the character `uid` took, is finished.
pub(super) fn finish(world: &mut World, uid: u32, id: u32) {
    let Some(player) = world.player(uid) else {
        return;
    };
    let (character, session) = (player.character.id, player.session);
    let Some(journal) = world.state_mut::<Journals>().0.get_mut(character) else {
        return;
    };
    journal.taken.remove(&id);
    *journal.finished.entry(id).or_default() += 1;
    let update = QuestJournalUpdate {
        kind: QUEST_UPDATE_END,
        quest_id: id,
        quest: None,
    };
    world.send(session, Packet::QuestJournalUpdate(update));
}
