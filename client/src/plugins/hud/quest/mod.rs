//! The quest journal window (`KeyQuest`, `Q` by default). State and the pure
//! view functions are in [`model`], the window in [`ui`]. [`clock`] counts the
//! time down that is left for a quest. [`signs`] are over the NPCs of the quests.

mod clock;
pub mod model;
mod signs;
pub mod ui;

use bevy::prelude::*;

/// Self-registration for the quest window. The HUD registry holds one line per
/// window, so this file owns every system the journal needs.
pub struct QuestWindowPlugin;

impl Plugin for QuestWindowPlugin {
    fn build(&self, app: &mut App) {
        use crate::core::keys::KeyAppExt;
        use crate::scenes::SceneState;

        app.add_key_action(model::QUEST_KEY);
        app.add_plugins(signs::QuestSignsPlugin);

        app.init_resource::<model::QuestWindowState>()
            .init_resource::<model::QuestJournal>()
            .init_resource::<clock::QuestClocks>()
            .add_systems(OnEnter(SceneState::GameWorld), ui::spawn_quest_window)
            .add_systems(
                OnExit(SceneState::GameWorld),
                (ui::cleanup_quest_window, model::reset_journal),
            )
            .add_systems(
                Update,
                (
                    model::toggle_quest,
                    model::seed_journal,
                    model::apply_quest_updates,
                    clock::set_clocks,
                    clock::tell_last_minute,
                    model::tell_quest_notices,
                    model::tell_quest_refusals,
                    // Chained so a toggle or a click is painted the same frame.
                    (
                        ui::apply_quest_visibility,
                        ui::refresh_quest_board.run_if(ui::quest_board_needs_refresh),
                        clock::write_time_left,
                    )
                        .chain(),
                )
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}
