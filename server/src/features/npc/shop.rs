//! Buying at an NPC's store (0x7034 op 8) the way the vSRO server sells.
//!
//! What a tab and slot sell, and for how much gold, comes from the user's
//! ref-shop data, the same the client's store window reads; so the answer only
//! names the tab, the slot, where the goods landed and how many (decision 0023
//! E1). A buy takes the price times the quantity, tells the client its new gold
//! (0x304E) and then the buy (0xB034). The one captured vSRO buy took exactly
//! three times the price, in that order [V capture, peer vSRO].
//!
//! Some goods cost honour points, guild points or tokens besides the gold. No
//! character has any of these on this server yet, so nobody buys such a good:
//! the server says what is missing ([`too_little`]).

use packets::agent::ingame::CharacterPointsUpdate;
use packets::agent::inventory::{InventoryOperationResult, StoreBuyRequest};
use packets::Packet;
use sro_textdata::shops::ShopCurrency;

use super::character;
use super::talk::counter;
use crate::features::inventory::api::{operation, NOTHING_THERE, NO_AMOUNT, NO_ROOM, NO_SUCH_SLOT};
use crate::refdata::Good;
use crate::registrar::Registrar;
use crate::store::{Character, Item};
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    operation(r, buy);
}

/// The talk option that opens a store: the captured vSRO buy came after a
/// talk with option 01 to that NPC (`packet_dump/c2s/0x7046.log`, 2026-08-18)
/// [V capture, peer vSRO], and the warehouses, which have stores of their own,
/// offer it too ([`crate::placed::options`]).
pub(super) const STORE_OPTION: u8 = 0x01;

pub(super) const NOT_ENOUGH_GOLD: u16 = 0x180F;
/// More than one buy gives.
const TOO_MANY_AT_ONCE: u16 = 2;

/// How many pieces one buy gives of a good that lands piece by piece
/// ([`Good::per_piece`]) [F OpenVSRO, e404152d5]. The original also takes the
/// gold for a sixth, which it does not give; here such a buy is refused.
const MOST_PIECES: u32 = 5;

/// Buys what the NPC's store sells at the tab and slot. The refusals come in
/// the original's order, a full bag ahead of too little gold
/// [F OpenVSRO, e404152d5]. It also checks who may enter the store, its stock,
/// its hours and conditions for a sale, which no store of the user's data has.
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
    let store = counter(world, uid, npc, STORE_OPTION)?;
    let refdata = world.refdata();
    let goods = refdata.shop_tab(store, tab).ok_or(NO_SUCH_SLOT)?;
    let good = refdata.shop_good(goods, slot).ok_or(NOTHING_THERE)?;
    let most = match good.per_piece {
        true => MOST_PIECES,
        false => refdata.max_stack(good.item),
    };
    if u32::from(quantity) > most {
        return Err(TOO_MANY_AT_ONCE);
    }
    let c = character(world, uid);
    let bought = landing(c, &good, quantity).ok_or(NO_ROOM)?;
    let cost = good.price * u64::from(quantity);
    if cost > c.gold {
        return Err(NOT_ENOUGH_GOLD);
    }
    if let Some((currency, _)) = good.besides.iter().find(|(_, price)| *price > 0) {
        return Err(too_little(*currency));
    }
    let slots: Vec<u8> = bought.iter().map(|item| item.slot).collect();
    let c = &mut world.player_mut(uid).expect("found above").character;
    c.gold -= cost;
    c.bag.extend(bought);
    tell_gold(world, uid);
    Ok(InventoryOperationResult::buy(tab, slot, &slots, quantity))
}

/// The original's refusal of who has too little of `currency`
/// [F OpenVSRO, e404152d5]. Guild points are only for the master of a guild,
/// which is what everybody hears here. A master with too few of them hears
/// 0x18C5 at the original; that comes with the guild points themselves.
fn too_little(currency: ShopCurrency) -> u16 {
    match currency {
        ShopCurrency::Gold => NOT_ENOUGH_GOLD,
        ShopCurrency::Silk => 0x1880,
        ShopCurrency::GuildPoints => 0x18C4,
        ShopCurrency::HonorPoints => 0x18D4,
        ShopCurrency::ArenaCoins => 0x184D,
        // tokens
        ShopCurrency::Other(_) => 0x184A,
    }
}

/// The client of the character `uid` is told its gold.
pub(super) fn tell_gold(world: &mut World, uid: u32) {
    let player = world.player(uid);
    let player = player.expect("a character in the game has a player");
    let (session, amount) = (player.session, player.character.gold);
    let gold = CharacterPointsUpdate::Gold { amount, display: 0 };
    world.send(session, Packet::CharacterPointsUpdate(gold));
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
