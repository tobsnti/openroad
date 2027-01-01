//! The S-key skill window: mastery boards with learnable skill cells,
//! SP accounting and drag-to-underbar. The window of a potion that takes
//! skills back has the same boards.

pub mod model;
pub mod practice;
pub mod ui;
pub mod withdrawal;

use bevy::prelude::*;

use crate::core::hands::HandsAppExt;

/// Self-registration for the skill window (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct SkillWindowPlugin;

impl Plugin for SkillWindowPlugin {
    fn build(&self, app: &mut App) {
        use crate::core::keys::KeyAppExt;
        use crate::scenes::SceneState;

        app.add_key_action(model::SKILL_KEY);

        app.init_resource::<model::SkillWindowState>()
            .init_resource::<withdrawal::Withdrawal>()
            .init_resource::<model::SkillTreeRace>()
            .hold_hands_while(|state: Res<withdrawal::Withdrawal>| state.is_in_talk())
            .add_systems(OnEnter(SceneState::GameWorld), ui::spawn_skill_window)
            .add_systems(OnExit(SceneState::GameWorld), ui::cleanup_skill_window)
            // the skill window also lives in the offline Skills test scene
            // (the scene spawns the underbar/target window itself)
            .add_systems(OnEnter(SceneState::Skills), ui::spawn_skill_window)
            .add_systems(OnExit(SceneState::Skills), ui::cleanup_skill_window)
            .add_systems(
                Update,
                (
                    model::toggle_skill_window,
                    model::sync_quickslots_with_book,
                    ui::apply_skill_window_visibility,
                    practice::sync_practice_box,
                    ui::update_skill_tooltip,
                    // before the refresh, so the frame the layout appears
                    // in already paints the board and its numbers
                    (
                        ui::spawn_skill_layout.run_if(any_with_component::<ui::SkillLayoutPending>),
                        ui::refresh_skill_window.run_if(model::skill_window_needs_refresh),
                    )
                        .chain(),
                )
                    .run_if(super::hud_scenes),
            )
            .add_systems(
                Update,
                (
                    withdrawal::open_in_talk,
                    withdrawal::open_by_use,
                    withdrawal::close_with_dialog,
                    withdrawal::sync_withdrawal_window,
                    withdrawal::show_potion,
                    withdrawal::sync_removal_box,
                    withdrawal::reckon,
                )
                    .chain()
                    .run_if(super::hud_scenes),
            );
    }
}
