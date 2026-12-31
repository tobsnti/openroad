#[allow(
    dead_code,
    reason = "called by the window of the renderer in slice 3 of plan M3.5"
)]
pub mod actions;
pub mod gold;
pub mod model;
pub mod ui;
pub mod view;
pub mod windows;

use bevy::prelude::*;

use crate::core::hands::HandsAppExt;

/// Self-registration for the storage (warehouse) window (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct StoragePlugin;

impl Plugin for StoragePlugin {
    fn build(&self, app: &mut App) {
        use crate::plugins::hud::focus::confirm_focused_dialog_on_enter;
        use crate::scenes::SceneState;

        app.init_resource::<model::StorageState>()
            .init_resource::<model::StorageDataBuffer>()
            .init_resource::<model::StorageHoveredItem>()
            .init_resource::<ui::StorageCarry>()
            .init_resource::<gold::GoldModal>()
            .hold_hands_while(|state: Res<model::StorageState>| state.session.is_some())
            .add_systems(OnExit(SceneState::GameWorld), ui::cleanup_storage)
            .add_systems(PostUpdate, ui::despawn_closing_storage)
            .add_systems(
                Update,
                (
                    model::open_storage,
                    model::close_storage_with_dialog,
                    model::on_storage_data_ack,
                    // chained: begin/chunk/end usually land in ONE frame, and
                    // an unordered tuple let `end` parse before `chunk` had
                    // filled the buffer (playtest: a real 0x3049 decoded as
                    // "0 bytes")
                    (
                        model::on_storage_begin,
                        model::on_storage_chunk,
                        model::on_storage_end,
                        model::on_storage_room,
                    )
                        .chain(),
                    model::on_storage_response,
                    ui::sync_storage_window,
                    ui::deposit_drop_on_storage,
                    ui::finish_storage_carry,
                    ui::update_storage_ghost,
                    gold::sync_gold_modal,
                    gold::watch_gold_modal,
                    ui::end_carry_with_storage,
                    ui::track_storage_hover,
                )
                    .run_if(super::hud_scenes),
            )
            .add_systems(Update, view::refresh_shown.run_if(super::hud_scenes))
            .add_systems(
                Update,
                gold::keep_enter_from_throwing
                    .before(confirm_focused_dialog_on_enter)
                    .run_if(super::hud_scenes),
            );
    }
}
