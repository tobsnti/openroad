//! Idea: an offline preview of the quest reward picker. The Update systems are
//! already gated to also run in `SceneState::UiTesting`, so this only opens the
//! window on a real quest id.
//!
//! `QNO_CH_SHAMAN_1` (quest 9) is one of the **17** quests that let the player pick
//! one item. The preview shows all 14, of both countries, which is the most a quest
//! of the real `refquestrewarditems.txt` has. Run with `SCENE=ui_testing`.

use bevy::prelude::*;

use crate::plugins::hud::quest_reward::QuestRewardState;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

pub struct QuestRewardUiPreviewPlugin;

impl Plugin for QuestRewardUiPreviewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(SceneState::UiTesting), open_reward_preview);
    }
}

/// `QNO_CH_SHAMAN_1`, `refqusetreward.txt` row id 9.
const PREVIEW_QUEST: u32 = 9;

fn open_reward_preview(tables: Res<Tables>, mut state: ResMut<QuestRewardState>) {
    state.quest = Some(PREVIEW_QUEST);
    state.items = tables.quest_rewards.items(PREVIEW_QUEST).to_vec();
    state.selected = None;
}
