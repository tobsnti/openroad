//! Idea: an offline preview of the auto-potion window with mock settings, to see
//! and use its controls without a server. Run with `SCENE=ui_testing`. The
//! window's own Update systems already run in `SceneState::UiTesting`, so this
//! only seeds `AutoPotionSettings`, spawns the window and opens it.

use bevy::prelude::*;

use crate::plugins::hud::autopotion::model::{AutoPotion, AutoPotionSettings, AutoPotionState};
use crate::plugins::hud::autopotion::ui::spawn_autopotion_window;
use crate::scenes::SceneState;

pub struct AutoPotionUiPreviewPlugin;

impl Plugin for AutoPotionUiPreviewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            OnEnter(SceneState::UiTesting),
            (seed_mock_settings, spawn_autopotion_window).chain(),
        );
    }
}

/// No two rows alike: HP on from the first slot, MP off, the cure on from the
/// last slot, and the player's own delay.
fn seed_mock_settings(
    mut settings: ResMut<AutoPotionSettings>,
    mut state: ResMut<AutoPotionState>,
) {
    let potion = |on, percent, slot| AutoPotion { on, percent, slot };
    *settings = AutoPotionSettings {
        potions: [
            potion(true, 70, 0),
            potion(false, 35, 11),
            potion(true, 0, 39),
        ],
        own_delay: true,
        delay: 15,
    };
    state.open = true;
}
