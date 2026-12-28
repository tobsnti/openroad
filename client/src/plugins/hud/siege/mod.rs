//! What the player hears and reads of the war for the fortresses: the notices of its plan, of a
//! seal that falls and of a structure that is destroyed ([`news`]).

mod news;

use bevy::prelude::*;

use crate::scenes::SceneState;

pub struct SiegeHudPlugin;

impl Plugin for SiegeHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            news::tell_war_news.run_if(in_state(SceneState::GameWorld)),
        );
    }
}
