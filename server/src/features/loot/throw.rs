//! Throwing away what lies in the bag (0x7034 op 7). It lands beside the
//! character, and whoever comes first may have it [F OpenVSRO, e404152d5].

use packets::agent::inventory::{InventoryOperationResult, ItemDropRequest};
use sro_textdata::itemdata::ItemDataRow;

use super::ground::lay;
use crate::features::inventory::api::{operation, NOTHING_THERE, NO_SUCH_SLOT};
use crate::placed::Dropped;
use crate::registrar::Registrar;
use crate::store::BAG_START;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    operation(r, throw_away);
}

/// The item log's number for an item thrown away [F OpenVSRO, e404152d5].
const THROWN_AWAY: u8 = 31;

// Why it is refused [F OpenVSRO, e404152d5].
/// The character wears it.
const WORN: u16 = 0x186D;
/// Nobody may throw it away.
const NOT_TO_DROP: u16 = 0x1838;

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
    let (bag, here) = (&player.character.bag, player.character.position);
    if slot >= player.character.inventory_size {
        return Err(NO_SUCH_SLOT);
    }
    let at = bag.iter().position(|item| item.slot == slot);
    let at = at.ok_or(NOTHING_THERE)?;
    let row = world.refdata().item(bag[at].ref_id);
    if !row.is_some_and(ItemDataRow::can_drop) {
        return Err(NOT_TO_DROP);
    }
    let player = world.player_mut(uid).expect("found above");
    let mut item = player.character.bag.remove(at);
    world.log_item(THROWN_AWAY, (uid, None), &mut item);
    lay(world, Dropped::Item(item), uid, here, None);
    Ok(InventoryOperationResult::Drop { slot })
}
