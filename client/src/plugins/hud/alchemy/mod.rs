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

use crate::core::hands::HandsAppExt;

/// Self-registration for the alchemy box (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct AlchemyPlugin;

impl Plugin for AlchemyPlugin {
    fn build(&self, app: &mut App) {
        use crate::core::keys::KeyAppExt;
        use crate::scenes::SceneState;

        app.add_key_action(model::ALCHEMY_KEY);

        app.add_plugins(enchant::EnchantPlugin)
            .add_plugins(UiMaterialPlugin::<glow::GlowMaterial>::default())
            .init_resource::<model::AlchemyState>()
            .init_resource::<glow::AlchemyGlow>()
            .hold_hands_while(|state: Res<model::AlchemyState>| state.open)
            .hold_hands_while(any_with_component::<grant::GrantWindow>)
            .add_systems(OnEnter(SceneState::GameWorld), grant::request_layout)
            .add_systems(OnExit(SceneState::GameWorld), ui::cleanup_alchemy)
            .add_systems(PostUpdate, ui::despawn_closing_alchemy)
            .add_systems(
                Update,
                (
                    model::toggle_alchemy_window,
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
                    (
                        grant::open_grant,
                        grant::place_costume,
                        grant::read_answer,
                        grant::show_costume,
                        grant::track_costume_hover,
                    )
                        .chain(),
                )
                    .run_if(super::hud_scenes),
            );
    }
}
