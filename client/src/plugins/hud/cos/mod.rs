pub mod carry;
pub mod info;
pub mod inventory;
pub mod model;
pub mod name;
pub mod setup;
pub mod state;
pub mod ui;
pub mod unsummon_confirm;

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::common_conditions::on_timer;

use crate::plugins::cursor::pointer_over_ui;

/// Self-registration for the COS (pet) window (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct CosPlugin;

impl Plugin for CosPlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        app.init_resource::<model::CosWindowState>()
            .init_resource::<state::CosState>()
            .init_resource::<setup::CosSetupState>()
            .init_resource::<inventory::CosBagPage>()
            .init_resource::<carry::CosCarry>()
            .init_resource::<super::cos_command::CosBarSubject>()
            .init_resource::<crate::plugins::net::job::OwnTrade>()
            .init_resource::<unsummon_confirm::CosUnsummonConfirm>()
            .add_systems(OnEnter(SceneState::GameWorld), ui::spawn_cos_window)
            .add_systems(
                OnExit(SceneState::GameWorld),
                (
                    ui::cleanup_cos_window,
                    unsummon_confirm::cleanup_cos_unsummon_confirm,
                ),
            )
            .add_systems(PostUpdate, carry::finish_cos_carry)
            .add_systems(
                Update,
                (
                    model::toggle_cos_window
                        .run_if(not(crate::plugins::settings::keymap::text_field_focused)),
                    ui::apply_cos_visibility,
                    // 0x30C8/0x30C9 -> CosState -> the info page's statics
                    state::on_pet_data,
                    state::on_pet_update,
                    // 0x30C9 arm 2 (whole-bag refresh) needs the itemdata
                    // resolver, so it is its own system
                    state::apply_cos_bag_refresh,
                    // 0xB034 pick-pet bag ops -> the COS bag + the inventory
                    state::apply_cos_bag_ops,
                    info::apply_cos_info,
                    info::show_parts,
                    info::show_rent.run_if(
                        on_timer(Duration::from_secs(1))
                            .or_else(resource_changed::<state::CosState>),
                    ),
                    name::enable_name_button,
                    inventory::draw_bag_page,
                    inventory::refresh_cos_inventory,
                    inventory::show_stars,
                    carry::put_drop_on_cos,
                    carry::throw_away.run_if(not(pointer_over_ui)),
                    carry::tell_tooltip,
                    // ifcossetup.txt page: 0x30C8/0xB420 -> the flag controls
                    setup::apply_cos_settings,
                    setup::refresh_cos_setup,
                    // The confirm in front of a destructive unsummon: the bar
                    // writes the pending uid, this draws the box, and the
                    // stale-drop keeps Yes from naming a COS that is gone.
                    unsummon_confirm::drop_stale_unsummon_confirm,
                    unsummon_confirm::sync_cos_unsummon_confirm,
                )
                    .run_if(
                        in_state(SceneState::GameWorld).or_else(in_state(SceneState::UiTesting)),
                    ),
            );
    }
}
