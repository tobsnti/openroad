//! Throwing away what lies in the bag (0x7034 op 7) and gold (op 10). It lands
//! beside the character, and whoever comes first may have it
//! [F OpenVSRO, e404152d5].

use packets::agent::inventory::{GoldDropRequest, InventoryOperationResult, ItemDropRequest};
use sro_textdata::itemdata::ItemDataRow;

use super::ground::{lay, log_gold};
use crate::features::inventory::api::{
    operation, tell_gold, NOTHING_THERE, NO_AMOUNT, NO_SUCH_SLOT,
};
use crate::placed::Dropped;
use crate::registrar::Registrar;
use crate::store::BAG_START;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    operation(r, throw_away);
    operation(r, throw_gold);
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
    let bag = &player.character.bag;
    if slot >= player.character.inventory_size {
        return Err(NO_SUCH_SLOT);
    }
    let at = bag.iter().position(|item| item.slot == slot);
    let at = at.ok_or(NOTHING_THERE)?;
    let row = world.refdata().item(bag[at].ref_id);
    if !row.is_some_and(ItemDataRow::can_drop) {
        return Err(NOT_TO_DROP);
    }
    Ok(let_go(world, uid, at))
}

/// Item `at` of the bag of the character `uid` lands beside it, and nobody owns
/// it.
pub(super) fn let_go(world: &mut World, uid: u32, at: usize) -> InventoryOperationResult {
    let player = world.player_mut(uid).expect("whose bag it is, is there");
    let here = player.character.position;
    let mut item = player.character.bag.remove(at);
    let slot = item.slot;
    world.log_item(THROWN_AWAY, (uid, None), &mut item);
    lay(world, Dropped::Item(item), uid, here, None);
    InventoryOperationResult::Drop { slot }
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
