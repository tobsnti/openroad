//! The trade between two players (P11, KONZEPT/06 §6.4.8). Its window, and
//! the registration of the handlers in [`model`], are still
//! `plugins::hud::exchange`'s.

pub mod model;

use bevy::prelude::*;

/// Where the trade hangs itself into the app.
#[derive(Default)]
pub struct ExchangePlugin;

impl Plugin for ExchangePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<model::ExchangeState>();
    }
}
