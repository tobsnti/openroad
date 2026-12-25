//! What a character did for its quests: which it took, how many of their
//! monsters it killed, and which it finished.
//!
//! Idea: how far a quest is follows from its kills, so it is not kept.

use std::collections::{BTreeMap, BTreeSet};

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
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_quests.sql")];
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
    pub finished: BTreeSet<u32>,
}

/// How many monsters a character killed for a quest, by the number of the goal.
pub(super) type Kills = BTreeMap<u8, u32>;

/// The state of the quest `id`, if the character `uid` took it and has not
/// finished it.
pub(super) fn state(world: &World, uid: u32, id: u32) -> Option<u8> {
    let character = world.player(uid)?.character.id;
    let journal = world.state::<Journals>().0.get(character)?;
    record(quest(world, id)?, journal.taken.get(&id)?).state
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

/// The quests the character finished, as its record has them.
fn finished(world: &World, character: u32) -> Vec<u32> {
    let journal = world.state::<Journals>().0.get(character);
    journal.map_or(Vec::new(), |journal| {
        journal.finished.iter().copied().collect()
    })
}

/// The quests the character took, as its record has them.
fn taken(world: &World, character: u32) -> Vec<ActiveQuest> {
    let Some(journal) = world.state::<Journals>().0.get(character) else {
        return Vec::new();
    };
    let quests = world.refdata().quests().iter();
    let taken = quests.filter_map(|quest| Some(record(quest, journal.taken.get(&quest.id)?)));
    taken.collect()
}

/// A quest the character took, with its `kills` for it. Once these are all, it
/// names the NPC to go to.
pub(super) fn record(quest: &Quest, kills: &Kills) -> ActiveQuest {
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
    let kills = goals(quest).map(|(number, _)| (number, 0)).collect();
    let update = QuestJournalUpdate {
        kind: QUEST_UPDATE_ADD,
        quest_id: id,
        quest: Some(record(quest, &kills)),
    };
    let journals = &mut world.state_mut::<Journals>().0;
    if journals.get(character).is_none() {
        journals.insert(character, Journal::default());
    }
    let journal = journals.get_mut(character).expect("it has one now");
    journal.taken.insert(id, kills);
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
    journal.finished.insert(id);
    let update = QuestJournalUpdate {
        kind: QUEST_UPDATE_END,
        quest_id: id,
        quest: None,
    };
    world.send(session, Packet::QuestJournalUpdate(update));
}
