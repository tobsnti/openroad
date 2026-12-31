//! The trade's packets in (KONZEPT/06 §6.4.1): one system per message, each
//! hands its packet to a transition of [`ExchangeState`] and does only what
//! the state cannot: looking up who trades, telling a refusal and settling the
//! bag. They run in every scene, so the trade follows the server whatever is
//! on screen.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use packets::agent::exchange::{
    ExchangeApproveResponse, ExchangeCanceled, ExchangeCompleted, ExchangeConfirmResponse,
    ExchangeExitResponse, ExchangeGoldUpdate, ExchangeItemsUpdate, ExchangePlayerConfirmed,
    ExchangeStarted,
};
use packets::agent::ingame::{ExchangeInviteResponse, GameReset};
use packets::agent::inventory::InventoryOperationResponse;
use packets::agent::spawn_reader::GuildTag;

use super::model::{owner_line, settle, ExchangeState, TradeNames};
use crate::plugins::error_text::Refusal;
use crate::plugins::net::entities::{DisplayName, NetworkEntities};
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::textdata::{ClientUiStrings, Tables};

/// The two who trade.
#[derive(SystemParam)]
pub struct Traders<'w, 's> {
    entities: Res<'w, NetworkEntities>,
    near: Query<'w, 's, (&'static DisplayName, Option<&'static GuildTag>)>,
    own: Query<'w, 's, &'static DisplayName, With<Player>>,
    roster: Res<'w, GuildRoster>,
}

impl Traders<'_, '_> {
    /// Whose things lie in each pane, for a trade with `partner`.
    fn names(&self, partner: u32, ui_strings: &ClientUiStrings) -> TradeNames {
        let line = |name: Option<&DisplayName>, guild| {
            name.map_or_else(String::new, |name| owner_line(&name.0, guild, ui_strings))
        };
        let own_guild = self.roster.data.as_ref().map(|guild| &*guild.name);
        let there = self.entities.get(partner);
        let there = there.and_then(|entity| self.near.get(entity).ok());
        let partner_guild = there.and_then(|(_, tag)| tag).map(|tag| &*tag.name);
        TradeNames {
            own_line: line(self.own.single().ok(), own_guild),
            partner_line: line(there.map(|(name, _)| name), partner_guild),
        }
    }
}

pub fn on_invite_response(
    mut reader: MessageReader<ExchangeInviteResponse>,
    traders: Traders,
    tables: Res<Tables>,
    mut state: ResMut<ExchangeState>,
    mut refusals: MessageWriter<Refusal>,
) {
    for msg in reader.read() {
        let names = |partner| traders.names(partner, &tables.ui_strings);
        refusals.write_batch(state.apply_invite_response(msg, names));
    }
}

pub fn on_exchange_started(
    mut reader: MessageReader<ExchangeStarted>,
    traders: Traders,
    tables: Res<Tables>,
    mut state: ResMut<ExchangeState>,
) {
    for msg in reader.read() {
        state.apply_started(msg, |partner| traders.names(partner, &tables.ui_strings));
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

/// Who is taken elsewhere trades no more, whether or not the server says so.
pub fn on_game_reset(mut resets: MessageReader<GameReset>, mut state: ResMut<ExchangeState>) {
    if resets.read().count() > 0 {
        state.session = None;
    }
}
