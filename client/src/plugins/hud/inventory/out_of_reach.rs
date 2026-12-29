//! What the player cannot take from the bag, though it still lies there: what we offered in a trade,
//! what waits for the merchant of consigned goods, and what stands in our own stall.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::plugins::hud::consignment::model::Consignment;
use crate::plugins::hud::exchange::model::ExchangeState;
use crate::plugins::hud::stall::model::StallState;

#[derive(SystemParam)]
pub struct OutOfReach<'w> {
    trade: Res<'w, ExchangeState>,
    consignment: Res<'w, Consignment>,
    stall: Res<'w, StallState>,
}

impl OutOfReach<'_> {
    pub fn is_changed(&self) -> bool {
        self.trade.is_changed() || self.consignment.is_changed() || self.stall.is_changed()
    }

    /// Whether this is so for the item in a `slot` of the bag.
    pub fn holds(&self, slot: u8) -> bool {
        let session = self.trade.session.as_ref();
        session.is_some_and(|session| session.offers(slot))
            || self.consignment.holds(slot)
            || self.stall.offers(slot)
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::plugins::hud::stall::model::test_row;

    /// The item that our stall has for sale is out of reach until it is sold or taken back,
    /// and another's is not.
    #[test]
    fn what_our_stall_offers_is_out_of_reach() {
        for (owner, held) in [(true, (true, false)), (false, (false, false))] {
            let mut world = World::new();
            world.init_resource::<ExchangeState>();
            world.init_resource::<Consignment>();
            let mut stall = StallState {
                open: true,
                owner,
                ..default()
            };
            // The row of `test_row` lies in the bag's slot 13.
            stall.slots[0] = Some(test_row("Potion", 5, 70));
            world.insert_resource(stall);
            let reach =
                world.run_system_once(|reach: OutOfReach| (reach.holds(13), reach.holds(14)));
            assert_eq!(reach.unwrap(), held, "{owner}");
        }
    }
}
