//! What items we may change in our side of a trade, and what that asks of the server.
//!
//! The rules are the original client's `[F OpenVSRO, e404152d5: CIFExchange, CIFInventory]`. It
//! also refuses an item that cannot be traded. Here the server does, and the player is told why.

use packets::agent::inventory::{
    ExchangePutRequest, ExchangeTakeBackRequest, InventoryOperationRequest as Request, LastByte,
};

use super::model::ExchangeSession;
use crate::plugins::net::inventory::{Inventory, BAG_FIRST_SLOT};

/// The item in the bag's `slot` into our offer.
pub fn put(session: &ExchangeSession, inventory: &Inventory, slot: u8) -> Option<Request> {
    let in_bag = slot >= BAG_FIRST_SLOT && inventory.get(slot).is_some();
    let free = in_bag && !session.offers(slot);
    (session.offer_open() && free).then_some(Request::InventoryToExchange(ExchangePutRequest {
        source: slot,
        number: LastByte(None),
    }))
}

/// Item `number` of our offer back into the bag.
pub fn take_back(session: &ExchangeSession, number: u8) -> Option<Request> {
    let offered = session.own_items.iter().any(|own| own.item.slot == number);
    (session.offer_open() && offered).then_some(Request::ExchangeToInventory(
        ExchangeTakeBackRequest { number },
    ))
}

#[cfg(test)]
mod tests {
    use bevy::prelude::default;
    use packets::agent::exchange::StagedItem;

    use super::super::model::test::item;
    use super::*;

    /// Item 42 of bag slot 20 is in the offer, as number 0.
    fn session() -> ExchangeSession {
        ExchangeSession {
            own_items: vec![StagedItem {
                bag_slot: 20,
                item: item(0, 42),
            }],
            ..default()
        }
    }

    /// Something worn in slot 0, and slots 20 and 21 of the bag filled.
    fn inventory() -> Inventory {
        let mut slots = vec![None; 45];
        for slot in [0, 20, 21] {
            slots[usize::from(slot)] = Some(item(slot, 42));
        }
        Inventory { slots, ..default() }
    }

    #[test]
    fn only_what_lies_in_the_bag_goes_into_the_offer() {
        let session = session();
        let inventory = inventory();
        let sent = |slot| put(&session, &inventory, slot);
        assert_eq!(
            sent(21),
            Some(Request::InventoryToExchange(ExchangePutRequest {
                source: 21,
                number: LastByte(None),
            }))
        );
        assert_eq!(sent(20), None, "already offered");
        assert_eq!(sent(22), None, "an empty slot");
        assert_eq!(sent(0), None, "worn");
    }

    #[test]
    fn only_an_item_of_the_offer_comes_back() {
        let session = session();
        assert_eq!(
            take_back(&session, 0),
            Some(Request::ExchangeToInventory(ExchangeTakeBackRequest {
                number: 0
            }))
        );
        assert_eq!(take_back(&session, 1), None);
    }

    #[test]
    fn nothing_changes_once_our_side_is_locked() {
        let locked = ExchangeSession {
            own_confirmed: true,
            ..session()
        };
        assert_eq!(put(&locked, &inventory(), 21), None);
        assert_eq!(take_back(&locked, 0), None);
    }
}
