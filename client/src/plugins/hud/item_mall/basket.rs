//! Buying all that the player reserved, one good after the other.
//!
//! The box is that of the original [F OpenVSRO, e404152d5], drawn from the user's own
//! `ifnewitemmallmessagebox.txt`.
//!
//! **Stated deviation (ADR 0009).** A good that the server refuses stays reserved, and so do those
//! after it. The original forgets them all.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use packets::agent::inventory::{
    InventoryOperationRequest, InventoryOperationResponse, InventoryOperationResult,
};

use super::buy::{free_slots, NOT_ENOUGH_SILK, NO_ROOM};
use super::model::{offers, reserved, ItemMallState, Offer, Place};
use crate::assets::resinfo::interface_text::Value;
use crate::net::out::NetOut;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::message_box::{change, MessageBoxes};
use crate::plugins::net::inventory::Inventory;
use crate::plugins::net::server_clock::ServerClock;
use crate::plugins::net::silk::SilkBalance;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

const FILE: &str = "media://resinfo/ifnewitemmallmessagebox.txt";
const SECTION: &str = "AllBuyZzim";
const SIZE: (f32, f32) = (376.0, 272.0);

// The controls the code works with, by their `ID`.
const COUNT: i32 = 2011;
const ROOM: i32 = 2012;
const TOTAL: i32 = 2013;
const CANCEL: i32 = 2016;
const BUY: i32 = 2017;
const NEEDED: [i32; 5] = [COUNT, ROOM, TOTAL, CANCEL, BUY];
/// The line of the points, which nobody can pay with.
const POINTS: [i32; 4] = [1804, 2002, 2006, 2010];

#[derive(Resource, Default)]
pub struct Basket {
    /// Whether the player is asked about it.
    asks: bool,
    /// The good that the server was last asked for.
    buying: Option<Place>,
}

#[derive(Component)]
pub struct BasketBox;

impl Basket {
    /// Asks the player whether to buy it, if something is in it.
    pub fn ask(&mut self, state: &ItemMallState) {
        self.asks = self.buying.is_none() && !state.reserved.is_empty();
    }

    pub fn empty(&self, state: &mut ItemMallState) {
        if self.buying.is_none() {
            state.reserved.clear();
        }
    }

    /// Asks the server for the first of `goods`.
    fn buy_next(&mut self, goods: &[&Offer], tables: &Tables, out: &NetOut) {
        self.buying = goods.first().and_then(|offer| {
            info!("item mall: buying {}, which was reserved", offer.name);
            let buy = InventoryOperationRequest::BuyFromMall(offer.buy(tables, 1));
            out.send(buy).then_some(offer.place)
        });
    }

    /// Takes out what the server sold. Whether it did, and the next good is due.
    fn take(&mut self, response: &InventoryOperationResponse, state: &mut ItemMallState) -> bool {
        match (&response.operation, self.buying) {
            (None, _) => self.buying = None,
            (
                Some(InventoryOperationResult::BuyFromMall {
                    shop, tab, slot, ..
                }),
                Some(asked),
            ) => {
                let sold = Place {
                    shop: *shop,
                    tab: *tab,
                    slot: *slot,
                };
                if sold == asked {
                    state.reserved.retain(|place| *place != sold);
                    return true;
                }
            }
            _ => {}
        }
        false
    }
}

/// Draws the box while there is a question. Until its file has loaded it is tried again each frame.
pub fn ask(
    mut basket: ResMut<Basket>,
    state: Res<ItemMallState>,
    existing: Query<Entity, With<BasketBox>>,
    inventories: Query<&Inventory, With<Player>>,
    clock: Res<ServerClock>,
    mut boxes: MessageBoxes,
) {
    if basket.asks && !state.open {
        basket.asks = false;
    }
    if basket.asks != existing.is_empty() {
        return;
    }
    if !basket.asks {
        for entity in &existing {
            boxes.commands.entity(entity).despawn();
        }
        return;
    }
    let Some(mut controls) = boxes.controls_in(FILE, SECTION, &NEEDED) else {
        return;
    };
    let offers = offers(&boxes.tables, clock.now());
    let goods = reserved(&state, &offers);
    for (id, number) in [
        (COUNT, goods.len() as u64),
        (ROOM, inventories.single().map_or(0, free_slots)),
        (TOTAL, goods.iter().map(|offer| offer.price).sum()),
    ] {
        change(&mut controls, id, "Text", Value::Str(number.to_string()));
    }
    let title = ("UIIT_STT_SILKMALL_ZZIM_LUMP_BUY", "Buy All");
    let Some(question) = boxes.open(BasketBox, SIZE, title) else {
        return;
    };
    let drawn = boxes.draw(&question, 0.0, &controls, |id| !POINTS.contains(&id));
    let [buy, cancel] = [BUY, CANCEL].map(|id| drawn.by_id[&id]);
    boxes.commands.entity(buy).observe(on_buy);
    boxes
        .commands
        .entity(cancel)
        .observe(|_: On<Activate>, mut basket: ResMut<Basket>| basket.asks = false);
    boxes.answers(&question, buy, cancel);
}

/// Without the silk for all of it, or the room for the first good, nothing is asked of the server,
/// as in the original.
fn on_buy(
    _: On<Activate>,
    state: Res<ItemMallState>,
    inventories: Query<&Inventory, With<Player>>,
    (balance, tables, clock): (Res<SilkBalance>, Res<Tables>, Res<ServerClock>),
    mut basket: ResMut<Basket>,
    mut refusals: MessageWriter<Refusal>,
    out: NetOut,
) {
    let offers = offers(&tables, clock.now());
    let goods = reserved(&state, &offers);
    let due: u64 = goods.iter().map(|offer| offer.price).sum();
    let silk = balance.0.as_ref().map_or(0, |silk| silk.own);
    if u64::from(silk) < due {
        refusals.write(Refusal::ItemOperation(NOT_ENOUGH_SILK));
    } else if inventories.single().map_or(0, free_slots) == 0 {
        refusals.write(Refusal::ItemOperation(NO_ROOM));
    } else {
        basket.asks = false;
        basket.buy_next(&goods, &tables, &out);
    }
}

/// When a good is sold the next one is asked for.
pub fn on_answer(
    mut reader: MessageReader<InventoryOperationResponse>,
    mut basket: ResMut<Basket>,
    mut state: ResMut<ItemMallState>,
    tables: Res<Tables>,
    clock: Res<ServerClock>,
    out: NetOut,
) {
    for response in reader.read() {
        if basket.buying.is_some() && basket.take(response, &mut state) {
            let offers = offers(&tables, clock.now());
            basket.buy_next(&reserved(&state, &offers), &tables, &out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_good_stays_in_the_basket() {
        let [chat, scroll] = [0, 1].map(|slot| Place {
            shop: 1,
            tab: 0,
            slot,
        });
        let mut state = ItemMallState {
            reserved: vec![chat, scroll],
            ..default()
        };
        let mut basket = Basket {
            asks: false,
            buying: Some(chat),
        };
        let sold = InventoryOperationResponse {
            result: 1,
            operation: Some(InventoryOperationResult::BuyFromMall {
                group: 1051,
                shop: 1,
                tab: 0,
                slot: 0,
                destinations: vec![13],
                quantity: 1,
            }),
            error: None,
        };
        assert!(basket.take(&sold, &mut state), "the next one is due");
        assert_eq!(state.reserved, [scroll]);

        basket.buying = Some(scroll);
        let refused = InventoryOperationResponse {
            result: 2,
            operation: None,
            error: Some(NO_ROOM),
        };
        assert!(!basket.take(&refused, &mut state));
        assert_eq!((basket.buying, state.reserved), (None, vec![scroll]));
    }
}
