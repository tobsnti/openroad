//! What the client of a character is told when it comes further with a quest.

use packets::agent::character_data::{
    ActiveQuest, OBJECTIVE_COMPLETED, OBJECTIVE_DONE, QUEST_HAS_NPCS, QUEST_HAS_OBJECTIVES,
    QUEST_HAS_STATE, QUEST_HAS_TIME, QUEST_NO_TIME_LIMIT,
};
use packets::agent::ingame::ServerTime;
use packets::agent::quest::{QuestJournalUpdate, QuestNotice, QUEST_UPDATE_CHANGE};
use packets::Packet;

use super::journal::{often, record, DONE};
use super::text;
use crate::quests::{Quest, Text};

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
    let turned = before.state != after.state;
    let done = after.state == Some(DONE);
    let change = |quest_type, blocks| change(quest, times, quest_type, blocks);
    // The client forgets the NPCs of a quest with every change that does not name them
    // [F OpenVSRO, e404152d5].
    let (ways, target_npcs) = match done {
        true => (0, Vec::new()),
        false => (after.quest_type & QUEST_HAS_NPCS, after.target_npcs.clone()),
    };
    let mut news = Vec::new();
    if turned && !done {
        let state = ActiveQuest {
            state: after.state,
            target_npcs: target_npcs.clone(),
            ..Default::default()
        };
        news.push(change(QUEST_HAS_STATE | ways, state));
    }
    if !objectives.is_empty() {
        let lines = ActiveQuest {
            objectives,
            target_npcs,
            ..Default::default()
        };
        news.push(change(QUEST_HAS_OBJECTIVES | ways, lines));
    }
    if turned && done {
        if let Some(text) = text(quest, Text::Done) {
            news.push(QuestNotice { text }.into());
        }
        let state = ActiveQuest {
            state: after.state,
            target_npcs: after.target_npcs,
            ..Default::default()
        };
        news.push(change(QUEST_HAS_STATE | QUEST_HAS_NPCS, state));
    }
    news
}

/// What the client is told when the character, which finished `quest` `times` before, has
/// `minutes` left for it, or has no such limit any more.
pub(super) fn time_left(quest: &Quest, times: u32, minutes: Option<u32>) -> Packet {
    let left = ActiveQuest {
        time_remain: Some(minutes.map_or(QUEST_NO_TIME_LIMIT, time)),
        ..Default::default()
    };
    change(quest, times, QUEST_HAS_TIME, left)
}

/// So many `minutes`, less than a day, as [`ActiveQuest::time_remain`] has them.
pub(super) fn time(minutes: u32) -> ServerTime {
    let (hours, minutes) = (minutes / 60, minutes % 60);
    ServerTime {
        packed: hours << 15 | minutes << 20,
    }
}

/// The `blocks` of the type `quest_type` changed for `quest`, which the character finished
/// `times` before.
fn change(quest: &Quest, times: u32, quest_type: u8, blocks: ActiveQuest) -> Packet {
    Packet::QuestJournalUpdate(QuestJournalUpdate {
        kind: QUEST_UPDATE_CHANGE,
        quest_id: quest.id,
        quest: Some(ActiveQuest {
            ref_id: quest.id,
            achievements: often(quest, times),
            quest_type,
            ..blocks
        }),
    })
}
