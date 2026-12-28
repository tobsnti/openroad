pub mod carry;
pub mod model;
pub mod offer;
pub mod ui;
pub mod words;

use bevy::prelude::*;

/// Self-registration for the player-exchange (trade) window (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct ExchangePlugin;

impl Plugin for ExchangePlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        app.init_resource::<model::ExchangeState>()
            .init_resource::<carry::TakeBack>()
            .add_systems(OnExit(SceneState::GameWorld), ui::cleanup_exchange)
            .add_systems(
                PostUpdate,
                (ui::despawn_closing_exchange, carry::finish_take_back),
            )
            // server-driven throughout: it opens on 0x3085 and closes only on
            // an ack/cancel, never on a click (docs/re/systems/exchange.md §3)
            .add_systems(
                Update,
                (
                    model::on_invite_response,
                    model::on_exchange_started,
                    model::on_items,
                    model::on_partner_gold,
                    model::on_own_gold,
                    model::on_partner_confirmed,
                    model::on_confirm_response,
                    model::on_approve_response,
                    model::on_exchange_completed,
                    model::on_exchange_canceled,
                    model::on_exit_response,
                    carry::put_drop_on_exchange,
                    (ui::sync_exchange_window, ui::track_exchange_hover),
                    // behind the end of the trade, or it would begin once more
                    words::tell_trade.after(model::on_exchange_completed),
                    words::tell_to_check.after(model::on_confirm_response),
                )
                    .run_if(super::hud_scenes),
            );
    }
}
