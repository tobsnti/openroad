//! What the player hears and reads of the war for the fortresses: the notices of its plan, of a
//! seal that falls and of a structure that is destroyed ([`news`]), and the two counters of the
//! war in the window of the player ([`countdown`]).

mod countdown;
mod news;

use bevy::prelude::*;

use crate::scenes::SceneState;

pub struct SiegeHudPlugin;

impl Plugin for SiegeHudPlugin {
    fn build(&self, app: &mut App) {
        let told = (
            news::tell_war_news,
            countdown::tell_countdowns,
            countdown::spawn_icon,
            countdown::show_icon,
        );
        app.add_systems(OnEnter(SceneState::GameWorld), countdown::request_layout)
            .add_systems(Update, told.run_if(in_state(SceneState::GameWorld)));
    }
}
