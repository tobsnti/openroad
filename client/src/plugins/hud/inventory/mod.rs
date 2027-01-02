//! In-game inventory + equipment window (hotkey I): item grid with bag pages,
//! gold row, equipment slots around a live paper-doll, item tooltips, and
//! drag-and-drop moves confirmed by the server (0x7034/0xB034). Layout
//! hand-transcribed from resinfo/ifinventory.txt and resinfo/ifequipment.txt.

pub mod avatar;
pub mod drop_item;
pub mod locks;
pub mod model;
pub mod news;
pub mod out_of_reach;
pub mod paperdoll;
pub mod split;
pub mod tidy;
pub mod tooltip;
pub mod ui;
pub mod use_on_item;
pub mod wear;
pub mod white_values;

use std::time::Duration;

use bevy::picking::PickingSystems;
use bevy::prelude::*;
use bevy::time::common_conditions::on_timer;

use crate::core::keys::KeyAppExt;
use crate::plugins::camera::CameraLayers;
use crate::plugins::cursor::pointer_over_ui;

/// Self-registration for the inventory window (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct InventoryPlugin;

impl Plugin for InventoryPlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        app.init_resource::<model::InventoryState>()
            .add_key_action(model::INVENTORY_KEY)
            .init_resource::<paperdoll::PaperDollYaw>()
            .init_resource::<paperdoll::TriedLooks>()
            .init_resource::<use_on_item::PendingItemUse>()
            .init_resource::<use_on_item::UseOnItemConfirm>()
            .init_resource::<drop_item::DropConfirm>()
            .init_resource::<split::SplitPrompt>()
            .init_resource::<news::BagNews>()
            .init_resource::<tidy::Tidying>()
            .add_message::<locks::TurnLock>()
            .add_message::<drop_item::DroppedOnNothing>()
            .add_message::<wear::DurabilityChanged>()
            .add_systems(OnEnter(SceneState::GameWorld), ui::spawn_inventory_window)
            .add_systems(OnExit(SceneState::GameWorld), ui::cleanup_inventory_window)
            // The inventory also runs in the World dev sandbox (its player has
            // no CharacterInfo, so the grid stays empty there, but the window,
            // paper-doll and hotkey are exercised).
            .add_systems(
                OnEnter(SceneState::WorldSandbox),
                ui::spawn_inventory_window,
            )
            .add_systems(
                OnExit(SceneState::WorldSandbox),
                ui::cleanup_inventory_window,
            )
            .add_systems(
                Update,
                // Grouped only because Bevy implements the system-tuple traits
                // up to 20 elements and this window is past that; the groups
                // carry no ordering between them (the schedule was already
                // unordered here). A 21st entry in either goes into a new
                // group rather than growing one.
                (
                    (
                        model::toggle_inventory,
                        use_on_item::cancel_armed_item,
                        use_on_item::sync_use_on_item_confirm,
                        model::on_gold_update,
                        model::on_inventory_operation_response,
                        model::on_inventory_deltas,
                        model::on_item_consumed,
                        model::on_entity_equip,
                        model::on_entity_unequip,
                        ui::apply_inventory_visibility,
                        ui::apply_avatar_view,
                        (ui::refresh_inventory, wear::mark_slots)
                            .chain()
                            .run_if(ui::inventory_needs_refresh),
                        (tooltip::refresh_tooltip, tooltip::position_tooltip).chain(),
                        paperdoll::maintain_paperdoll_clone,
                        paperdoll::tag_meshes::<
                            paperdoll::PaperDollClone,
                            { CameraLayers::PaperDoll as usize },
                        >,
                        paperdoll::aim_paperdoll_camera,
                        (
                            paperdoll::update_paperdoll_activity,
                            paperdoll::mark_dressed_paperdoll,
                        )
                            .chain(),
                    ),
                    // The drop-to-ground flow: detect, raise, draw, dismiss.
                    (
                        drop_item::detect_drop_on_nothing.run_if(not(pointer_over_ui)),
                        drop_item::on_ground_drop_release.after(drop_item::detect_drop_on_nothing),
                        drop_item::sync_drop_confirm,
                        drop_item::cancel_drop_confirm,
                    ),
                    // Its own group: the first is at Bevy's 20-system tuple
                    // limit and the second is the drop-to-ground flow, which
                    // this has nothing to do with.
                    (
                        // The next stack comes behind the last arrow of the one before.
                        model::predict_ammo_consumption
                            .before(model::on_inventory_operation_response),
                        model::run_times.run_if(on_timer(Duration::from_secs(1))),
                        paperdoll::turn_paperdoll,
                        wear::flash_repaired,
                        wear::wear_from_quickslot,
                        (news::watch_the_bag, news::show_news).chain(),
                        tidy::tidy_the_bag.after(model::on_inventory_operation_response),
                        tidy::show_button,
                        split::sync_split_modal,
                        split::watch_split_modal,
                        (locks::keep_locks, locks::show_locks).chain(),
                    ),
                )
                    .run_if(super::hud_scenes.or_else(in_state(SceneState::WorldSandbox))),
            )
            .add_systems(
                PreUpdate,
                locks::put_locked_back
                    .after(PickingSystems::Last)
                    .run_if(super::hud_scenes.or_else(in_state(SceneState::WorldSandbox))),
            )
            // After every system that can start a carry, so a ghost spawned at
            // the logical pointer is in UI pixels before it is first drawn.
            .add_systems(
                PostUpdate,
                ui::update_drag_ghost
                    .before(bevy::ui::UiSystems::Layout)
                    .run_if(super::hud_scenes.or_else(in_state(SceneState::WorldSandbox))),
            )
            .add_systems(
                PostUpdate,
                drop_item::put_back_over_windows
                    .run_if(super::hud_scenes.or_else(in_state(SceneState::WorldSandbox)))
                    .run_if(pointer_over_ui),
            )
            // Ungated on purpose: it only reaps entities that already carry
            // the marker, and the split box is a root of its own, so a scene
            // change must not be able to leave its scrim on screen.
            .add_systems(PostUpdate, split::despawn_closing_split);
    }
}
