//! The hunt for the monsters a quest asks for.

use packets::agent::character_data::{
    ActiveQuest, OBJECTIVE_COMPLETED, OBJECTIVE_DONE, QUEST_HAS_NPCS, QUEST_HAS_OBJECTIVES,
    QUEST_HAS_STATE,
};
use packets::agent::quest::{QuestJournalUpdate, QuestNotice, QUEST_UPDATE_CHANGE};
use packets::Packet;

use super::journal::{goals, record, Journals, Kills, DONE, HUNTING, TAKEN};
use super::{text, Text};
use crate::quests::Quest;
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.on_kill(killed);
}

/// The last hit of the character `killer` killed `monster`. This counts for the
/// killer alone, whoever else hurt it.
fn killed(world: &mut World, killer: u32, monster: u32) {
    let (Some(player), Some(monster)) = (world.player(killer), world.monster(monster)) else {
        return;
    };
    let (character, session) = (player.character.id, player.session);
    let Some(journal) = world.state::<Journals>().0.get(character) else {
        return;
    };
    let mut journal = journal.clone();
    let mut news = Vec::new();
    for quest in world.refdata().quests() {
        let times = journal.times(quest.id);
        if let Some(kills) = journal.taken.get_mut(&quest.id) {
            news.extend(count(quest, times, kills, monster.ref_id));
        }
    }
    if news.is_empty() {
        return;
    }
    world.state_mut::<Journals>().0.insert(character, journal);
    for packet in news {
        world.send(session, packet);
    }
}

/// Adds a kill of `monster` to the `kills` for `quest`, which the character finished
/// `times` before, and says what the client is told: only what changed, in the
/// order of the original.
fn count(quest: &Quest, times: u32, kills: &mut Kills, monster: u32) -> Vec<Packet> {
    let before = record(quest, times, kills);
    for (number, goal) in goals(quest) {
        let kills = kills.entry(number).or_default();
        if goal.monsters.contains(&monster) && *kills < goal.count {
            *kills += 1;
        }
    }
    let after = record(quest, times, kills);
    let mut objectives = after.objectives;
    objectives.retain(|objective| !before.objectives.contains(objective));
    if objectives.is_empty() {
        return Vec::new();
    }
    for objective in &mut objectives {
        if objective.state == OBJECTIVE_DONE {
            objective.state = OBJECTIVE_COMPLETED;
        }
    }
    let change = |blocks: ActiveQuest| {
        Packet::QuestJournalUpdate(QuestJournalUpdate {
            kind: QUEST_UPDATE_CHANGE,
            quest_id: quest.id,
            quest: Some(ActiveQuest {
                ref_id: quest.id,
                achievements: after.achievements,
                ..blocks
            }),
        })
    };
    let mut news = Vec::new();
    if before.state == Some(TAKEN) && after.state == Some(HUNTING) {
        news.push(change(ActiveQuest {
            quest_type: QUEST_HAS_STATE,
            state: after.state,
            ..Default::default()
        }));
    }
    news.push(change(ActiveQuest {
        quest_type: QUEST_HAS_OBJECTIVES,
        objectives,
        ..Default::default()
    }));
    if after.state == Some(DONE) {
        let text = text(quest, Text::Done);
        news.push(QuestNotice { text }.into());
        news.push(change(ActiveQuest {
            quest_type: QUEST_HAS_STATE | QUEST_HAS_NPCS,
            state: after.state,
            target_npcs: after.target_npcs,
            ..Default::default()
        }));
    }
    news
}
