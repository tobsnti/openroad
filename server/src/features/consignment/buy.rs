//! A character buys a good that its last search found (0x750A). What it pays waits
//! with the merchant for the seller.

use packets::agent::consignment::{
    consignment_state, consignment_terms, ConsignmentBuyRequest, ConsignmentBuyResponse, GoodItem,
};
use packets::Packet;

use super::goods::{in_days, now, tell, Goods};
use super::search::Found;
use super::{at_merchant, NOT_THERE, NO_ROOM};
use crate::features::inventory::api::tell_gold;
use crate::held::held_item;
use crate::store::Item;
use crate::world::{Reason, SessionId, World};

/// The gold does not cover the price.
const TOO_DEAR: u16 = 0x700D;
const TIME_IS_OVER: u16 = 0x7019;
/// Somebody was faster, or the seller took it back.
const NOT_FOR_SALE: u16 = 0x701A;

// The numbers of the deed in the item log.
const PAID: u8 = 0x2C;
const BOUGHT: u8 = 0xA6;

pub(super) fn buy(
    world: &mut World,
    session: SessionId,
    request: ConsignmentBuyRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let bought = at_merchant(world, uid).and_then(|()| pay(world, uid, &request));
    let is_sold = bought.is_ok();
    let answer = match bought {
        Ok(good) => ConsignmentBuyResponse::bought(good, world.refdata().items())
            .expect("a held item has the record of its class"),
        Err(code) => ConsignmentBuyResponse::Refused { code },
    };
    world.send(session, Packet::ConsignmentBuyResponse(answer));
    if is_sold {
        let good = world.state::<Goods>().0.get(request.id);
        let good = good.expect("it waits for its seller");
        let (account, change) = (good.account, good.change(request.id));
        tell(world, account, vec![change]);
    }
    Ok(())
}

/// The character `uid` has the item in its bag for the price, or nothing changes.
fn pay(world: &mut World, uid: u32, request: &ConsignmentBuyRequest) -> Result<GoodItem, u16> {
    if !world.state::<Found>().has(uid, request.id) {
        return Err(NOT_THERE);
    }
    let good = world.state::<Goods>().0.get(request.id);
    let good = good.filter(|good| good.state == consignment_state::FOR_SALE);
    let good = good.ok_or(NOT_FOR_SALE)?;
    if good.seller != request.seller {
        return Err(NOT_THERE);
    }
    if good.ends <= now() {
        return Err(TIME_IS_OVER);
    }
    let price = good.price;
    let character = &world.player(uid).ok_or(NOT_THERE)?.character;
    let gold = character.gold.checked_sub(price).ok_or(TOO_DEAR)?;
    let slot = character.free_slots().next().ok_or(NO_ROOM)?;
    let item = good.item.ok_or(NOT_FOR_SALE)?;
    let mut item = Item { slot, ..item };
    let record = held_item(&item, world).ok_or(NOT_THERE)?;

    let good = world.state_mut::<Goods>().0.get_mut(request.id);
    let good = good.expect("looked up above");
    good.item = None;
    good.state = consignment_state::SOLD;
    good.ends = in_days(consignment_terms::DAYS_TO_FETCH);
    world.log_gold(PAID, (uid, None), price);
    world.log_item(BOUGHT, (uid, None), &mut item);
    let player = world.player_mut(uid).expect("looked up above");
    player.character.gold = gold;
    player.character.bag.push(item);
    tell_gold(world, uid, 0);
    world.items_changed(uid, item.ref_id, item.count.into());
    Ok(GoodItem {
        id: request.id,
        item: record,
    })
}
