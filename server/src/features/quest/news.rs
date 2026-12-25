//! What the client of a character is told when it comes further with a quest.

use packets::agent::character_data::{
    ActiveQuest, OBJECTIVE_COMPLETED, OBJECTIVE_DONE, QUEST_HAS_NPCS, QUEST_HAS_OBJECTIVES,
    QUEST_HAS_STATE,
};
use packets::agent::quest::{QuestJournalUpdate, QuestNotice, QUEST_UPDATE_CHANGE};
use packets::Packet;

use super::journal::{record, DONE};
use super::{text, Text};
use crate::quests::Quest;

/// What the client is told of `quest`, which the character finished `times` before,
/// when it was as far as `before` and is as far as `after` now: only what changed,
/// in the order of the original. A quest that is done says so last, and one that is
/// no longer done says so first.
pub(super) fn news(quest: &Quest, times: u32, before: &[u32], after: &[u32]) -> Vec<Packet> {
    let [before, after] = [before, after].map(|counts| record(quest, times, counts));
    let mut objectives = after.objectives;
    objectives.retain(|objective| !before.objectives.contains(objective));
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
    let turned = before.state != after.state;
    let done = after.state == Some(DONE);
    let mut news = Vec::new();
    if turned && !done {
        news.push(change(ActiveQuest {
            quest_type: QUEST_HAS_STATE,
            state: after.state,
            ..Default::default()
        }));
    }
    if !objectives.is_empty() {
        news.push(change(ActiveQuest {
            quest_type: QUEST_HAS_OBJECTIVES,
            objectives,
            ..Default::default()
        }));
    }
    if turned && done {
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
