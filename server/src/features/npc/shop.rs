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
use packets::agent::inventory::{
    InventoryOperationResponse, InventoryOperationResult, StoreBuyRequest,
};
use packets::Packet;
use sro_textdata::shops::ShopCurrency;

use super::talk;
use crate::refdata::Good;
use crate::registrar::{Phases, Registrar};
use crate::store::{Item, BAG_START};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle_sub(buy, Phases::GAME);
}

/// The talk option that opens a store: the captured vSRO buy came after a
/// talk with option 01 to that NPC (`packet_dump/c2s/0x7046.log`, 2026-08-18)
/// [V capture, peer vSRO], and the warehouses, which have stores of their own,
/// offer it too ([`crate::placed::options`]).
pub(super) const STORE_OPTION: u8 = 0x01;

/// The client's refusals of a buy [V original handler]: too little gold, and
/// a full bag.
pub(super) const NOT_ENOUGH_GOLD: u16 = 0x180F;
const INVENTORY_FULL: u16 = 0x1807;

/// Buys what the NPC's store sells at the tab and slot, if the client has that
/// store open and the quantity fits one stack. Open means talking to the NPC
/// with [`STORE_OPTION`]: the original reads the answer against its open store
/// window and has nothing to read it against without one [V original handler].
/// Where the goods land is [`landing`].
fn buy(world: &mut World, session: SessionId, request: StoreBuyRequest) -> Result<(), Reason> {
    let StoreBuyRequest {
        tab,
        slot,
        quantity,
        npc_unique_id,
    } = request;
    let uid = world.uid(session)?;
    let open = talk::talks_about(world, uid, npc_unique_id, STORE_OPTION);
    let store = talk::shown(world, session, npc_unique_id)
        .filter(|_| open)
        .ok_or(Reason::NotHandled)?;
    let refdata = world.refdata();
    let good = refdata
        .shop_good(store, tab, slot)
        .ok_or(Reason::NotHandled)?;
    if quantity == 0 || u32::from(quantity) > refdata.max_stack(good.item) {
        return Err(Reason::NotHandled);
    }
    let character = &mut world.player_mut(uid).ok_or(Reason::NotHandled)?.character;
    let cost = good.price * u64::from(quantity);
    let landed = landing(&character.bag, character.inventory_size, &good, quantity);
    let missing = good.besides.iter().find(|(_, price)| *price > 0);
    let refusal = if cost > character.gold {
        Some(NOT_ENOUGH_GOLD)
    } else if landed.is_none() {
        Some(INVENTORY_FULL)
    } else {
        missing.map(|(currency, _)| too_little(*currency))
    };
    if let Some(code) = refusal {
        let refused = InventoryOperationResponse {
            result: 2,
            operation: None,
            error: Some(code),
        };
        world.send(session, Packet::InventoryOperationResponse(refused));
        return Ok(());
    }
    let stacks = landed.expect("a bag with room, or refused above");
    character.gold -= cost;
    let slots: Vec<u8> = stacks.iter().map(|item| item.slot).collect();
    character.bag.extend(stacks);
    tell_gold(world, uid);
    let bought = InventoryOperationResponse {
        result: 1,
        operation: Some(InventoryOperationResult::buy(tab, slot, &slots, quantity)),
        error: None,
    };
    world.send(session, Packet::InventoryOperationResponse(bought));
    Ok(())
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

/// Where `quantity` of `good` lands in a bag of `size` slots holding `bag`: in
/// the first free slot as one stack, or, for a good that lands piece by piece
/// ([`Good::per_piece`]), in the first free slots one piece each, as the
/// original reads one slot and one rent block per piece for it
/// [V original handler]. `None` when too few slots are free. Whether the
/// original fills a stack the bag holds already is open (decision 0023 E2)
/// [U].
///
/// Of the user's 705 gold goods at NPC stores, six land piece by piece and
/// stack (four alchemy recipes, two stones, to 50 each); all six are sold
/// only at NPC_BATTLE_ARENA_EXCHANGER, whose talk options are not measured
/// yet ([`crate::placed::options`]), so no client opens that store today.
fn landing(bag: &[Item], size: u8, good: &Good, quantity: u16) -> Option<Vec<Item>> {
    let (pieces, count) = match good.per_piece {
        true => (usize::from(quantity), 1),
        false => (1, quantity),
    };
    let free = (BAG_START..size).filter(|slot| bag.iter().all(|held| held.slot != *slot));
    let stacks: Vec<Item> = free
        .take(pieces)
        .map(|slot| Item::new(slot, good.item, count))
        .collect();
    (stacks.len() == pieces).then_some(stacks)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two of a good after slot 13: as one stack in slot 14, or one piece
    /// each in 14 and 15; and not at all when only one slot is free.
    #[test]
    fn a_stack_lands_in_one_slot_and_a_good_piece_by_piece_in_one_each() {
        let held = [Item::new(13, 11, 1)];
        let good = |per_piece| Good {
            item: 3800,
            price: 10,
            besides: Vec::new(),
            per_piece,
        };
        let item = |slot, count| Item::new(slot, 3800, count);
        let stack = landing(&held, 109, &good(false), 2);
        let pieces = landing(&held, 109, &good(true), 2);
        let crowded = landing(&held, 15, &good(true), 2);
        assert_eq!(stack, Some(vec![item(14, 2)]));
        assert_eq!(pieces, Some(vec![item(14, 1), item(15, 1)]));
        assert_eq!(crowded, None);
    }
}
