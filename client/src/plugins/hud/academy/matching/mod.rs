//! The board where academies look for members: what the player knows of it ([`model`]), the window
//! ([`ui`]), and the boxes in which a leader writes there and is asked ([`boxes`]).

pub mod boxes;
pub mod model;
#[cfg(test)]
mod tests;
pub mod ui;

use bevy::prelude::*;

use crate::scenes::SceneState;

pub struct MatchingPlugin;

impl Plugin for MatchingPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<model::Matching>()
            .add_systems(OnEnter(SceneState::GameWorld), ui::request_layouts)
            .add_systems(OnExit(SceneState::GameWorld), forget)
            .add_systems(
                Update,
                (
                    (
                        model::on_page,
                        model::on_written,
                        model::on_deleted,
                        model::on_join_ack,
                        model::withdraw_entry,
                    )
                        .chain(),
                    (boxes::ask_leader, boxes::close_join_box, boxes::mark_circle),
                    (
                        ui::show_window,
                        ui::show_pages,
                        ui::show_rows,
                        ui::show_wait,
                        ui::lock_buttons,
                    )
                        .chain(),
                )
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}

/// The next character reads the board anew.
fn forget(mut matching: ResMut<model::Matching>) {
    *matching = default();
}
