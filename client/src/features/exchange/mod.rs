//! The trade between two players (P11, KONZEPT/06 §6.4.8). Its window is still
//! `plugins::hud::exchange`'s.

pub mod model;
pub mod net;
pub mod windows;

use bevy::prelude::*;

use crate::core::hands::HandsAppExt;

/// Where the trade hangs itself into the app.
#[derive(Default)]
pub struct ExchangePlugin;

impl Plugin for ExchangePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<model::ExchangeState>()
            .hold_hands_while(|state: Res<model::ExchangeState>| state.session.is_some())
            .add_systems(
                Update,
                (
                    net::on_invite_response,
                    net::on_exchange_started,
                    net::on_items,
                    net::on_partner_gold,
                    net::on_own_gold,
                    net::on_partner_confirmed,
                    net::on_confirm_response,
                    net::on_approve_response,
                    net::on_exchange_completed,
                    net::on_exchange_canceled,
                    net::on_exit_response,
                    net::on_game_reset,
                ),
            );
    }
}
