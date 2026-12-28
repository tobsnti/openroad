//! Throwing away what lies in the bag (0x7034 op 7) and gold (op 10). It lands
//! beside the character, and whoever comes first may have it. So does what a transport
//! carries (op 18) [F OpenVSRO, e404152d5].

use packets::agent::inventory::{
    GoldDropRequest, InventoryOperationResult, ItemDropRequest, PetBagDropRequest,
};
use sro_textdata::itemdata::ItemDataRow;

use super::ground::log_gold;
use crate::features::inventory::api::{
    in_slot, operation, tell_gold, NOTHING_THERE, NO_AMOUNT, NO_SUCH_SLOT,
};
use crate::placed::{lay, Dropped};
use crate::registrar::Registrar;
use crate::store::{Item, BAG_START};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    operation(r, throw_away);
    operation(r, throw_gold);
    operation(r, unload);
}

/// The item log's numbers for an item and for gold thrown away
/// [F OpenVSRO, e404152d5].
const THROWN_AWAY: u8 = 31;
const GOLD_THROWN_AWAY: u8 = 34;

// Why it is refused [F OpenVSRO, e404152d5].
/// The character wears it.
const WORN: u16 = 0x186D;
/// Nobody may throw it away.
const NOT_TO_DROP: u16 = 0x1838;
/// It has no such transport.
const NO_TRANSPORT: u16 = 5;
/// It is more gold than one throws away at once ([`MOST_GOLD`]).
const TOO_MUCH_GOLD: u16 = 2;
const NOT_ENOUGH_GOLD: u16 = 0x180F;

const MOST_GOLD: u32 = 100_000_000;

/// The character `uid` throws away what lies in a slot of its bag, a stack as a
/// whole. The original keeps it from everybody until its database no longer has
/// it (owner 0xFFFFFFFF, then 0x304D, 28 ms later in the one case captured)
/// [V capture, peer vSRO]; here nothing waits for the store (ADR 0018), and
/// anybody may pick it up at once.
fn throw_away(
    world: &mut World,
    uid: u32,
    request: ItemDropRequest,
) -> Result<InventoryOperationResult, u16> {
    let slot = request.slot;
    if slot < BAG_START {
        return Err(WORN);
    }
    let player = world.player(uid);
    let player = player.expect("a character in the game has a player");
    if slot >= player.character.inventory_size {
        return Err(NO_SUCH_SLOT);
    }
    let item = in_slot(&player.character.bag, slot).ok_or(NOTHING_THERE)?;
    let row = world.refdata().item(item.ref_id);
    if !row.is_some_and(ItemDataRow::can_drop) {
        return Err(NOT_TO_DROP);
    }
    let item = out_of_bag(world, uid, slot).expect("just seen");
    Ok(let_go(world, uid, item))
}

pub(super) fn out_of_bag(world: &mut World, uid: u32, slot: u8) -> Option<Item> {
    let bag = &mut world.player_mut(uid)?.character.bag;
    let at = bag.iter().position(|item| item.slot == slot)?;
    Some(bag.remove(at))
}

/// `item`, which the character `uid` had, lands beside it, and nobody owns it.
pub(super) fn let_go(world: &mut World, uid: u32, mut item: Item) -> InventoryOperationResult {
    let player = world.player(uid).expect("whose item it was, is there");
    let here = player.character.position;
    let slot = item.slot;
    world.log_item(THROWN_AWAY, (uid, None), &mut item);
    lay(world, Dropped::Item(item), uid, here, None);
    InventoryOperationResult::Drop { slot }
}

/// The transport of the character `uid` lets go what lies in a slot of its bag, a stack
/// as a whole, and it lands beside the transport. None of the goods in the user's data
/// may be thrown away.
fn unload(
    world: &mut World,
    uid: u32,
    PetBagDropRequest {
        cos_unique_id,
        slot,
    }: PetBagDropRequest,
) -> Result<InventoryOperationResult, u16> {
    let cargo = world.cargo(uid).filter(|cargo| cargo.pet == cos_unique_id);
    let cargo = cargo.ok_or(NO_TRANSPORT)?;
    if slot >= cargo.size {
        return Err(NO_SUCH_SLOT);
    }
    let at = cargo.items.iter().position(|item| item.slot == slot);
    let at = at.ok_or(NOTHING_THERE)?;
    let row = world.refdata().item(cargo.items[at].ref_id);
    if !row.is_some_and(ItemDataRow::can_drop) {
        return Err(NOT_TO_DROP);
    }
    let on_foot = world.companion(cos_unique_id).map(|pet| pet.position);
    let player = world.player(uid).expect("who asks is in the game");
    let here = on_foot.unwrap_or(player.character.position);
    let mut item = world.cargo_mut(uid).expect("just seen").remove(at);
    world.log_item(THROWN_AWAY, (uid, None), &mut item);
    lay(world, Dropped::Item(item), cos_unique_id, here, None);
    Ok(InventoryOperationResult::PetToGround {
        cos_unique_id,
        slot,
    })
}

/// The character `uid` throws gold away, which lands as a pile. Its client is
/// told what it has left before the answer.
fn throw_gold(
    world: &mut World,
    uid: u32,
    request: GoldDropRequest,
) -> Result<InventoryOperationResult, u16> {
    if request.amount == 0 {
        return Err(NO_AMOUNT);
    }
    let amount = u32::try_from(request.amount).ok();
    let amount = amount.filter(|amount| *amount <= MOST_GOLD);
    let amount = amount.ok_or(TOO_MUCH_GOLD)?;
    let player = world.player(uid);
    let character = &player
        .expect("a character in the game has a player")
        .character;
    let (gold, here) = (character.gold, character.position);
    let left = gold.checked_sub(request.amount).ok_or(NOT_ENOUGH_GOLD)?;
    let ref_id = world.refdata().gold_pile(amount).ok_or(NOT_TO_DROP)?;
    lay(world, Dropped::Gold { ref_id, amount }, uid, here, None);
    world.player_mut(uid).expect("found above").character.gold = left;
    tell_gold(world, uid, 0);
    log_gold(world, GOLD_THROWN_AWAY, uid, amount);
    Ok(InventoryOperationResult::DropGold {
        amount: request.amount,
    })
}
