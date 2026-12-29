//! What the player hears and reads of the war for the fortresses: the notices of its plan, of a
//! seal that falls, of a structure that is destroyed and of an application ([`news`]), the two
//! counters of the war in the window of the player ([`countdown`]), and the window in which the
//! master of a guild applies for it ([`apply`]).

mod apply;
mod countdown;
mod news;

use bevy::prelude::*;

use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// The name of a fortress, by its id in `siegefortress.txt`.
fn fortress_name(tables: &Tables, fortress_id: u32) -> Option<&str> {
    let fortress = tables.fortresses.get(fortress_id)?;
    tables.text_names.name(&fortress.name_key)
}

pub struct SiegeHudPlugin;

impl Plugin for SiegeHudPlugin {
    fn build(&self, app: &mut App) {
        let told = (
            news::tell_war_news,
            countdown::tell_countdowns,
            countdown::spawn_icon,
            countdown::show_icon,
        );
        let window = (apply::show_window, apply::show_contents).chain();
        app.add_systems(
            OnEnter(SceneState::GameWorld),
            (countdown::request_layout, apply::request_layouts),
        )
        .add_systems(OnExit(SceneState::GameWorld), apply::close)
        .add_systems(Update, told.run_if(in_state(SceneState::GameWorld)))
        .add_systems(Update, window.run_if(in_state(SceneState::GameWorld)));
    }
}
