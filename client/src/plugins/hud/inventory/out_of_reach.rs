//! What the player cannot take from the bag, though it still lies there: what we offered in a trade,
//! and what waits for the merchant of consigned goods.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::plugins::hud::consignment::model::Consignment;
use crate::plugins::hud::exchange::model::ExchangeState;

#[derive(SystemParam)]
pub struct OutOfReach<'w> {
    trade: Res<'w, ExchangeState>,
    consignment: Res<'w, Consignment>,
}

impl OutOfReach<'_> {
    pub fn is_changed(&self) -> bool {
        self.trade.is_changed() || self.consignment.is_changed()
    }

    /// Whether this is so for the item in a `slot` of the bag.
    pub fn holds(&self, slot: u8) -> bool {
        let session = self.trade.session.as_ref();
        session.is_some_and(|session| session.offers(slot)) || self.consignment.holds(slot)
    }
}
