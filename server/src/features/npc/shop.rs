//! Buying at an NPC's store (0x7034 op 8) the way the vSRO server sells.
//!
//! What a tab and slot sell, and for how much gold, comes from the user's
//! ref-shop data, the same the client's store window reads; so the answer only
//! names the tab, the slot, where the goods landed and how many (decision 0023
//! E1). A buy takes the price times the quantity, tells the client its new gold
//! (0x304E) and then the buy (0xB034). The one captured vSRO buy took exactly
//! three times the price, in that order [V capture, peer vSRO].
//!
//! Some goods cost honour points, guild points or tokens besides the gold. The
//! master of a guild pays guild points out of those of its guild, as with the
//! scrolls of the mercenaries ([`pay_points`]). No character has any of the others
//! on this server yet, so nobody buys such a good: the server says what is missing
//! ([`too_little`]).

use packets::agent::inventory::{InventoryOperationResult, StoreBuyRequest};
use sro_textdata::shops::{ShopCurrency, ShopGood};

use super::{character, trade};
use crate::features::inventory::api::{
    operation, tell_gold, NOTHING_THERE, NOT_ENOUGH_GOLD, NO_AMOUNT, NO_ROOM, NO_SUCH_SLOT,
};
use crate::refdata::Good;
use crate::registrar::Registrar;
use crate::store::{Character, Item};
use crate::talk::counter;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    operation(r, buy);
}

/// The talk option that opens a store: the captured vSRO buy came after a
/// talk with option 01 to that NPC (`packet_dump/c2s/0x7046.log`, 2026-08-18)
/// [V capture, peer vSRO], and the warehouses, which have stores of their own,
/// offer it too ([`crate::placed::options`]).
pub(super) const STORE_OPTION: u8 = 0x01;

/// More than one buy gives.
const TOO_MANY_AT_ONCE: u16 = 2;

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
    let cost = good.price * u64::from(quantity);
    if cost > c.gold {
        return Err(NOT_ENOUGH_GOLD);
    }
    let is_points = |currency: &ShopCurrency| matches!(currency, ShopCurrency::GuildPoints);
    let other = good
        .besides
        .iter()
        .find(|(currency, price)| *price > 0 && !is_points(currency));
    if let Some((currency, _)) = other {
        return Err(too_little(*currency));
    }
    let points = good
        .besides
        .iter()
        .filter(|(currency, _)| is_points(currency));
    let points: u64 = points.map(|(_, price)| price * u64::from(quantity)).sum();
    if points > 0 {
        pay_points(world, uid, points)?;
    }
    let slots: Vec<u8> = bought.iter().map(|item| item.slot).collect();
    let c = &mut world.player_mut(uid).expect("found above").character;
    c.gold -= cost;
    c.bag.extend(bought);
    tell_gold(world, uid, 0);
    Ok(InventoryOperationResult::buy(tab, slot, &slots, quantity))
}

/// What the store of the NPC `npc` sells the character `uid` at the tab and slot.
pub(super) fn good_at(world: &World, uid: u32, npc: u32, tab: u8, slot: u8) -> Result<Good, u16> {
    let store = counter(world, uid, npc, STORE_OPTION)?;
    let refdata = world.refdata();
    let goods = refdata.shop_tab(store, tab).ok_or(NO_SUCH_SLOT)?;
    refdata.shop_good(goods, slot).ok_or(NOTHING_THERE)
}

/// The guild of the character `uid` pays `points` for a good, which only its master may buy
/// [F OpenVSRO, e404152d5: CGShop::CheckPayment]. Who is none, or a guild with too few points,
/// hears what the guild says; a world without guilds says what [`too_little`] does.
fn pay_points(world: &mut World, uid: u32, points: u64) -> Result<(), u16> {
    /// The guild has not that many, or more than any has.
    const NOT_ENOUGH_POINTS: u16 = 0x18C5;
    let points = u32::try_from(points).map_err(|_| NOT_ENOUGH_POINTS)?;
    match world.pay_guild_points(uid, points) {
        Some(paid) => paid,
        None => Err(too_little(ShopCurrency::GuildPoints)),
    }
}

/// The original's refusal of who has too little of `currency`
/// [F OpenVSRO, e404152d5]. Guild points are only for the master of a guild,
/// which is what everybody else hears.
fn too_little(currency: ShopCurrency) -> u16 {
    match currency {
        ShopCurrency::Gold => NOT_ENOUGH_GOLD,
        ShopCurrency::Silk => 0x1880,
        ShopCurrency::GuildPoints => 0x18C4,
        ShopCurrency::HonorPoints => 0x18D4,
        ShopCurrency::ArenaCoins => 0x184D,
        ShopCurrency::CopperCoins
        | ShopCurrency::IronCoins
        | ShopCurrency::SilverCoins
        | ShopCurrency::GoldCoins
        | ShopCurrency::Other(_) => 0x184A,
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
