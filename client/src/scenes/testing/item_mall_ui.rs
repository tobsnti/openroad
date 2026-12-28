//! Idea: an offline preview of the item mall. Run with `SCENE=ui_testing`. Its tabs and its goods
//! come from the player's own tables, which the scene loads like any other.
//!
//! **Mock:** the silk, for `0x3153` never comes here, and who plays. The numbers differ from each
//! other, so that each line shows its own.

use bevy::prelude::*;

use crate::plugins::hud::item_mall::{buy, menu, window, ItemMallState};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::net::silk::{SilkBalance, SilkCounters};
use crate::scenes::SceneState;

pub struct ItemMallUiPreviewPlugin;

impl Plugin for ItemMallUiPreviewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            OnEnter(SceneState::UiTesting),
            (
                window::request_layouts,
                menu::request_layouts,
                buy::request_layouts,
                open_mall,
            ),
        );
    }
}

fn open_mall(
    mut balance: ResMut<SilkBalance>,
    mut vitals: ResMut<PlayerVitals>,
    mut state: ResMut<ItemMallState>,
) {
    balance.0 = Some(SilkCounters {
        own: 1_000_000_500,
        gift: 50_000,
        point: 1_250,
    });
    vitals.name = "Tobsnti".to_string();
    vitals.level = 40;
    state.open = true;
}
