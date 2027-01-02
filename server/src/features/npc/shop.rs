//! Buying at an NPC's store (0x7034 op 8, or 43 for tokens) the way the vSRO server sells.
//!
//! What a tab and slot sell, and for how much gold, comes from the user's
//! ref-shop data, the same the client's store window reads; so the answer only
//! names the tab, the slot, where the goods landed and how many (decision 0023
//! E1). A buy takes the price times the quantity, tells the client its new gold
//! (0x304E) and then the buy (0xB034). The one captured vSRO buy took exactly
//! three times the price, in that order [V capture, peer vSRO].
//!
//! Some goods cost points or tokens besides the gold. Tokens are items of the buyer's bag,
//! and a good for them is bought with an operation of its own, whose answer tells what is
//! left of their stacks [F OpenVSRO, e404152d5]. The module that keeps the points says who
//! has enough, and takes them ([`Registrar::purse`]). What no module keeps yet nobody has:
//! the server says that it is missing ([`too_little`]).

use packets::agent::inventory::{InventoryOperationResult, StoreBuyRequest, TokenBuyRequest};
use sro_textdata::shops::{ShopCurrency, ShopGood};

use super::{character, trade};
use crate::features::inventory::api::{
    held, operation, take, tell_gold, NOTHING_THERE, NOT_ENOUGH_GOLD, NO_AMOUNT, NO_ROOM,
    NO_SUCH_SLOT,
};
use crate::refdata::Good;
use crate::registrar::Registrar;
use crate::store::{Character, Item};
use crate::talk::counter;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    operation(r, |world, uid, request: StoreBuyRequest| {
        buy(world, uid, request, false)
    });
    operation(r, |world, uid, TokenBuyRequest(request)| {
        buy(world, uid, request, true)
    });
}

/// The talk option that opens a store: the captured vSRO buy came after a
/// talk with option 01 to that NPC (`packet_dump/c2s/0x7046.log`, 2026-08-18)
/// [V capture, peer vSRO], and the warehouses, which have stores of their own,
/// offer it too ([`crate::placed::options`]).
pub(super) const STORE_OPTION: u8 = 0x01;

/// More than one buy gives.
const TOO_MANY_AT_ONCE: u16 = 2;
/// Bought with the wrong one of the two operations.
const OTHER_OPERATION: u16 = 2;

/// Buys what the NPC's store sells at the tab and slot. The refusals come in
/// the original's order, a full bag ahead of too little gold
/// [F OpenVSRO, e404152d5]. It also checks who may enter the store, its stock,
/// its hours and conditions for a sale, which no store of the user's data has.
/// The original takes the gold for one more than [`ShopGood::MOST_PIECES`],
/// which it does not give; here such a buy is refused.
fn buy(
    world: &mut World,
    uid: u32,
    request: StoreBuyRequest,
    for_tokens: bool,
) -> Result<InventoryOperationResult, u16> {
    let StoreBuyRequest {
        tab,
        slot,
        quantity,
        npc_unique_id: npc,
    } = request;
    if quantity == 0 {
        return Err(NO_AMOUNT);
    }
    let good = good_at(world, uid, npc, tab, slot)?;
    let refdata = world.refdata();
    let most = match good.per_piece {
        true => u32::from(ShopGood::MOST_PIECES),
        false => refdata.max_stack(good.item),
    };
    if u32::from(quantity) > most {
        return Err(TOO_MANY_AT_ONCE);
    }
    if refdata.is_trade_good(good.item) {
        return Err(trade::OTHER_BAG);
    }
    let c = character(world, uid);
    let bought = landing(c, &good, quantity).ok_or(NO_ROOM)?;
    let price = good.price * u64::from(quantity);
    let store = world.npc(npc).map_or(0, |npc| npc.ref_id);
    let tax = world.tax(store, uid, price);
    let cost = price.saturating_add_signed(tax);
    if cost > c.gold {
        return Err(NOT_ENOUGH_GOLD);
    }
    let costs = good.besides.iter().filter(|(_, price)| *price > 0);
    let (tokens, points): (Vec<_>, Vec<_>) = costs
        .map(|(currency, price)| (*currency, price * u64::from(quantity)))
        .partition(|(currency, _)| currency.token().is_some());
    if tokens.is_empty() == for_tokens {
        return Err(OTHER_OPERATION);
    }
    let mut coins = Vec::new();
    for (currency, due) in tokens {
        let token = currency.token().and_then(|name| refdata.item_named(name));
        let paid = token.zip(u32::try_from(due).ok());
        let paid = paid.filter(|(token, due)| held(&c.bag, *token) >= *due);
        coins.push(paid.ok_or(too_little(currency))?);
    }
    let mut dues = Vec::new();
    for (currency, due) in points {
        let (may, pay) = world.purse(currency).ok_or(too_little(currency))?;
        may(world, uid, due)?;
        dues.push((pay, due));
    }
    let slots: Vec<u8> = bought.iter().map(|item| item.slot).collect();
    let c = &mut world.player_mut(uid).expect("found above").character;
    c.gold -= cost;
    c.bag.extend(bought);
    tell_gold(world, uid, 0);
    world.take_tax(store, tax);
    world.items_changed(uid, good.item, quantity.into());
    for (pay, due) in dues {
        pay(world, uid, due);
    }
    if !for_tokens {
        return Ok(InventoryOperationResult::buy(tab, slot, &slots, quantity));
    }
    let left = coins
        .into_iter()
        .flat_map(|(token, due)| take(world, uid, token, due));
    Ok(InventoryOperationResult::BuyForTokens {
        tab,
        slot,
        destinations: slots,
        quantity,
        left: left.map(|stack| (stack.slot, stack.count)).collect(),
    })
}

/// What the store of the NPC `npc` sells the character `uid` at the tab and slot.
pub(super) fn good_at(world: &World, uid: u32, npc: u32, tab: u8, slot: u8) -> Result<Good, u16> {
    let store = counter(world, uid, npc, STORE_OPTION)?;
    let refdata = world.refdata();
    let goods = refdata.shop_tab(store, tab).ok_or(NO_SUCH_SLOT)?;
    refdata.shop_good(goods, slot).ok_or(NOTHING_THERE)
}

/// The original's refusal of who has too few of the tokens, or would pay with what no
/// module keeps [F OpenVSRO, e404152d5].
fn too_little(currency: ShopCurrency) -> u16 {
    match currency {
        ShopCurrency::Silk => 0x1880,
        ShopCurrency::ArenaCoins => 0x184D,
        _ => 0x184A,
    }
}

/// Where `quantity` of `good` lands in the bag of `c`: in the first free slot as
/// a stack of its own, also when the bag holds one it would fit on, or, for a
/// good that lands piece by piece ([`Good::per_piece`]), in the first free slots
/// one piece each [F OpenVSRO, e404152d5]. `None` when too few slots are free.
fn landing(c: &Character, good: &Good, quantity: u16) -> Option<Vec<Item>> {
    let (pieces, count) = match good.per_piece {
        true => (usize::from(quantity), 1),
        false => (1, quantity),
    };
    let slots = c.free_slots().take(pieces);
    let items: Vec<Item> = slots
        .map(|slot| Item::new(slot, good.item, count))
        .collect();
    (items.len() == pieces).then_some(items)
}
