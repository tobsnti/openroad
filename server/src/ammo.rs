//! What a bow and a crossbow shoot [F OpenVSRO, e404152d5]: the arrows or bolts a character
//! wears in the other hand. When a stack is empty, the next one of its kind comes out of the
//! bag.
//!
//! Idea: a cast names what it shoots as it names its MP, so [`crate::casting`] asks for both
//! and takes both, and no module that casts knows of arrows.

use packets::agent::ingame::AmmoLeft;
use packets::agent::inventory::{InventoryOperationResponse, InventoryOperationResult};
use packets::Packet;

use crate::refdata::Ammo;
use crate::store::Item;
use crate::values::SHIELD_SLOT;
use crate::world::World;

/// Why an item is gone (0xB034 op 15): its last piece was used [V capture, peer vSRO].
const USED_UP: u8 = 2;

/// Whether `uid` wears what `ammo` asks for.
pub(crate) fn loaded(world: &World, uid: u32, ammo: Ammo) -> bool {
    let equipment = world.player(uid).map(|player| &player.character.equipment);
    let mut worn = equipment.into_iter().flatten();
    let worn = worn.find(|item| item.slot == SHIELD_SLOT);
    worn.is_some_and(|item| world.refdata().ammo(item.ref_id) == Some(ammo.kind))
}

/// `uid`, who is [`loaded`], has `ammo` less, or none if that is more than it has, and is
/// told what is left (0x3201). The next stack is the first one in the bag.
pub(crate) fn shoot(world: &mut World, uid: u32, ammo: Ammo) {
    let refdata = world.refdata();
    let same = |item: &&Item| refdata.ammo(item.ref_id) == Some(ammo.kind);
    let bag = world.player(uid).map(|player| &player.character.bag);
    let next = bag.into_iter().flatten().filter(same);
    let next = next.min_by_key(|item| item.slot).copied();
    let player = world.player_mut(uid).expect("who shoots is a player");
    let (session, c) = (player.session, &mut player.character);
    let mut worn = c.equipment.iter_mut();
    let Some(worn) = worn.find(|item| item.slot == SHIELD_SLOT) else {
        return;
    };
    worn.count = worn.count.saturating_sub(ammo.count);
    let count = worn.count;
    if count == 0 {
        c.equipment.retain(|item| item.slot != SHIELD_SLOT);
        if let Some(next) = next {
            let slot = SHIELD_SLOT;
            c.bag.retain(|item| item.slot != next.slot);
            c.equipment.push(Item { slot, ..next });
        }
    }
    world.send(session, Packet::AmmoLeft(AmmoLeft { count }));
    if count > 0 {
        return;
    }
    let done = match next {
        Some(next) => InventoryOperationResult::Move {
            source: next.slot,
            target: SHIELD_SLOT,
            amount: next.count,
            chained: Vec::new(),
        },
        None => InventoryOperationResult::Removed {
            slot: SHIELD_SLOT,
            kind: USED_UP,
        },
    };
    let told = InventoryOperationResponse {
        result: 1,
        operation: Some(done),
        error: None,
    };
    world.send(session, Packet::InventoryOperationResponse(told));
}
