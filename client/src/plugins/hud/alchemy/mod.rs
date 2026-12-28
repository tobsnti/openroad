mod elementation;
pub mod enchant;
mod fits;
mod glow;
pub mod grant;
mod material;
pub mod model;
pub mod outcome;
pub mod probability;
mod tablet;
pub mod ui;

use bevy::prelude::*;

/// Self-registration for the alchemy box (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct AlchemyPlugin;

impl Plugin for AlchemyPlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        app.add_plugins(enchant::EnchantPlugin)
            .add_plugins(UiMaterialPlugin::<glow::GlowMaterial>::default())
            .init_resource::<model::AlchemyState>()
            .init_resource::<glow::AlchemyGlow>()
            .init_resource::<grant::GrantState>()
            .add_systems(
                OnExit(SceneState::GameWorld),
                (ui::cleanup_alchemy, grant::cleanup_grant),
            )
            .add_systems(
                PostUpdate,
                (ui::despawn_closing_alchemy, grant::despawn_closing_grant),
            )
            .add_systems(
                Update,
                (
                    model::toggle_alchemy_window
                        .run_if(not(crate::plugins::settings::keymap::text_field_focused)),
                    // The fuse ack presenter is a HUD system (it writes system
                    // messages and reads the box's page state), so it is gated on
                    // the world scene like the rest of this module.
                    outcome::apply_fuse_response,
                    elementation::tell_refusal,
                    material::follow_stacks,
                    model::release_what_left,
                    model::cancel_when_closed,
                    ui::sync_alchemy_window,
                    (glow::light_the_fuse, glow::draw_glow)
                        .chain()
                        .after(ui::sync_alchemy_window),
                    (ui::place_drop_on_alchemy, ui::track_alchemy_hover),
                    grant::sync_grant_window,
                    grant::place_drop_on_grant,
                )
                    .run_if(super::hud_scenes),
            );
    }
}
