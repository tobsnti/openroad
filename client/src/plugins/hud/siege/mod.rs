//! What the player hears and reads of the war for the fortresses: the notices of its plan, of a
//! seal that falls, of a structure that is destroyed and of an application ([`news`]), the two
//! counters of the war in the window of the player ([`countdown`]), the window in which the
//! master of a guild applies for it ([`apply`]), and the button that takes a barricade down
//! ([`barricade`]).

mod apply;
mod barricade;
mod countdown;
mod news;

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use packets::agent::siege_request::SiegeRequest;

use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// The name of a fortress, by its id in `siegefortress.txt`.
fn fortress_name(tables: &Tables, fortress_id: u32) -> Option<&str> {
    let fortress = tables.fortresses.get(fortress_id)?;
    tables.text_names.name(&fortress.name_key)
}

/// The key of a row of `textuisystem.txt`, and the English text of it for where none is loaded.
type UiText = (&'static str, &'static str);

/// On a button: what a press asks, and the request that a yes sends.
#[derive(Component, Clone, Debug, PartialEq)]
struct Ask {
    request: SiegeRequest,
    lines: Vec<String>,
}

/// A press asks first: the request goes out when the box is answered with yes.
fn on_press(press: On<Activate>, asks: Query<&Ask>, mut pending: ResMut<PendingPetition>) {
    if let Ok(Ask { request, lines }) = asks.get(press.entity) {
        let (request, lines) = (request.clone(), lines.clone());
        pending.0 = Some(Question::Fortress { request, lines });
    }
}

pub struct SiegeHudPlugin;

impl Plugin for SiegeHudPlugin {
    fn build(&self, app: &mut App) {
        let told = (
            news::tell_war_news,
            news::tell_removals,
            barricade::show_button,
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
