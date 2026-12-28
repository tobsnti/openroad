//! The item mall: what the user's own data sell for silk ([`model`]), the window that shows it
//! ([`window`]), what the player can do with a good ([`menu`]), and the buying ([`buy`]).

pub mod buy;
mod draw;
pub mod menu;
pub mod model;
pub mod window;

use bevy::prelude::*;

pub use model::ItemMallState;

use crate::scenes::SceneState;

pub struct ItemMallPlugin;

impl Plugin for ItemMallPlugin {
    fn build(&self, app: &mut App) {
        let shows = in_state(SceneState::GameWorld).or_else(in_state(SceneState::UiTesting));
        app.init_resource::<ItemMallState>()
            .init_resource::<buy::Purchase>()
            .add_systems(
                OnEnter(SceneState::GameWorld),
                (
                    window::request_layouts,
                    menu::request_layouts,
                    buy::request_layouts,
                ),
            )
            .add_systems(OnExit(SceneState::GameWorld), forget)
            .add_systems(
                Update,
                (
                    (
                        window::show_window,
                        window::fill_window,
                        window::search,
                        window::show_page,
                        window::show_info,
                        menu::spawn_menu,
                        menu::place_menu,
                    )
                        .chain(),
                    (buy::drop_question, buy::ask, buy::show_due).chain(),
                    buy::on_bought,
                )
                    .run_if(shows),
            );
    }
}

/// The next character has reserved nothing.
fn forget(mut state: ResMut<ItemMallState>, mut purchase: ResMut<buy::Purchase>) {
    *state = default();
    *purchase = default();
}
