//! The trade's packets in (KONZEPT/06 §6.4.1): one system per message, each
//! hands its packet to a transition of [`ExchangeState`] and does only what
//! the state cannot, telling a refusal and settling the bag. They run in every
//! scene, so the trade follows the server whatever is on screen.

use bevy::prelude::*;

use packets::agent::exchange::{
    ExchangeApproveResponse, ExchangeCanceled, ExchangeCompleted, ExchangeConfirmResponse,
    ExchangeExitResponse, ExchangeGoldUpdate, ExchangeItemsUpdate, ExchangePlayerConfirmed,
    ExchangeStarted,
};
use packets::agent::ingame::ExchangeInviteResponse;
use packets::agent::inventory::InventoryOperationResponse;

use super::model::{settle, ExchangeState};
use crate::plugins::error_text::Refusal;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

pub fn on_invite_response(
    mut reader: MessageReader<ExchangeInviteResponse>,
    mut state: ResMut<ExchangeState>,
    mut refusals: MessageWriter<Refusal>,
) {
    for msg in reader.read() {
        refusals.write_batch(state.apply_invite_response(msg));
    }
}

pub fn on_exchange_started(
    mut reader: MessageReader<ExchangeStarted>,
    mut state: ResMut<ExchangeState>,
) {
    for msg in reader.read() {
        state.apply_started(msg);
    }
}

pub fn on_items(
    mut reader: MessageReader<ExchangeItemsUpdate>,
    tables: Res<Tables>,
    mut state: ResMut<ExchangeState>,
) {
    for msg in reader.read() {
        state.apply_items(msg, &tables.item_data);
    }
}

pub fn on_partner_gold(
    mut reader: MessageReader<ExchangeGoldUpdate>,
    mut state: ResMut<ExchangeState>,
) {
    for msg in reader.read() {
        state.apply_partner_gold(msg);
    }
}

pub fn on_own_gold(
    mut reader: MessageReader<InventoryOperationResponse>,
    mut state: ResMut<ExchangeState>,
) {
    for msg in reader.read() {
        state.apply_own_gold(msg);
    }
}

pub fn on_partner_confirmed(
    mut reader: MessageReader<ExchangePlayerConfirmed>,
    mut state: ResMut<ExchangeState>,
) {
    for _ in reader.read() {
        state.apply_partner_confirmed();
    }
}

pub fn on_confirm_response(
    mut reader: MessageReader<ExchangeConfirmResponse>,
    mut state: ResMut<ExchangeState>,
    mut refusals: MessageWriter<Refusal>,
) {
    for msg in reader.read() {
        refusals.write_batch(state.apply_confirm_response(msg));
    }
}

pub fn on_approve_response(
    mut reader: MessageReader<ExchangeApproveResponse>,
    mut state: ResMut<ExchangeState>,
    mut refusals: MessageWriter<Refusal>,
) {
    for msg in reader.read() {
        refusals.write_batch(state.apply_approve_response(msg));
    }
}

/// The bag takes the trade in itself ([`settle`]); the gold comes in 0x304E.
pub fn on_exchange_completed(
    mut reader: MessageReader<ExchangeCompleted>,
    mut state: ResMut<ExchangeState>,
    mut inventories: Query<&mut Inventory, With<Player>>,
) {
    for _ in reader.read() {
        let Some(session) = state.apply_completed() else {
            continue;
        };
        for mut inventory in inventories.iter_mut() {
            if !settle(&mut inventory, &session) {
                warn!("exchange: no free bag slot for a traded item — relog to resync");
            }
        }
    }
}

pub fn on_exchange_canceled(
    mut reader: MessageReader<ExchangeCanceled>,
    mut state: ResMut<ExchangeState>,
    mut refusals: MessageWriter<Refusal>,
) {
    for msg in reader.read() {
        refusals.write_batch(state.apply_canceled(msg));
    }
}

pub fn on_exit_response(
    mut reader: MessageReader<ExchangeExitResponse>,
    mut state: ResMut<ExchangeState>,
    mut refusals: MessageWriter<Refusal>,
) {
    for msg in reader.read() {
        refusals.write_batch(state.apply_exit_response(msg));
    }
}
