pub mod chat;
pub mod model;
pub mod net;
pub mod network_question;
pub mod owner;
pub mod stock;
pub mod ui;
pub mod wording;

use bevy::prelude::*;

use crate::core::chat::ChatAppExt;
use crate::core::hands::HandsAppExt;
use crate::plugins::hud::focus::{close_focused_window_on_esc, confirm_focused_dialog_on_enter};
use crate::scenes::SceneState;

/// Self-registration for the player stall window (#558 registry, #779).
pub struct StallPlugin;

impl Plugin for StallPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<model::StallState>()
            .init_resource::<owner::RequestedStallTitle>()
            .init_resource::<network_question::NetworkQuestion>()
            .init_resource::<stock::StockModal>()
            .init_resource::<stock::StallCarry>()
            .init_resource::<wording::StallWording>()
            .init_resource::<chat::StallLines>()
            .init_resource::<chat::StallPeople>()
            .add_message::<owner::OpenStallCommand>()
            .add_chat_command(owner::STALL_COMMAND)
            .hold_hands_while(|state: Res<model::StallState>| state.open)
            .add_systems(OnExit(SceneState::GameWorld), ui::cleanup_stall)
            .add_systems(PostUpdate, ui::despawn_closing_stall)
            // The chat's field has Enter and Escape ahead of the windows.
            .add_systems(
                Update,
                chat::say
                    .before(confirm_focused_dialog_on_enter)
                    .before(close_focused_window_on_esc)
                    .run_if(super::hud_scenes),
            )
            .add_systems(
                Update,
                (
                    // server-driven throughout: the window opens on the
                    // server's snapshot and closes on the leave ack, never on
                    // a click (#780). The snapshot goes ahead of whatever
                    // changes it in the same frame.
                    net::on_stall_talk_response,
                    (owner::stall_by_chat, owner::on_open_stall_command).chain(),
                    owner::on_stall_create_response,
                    owner::on_stall_update_response,
                    owner::on_entity_stall_title_update,
                    (chat::on_people, chat::on_lines).chain(),
                    // the ack takes the item out of the row that the action
                    // behind it clears
                    net::on_stall_buy_response,
                    net::on_stall_entity_action,
                    // whatever ends the visit empties the rows, so a sale of
                    // the same frame goes ahead of it
                    (
                        net::on_stall_leave_response,
                        net::on_taken_off,
                        owner::on_stall_destroy_response,
                        owner::on_entity_stall_destroy,
                    )
                        .chain(),
                    ui::spawn_stall_window.run_if(ui::open_pending_stall),
                    (
                        ui::open_bag_with_stall,
                        ui::refresh_stall_window,
                        ui::track_stall_hover,
                    ),
                    (chat::build_chat, chat::refresh_chat).chain(),
                    // after the window, so a drop sees this frame's hover and
                    // the box is rebuilt in the same frame it is raised
                    (
                        stock::stock_drop_on_stall,
                        // the take-down carry, mirror of the drop above: the
                        // ghost follows the cursor and the release routes it
                        stock::update_stall_ghost,
                        stock::finish_stall_carry,
                        stock::clear_stock_with_stall,
                        stock::sync_stock_modal,
                        stock::watch_price,
                    )
                        .chain(),
                    (wording::sync_wording_box, network_question::draw_question).chain(),
                )
                    .chain()
                    .run_if(super::hud_scenes),
            );
    }
}
