//! A character leaves goods from its bag with the merchant (0x7508).

use packets::agent::consignment::{
    consignment_state, consignment_terms, ConsignmentOffer, ConsignmentRegisterRequest,
    ConsignmentRegisterResponse, RegisteredGood,
};
use packets::Packet;
use sro_textdata::itemdata::ItemDataRow;

use super::goods::{now, Good, Goods};
use super::ticket::terms;
use super::{account, at_merchant, NOT_THERE};
use crate::features::inventory::api::tell_gold;
use crate::held::held_item;
use crate::store::{Item, BAG_START};
use crate::world::{Reason, SessionId, World};

const NOTHING_OFFERED: u16 = 2;
/// The gold does not cover the deposits.
const NOT_ENOUGH_GOLD: u16 = 0x7008;
const OF_THE_ITEM_MALL: u16 = 0x700A;
const WORN: u16 = 0x700C;
const NO_SUCH_SLOT: u16 = 0x700F;
const NOT_TRADABLE: u16 = 0x7010;
/// The account has as many goods here as it can have.
const FULL: u16 = 0x7017;
const NOT_THE_WHOLE_STACK: u16 = 0x7018;
const NO_SUCH_PRICE: u16 = 0x701C;
const ITS_PET_IS_OUT: u16 = 0x7022;

// The numbers of both deeds in the item log.
const DEPOSIT: u8 = 0x2B;
const LEFT: u8 = 0xA3;

pub(super) fn leave(
    world: &mut World,
    session: SessionId,
    request: ConsignmentRegisterRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = match take_in(world, uid, &request.offers) {
        Ok(goods) => ConsignmentRegisterResponse::Registered { goods },
        Err(code) => ConsignmentRegisterResponse::Refused { code },
    };
    world.send(session, Packet::ConsignmentRegisterResponse(answer));
    Ok(())
}

/// The merchant takes all that is offered, or nothing.
fn take_in(
    world: &mut World,
    uid: u32,
    offers: &[ConsignmentOffer],
) -> Result<Vec<RegisteredGood>, u16> {
    at_merchant(world, uid)?;
    if offers.is_empty() {
        return Err(NOTHING_OFFERED);
    }
    let mut items: Vec<Item> = Vec::new();
    for offer in offers {
        let item = offered(world, uid, offer)?;
        if items.contains(&item) {
            return Err(NOT_THERE);
        }
        items.push(item);
    }
    let account = account(world, uid);
    let there = world.state::<Goods>().of(account).count();
    let terms = terms(world, uid);
    if there + offers.len() > terms.most_goods {
        return Err(FULL);
    }
    let deposits = offers
        .iter()
        .map(|offer| consignment_terms::deposit(offer.price));
    let deposits: u64 = deposits.sum();
    let player = world.player_mut(uid).ok_or(NOT_THERE)?;
    let character = &mut player.character;
    character.gold = character
        .gold
        .checked_sub(deposits)
        .ok_or(NOT_ENOUGH_GOLD)?;
    character.bag.retain(|held| !items.contains(held));
    let seller = character.name.clone();
    if deposits > 0 {
        world.log_gold(DEPOSIT, (uid, None), deposits);
        tell_gold(world, uid, 0);
    }
    let ends = now() + terms.for_sale;
    let left = |(offer, mut item): (&ConsignmentOffer, Item)| {
        world.log_item(LEFT, (uid, None), &mut item);
        world.items_changed(uid, item.ref_id, -i32::from(item.count));
        let good = Good {
            account,
            seller: seller.clone(),
            ref_id: item.ref_id,
            pieces: item.count,
            item: Some(Item { slot: 0, ..item }),
            price: offer.price,
            deposit: consignment_terms::deposit(offer.price),
            selling_fee: terms.selling_fee(offer.price),
            state: consignment_state::FOR_SALE,
            ends,
        };
        let id = world.next_number("consignment_good");
        let told = RegisteredGood {
            slot: offer.slot,
            state: good.state,
            id,
            ref_id: good.ref_id,
            deposit: good.deposit,
            selling_fee: good.selling_fee,
            ends,
        };
        world.state_mut::<Goods>().0.insert(id, good);
        told
    };
    Ok(offers.iter().zip(items).map(left).collect())
}

/// The item an offer is of, or why the merchant does not take it. There are no
/// rented items here, so nothing is refused for that (0x700B).
fn offered(world: &World, uid: u32, offer: &ConsignmentOffer) -> Result<Item, u16> {
    let character = &world.player(uid).ok_or(NOT_THERE)?.character;
    if offer.slot >= character.inventory_size {
        return Err(NO_SUCH_SLOT);
    }
    let mut held = character.equipment.iter().chain(&character.bag);
    let named = |item: &&Item| (item.slot, item.ref_id) == (offer.slot, offer.ref_id);
    let item = *held.find(named).ok_or(NOT_THERE)?;
    let refdata = world.refdata();
    let row = refdata.item(item.ref_id);
    if row.is_some_and(ItemDataRow::is_cash) {
        return Err(OF_THE_ITEM_MALL);
    }
    if world.is_out(&item) {
        return Err(ITS_PET_IS_OUT);
    }
    if !refdata.can_trade(item.ref_id) || held_item(&item, world).is_none() {
        return Err(NOT_TRADABLE);
    }
    if item.slot < BAG_START {
        return Err(WORN);
    }
    if !(1..=consignment_terms::HIGHEST_PRICE).contains(&offer.price) {
        return Err(NO_SUCH_PRICE);
    }
    if offer.pieces != u32::from(item.count) {
        return Err(NOT_THE_WHOLE_STACK);
    }
    Ok(item)
}
