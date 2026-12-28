//! The automatic potions and their window (`GDR_AUTO_POTION`).
//!
//! `model.rs` has the settings, `ui.rs` the window that changes them, `drink.rs`
//! what is drunk by them.

pub mod drink;
pub mod model;
pub mod ui;

use bevy::prelude::*;

/// Self-registration for the auto-potion window (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct AutoPotionPlugin;

impl Plugin for AutoPotionPlugin {
    fn build(&self, app: &mut App) {
        use crate::core::keys::KeyAppExt;
        use crate::plugins::hud::player_mini_info::on_entity_bars_update;
        use crate::plugins::net::entities::VitalsSet;
        use crate::scenes::SceneState;

        app.init_resource::<model::AutoPotionState>()
            .add_key_action(model::AUTO_POTION_KEY)
            .init_resource::<model::AutoPotionSettings>()
            .init_resource::<model::AutoPotionDraft>()
            .add_systems(OnEnter(SceneState::GameWorld), ui::spawn_autopotion_window)
            .add_systems(OnExit(SceneState::GameWorld), ui::cleanup_autopotion_window)
            // UiTesting so the offline preview scene exercises the same
            // refresh path with mock settings.
            .add_systems(
                Update,
                (
                    model::seed_autopotion_from_character_info,
                    model::toggle_autopotion_window,
                    ui::apply_autopotion_visibility,
                    ui::refresh_autopotion.run_if(ui::autopotion_needs_refresh),
                )
                    .run_if(
                        in_state(SceneState::GameWorld).or_else(in_state(SceneState::UiTesting)),
                    ),
            )
            .add_systems(
                Update,
                drink::drink
                    .after(on_entity_bars_update)
                    .after(VitalsSet::Authoritative)
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}
