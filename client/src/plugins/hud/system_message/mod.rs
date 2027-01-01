//! The system messages (`CIFSystemMessage`, id 68): `model` owns the log, the message classes and
//! the printf-template formatter, `lines` composes what is told, `ui` is the window at the lower
//! right and `filter` the board on which the player picks the classes it shows. Whoever applies a
//! packet pushes its line, or hands a refusal to `refusals`. What the player has to confirm stands
//! in a box, which is `alarm`.

pub mod alarm;
pub mod filter;
pub mod lines;
pub mod model;
pub mod refusals;
pub mod ui;

use bevy::prelude::*;

use crate::plugins::cursor::pointer_over_ui;
use crate::plugins::error_text::Refusal;
use crate::scenes::SceneState;

/// Self-registration for the system messages (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct SystemMessagePlugin;

impl Plugin for SystemMessagePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<model::SystemMessageLog>()
            .init_resource::<alarm::Alarms>()
            .add_message::<Refusal>()
            .add_message::<alarm::Alarm>()
            .add_systems(OnEnter(SceneState::GameWorld), ui::spawn_window)
            .add_systems(
                OnExit(SceneState::GameWorld),
                (ui::cleanup_window, alarm::forget_alarms),
            )
            .add_systems(
                Update,
                (
                    (ui::build_window, ui::show_new_lines).chain(),
                    ui::show_chrome,
                    (filter::fill_board, filter::show_ticks).chain(),
                    // a window that covers this one keeps the wheel
                    ui::scroll_lines.run_if(not(pointer_over_ui)),
                    alarm::draw_alarm,
                )
                    .run_if(in_state(SceneState::GameWorld)),
            )
            // the offline skill scene refuses casts too and draws the notices
            .add_systems(Update, refusals::show_refusals.run_if(super::hud_scenes));
    }
}
