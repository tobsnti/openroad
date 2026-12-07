//! What a character does with its bag. Using an item (0x704C) is answered the
//! way the vSRO server answers it: 0xB04C with the used slot, what is left of
//! the stack and the request's type word, then the item's effect on the user
//! (0x305C) for the clients that see it. Arc 1 uses only HP and MP potions
//! (decision 0023 E4), and they heal nothing yet: before monsters hit back
//! (arc 2), no character loses HP.

use packets::agent::character_data::{ItemClass, ItemClassResolver};
use packets::agent::prelude::{
    InventoryOperationRequest, ItemUseEffect, ItemUseResponse, ITEM_USE_ERROR_ITEM_GONE,
};
use packets::Packet;

use crate::shop;
use crate::store::BAG_START;
use crate::world::{Phase, Reason, SessionId, World};

/// 0x7034, the inventory's operations. Only buying at a store is done yet
/// ([`shop::buy`]); the others are reported.
pub(crate) fn operation(
    world: &mut World,
    session: SessionId,
    packet: Packet,
) -> Result<(), Reason> {
    let Packet::InventoryOperationRequest(request) = packet else {
        unreachable!("0x7034 decodes to InventoryOperationRequest");
    };
    match request {
        InventoryOperationRequest::Buy {
            tab,
            slot,
            quantity,
            npc_unique_id,
        } => shop::buy(world, session, (tab, slot, quantity, npc_unique_id)),
        _ => Err(Reason::NotHandled),
    }
}

/// The client's refusal for a slot outside the bag. The vSRO server sent it
/// for slots 0x00, 0x06 and 0xFF [V capture, peer vSRO]; the client shows no
/// text for it [V original handler].
const NOT_IN_BAG: u16 = 0x1806;

/// The client's refusal "cannot be used" [V original handler]. Which code the
/// vSRO server sends for an item that is not used is not recorded [U].
const CANNOT_BE_USED: u16 = 0x183E;

/// 0x704C. A potion in the bag loses one; anything else is refused with the
/// client's code for it. The effect goes to every client that knows the user;
/// the captures show only the user's own [U].
pub(crate) fn use_item(
    world: &mut World,
    session: SessionId,
    packet: Packet,
) -> Result<(), Reason> {
    let Packet::ItemUseRequest(request) = packet else {
        unreachable!("0x704C decodes to ItemUseRequest");
    };
    let Some(Phase::Game { uid, .. }) = world.phase(session) else {
        return Err(Reason::NotHandled);
    };
    let (slot, type_id) = (request.slot(), request.type_id());
    match take_potion(world, uid, slot) {
        Ok((ref_id, remaining)) => {
            let used = ItemUseResponse::Success {
                slot,
                remaining,
                type_id,
            };
            world.send(session, Packet::ItemUseResponse(used));
            let effect = Packet::ItemUseEffect(ItemUseEffect {
                unique_id: uid,
                ref_id,
            });
            let observers = world.observers(uid);
            world.broadcast(&observers, effect);
        }
        Err(code) => world.send(
            session,
            Packet::ItemUseResponse(ItemUseResponse::Error { code }),
        ),
    }
    Ok(())
}

/// Takes one from the stack in `slot` of `uid`'s bag if it is an HP or MP
/// potion (itemdata TypeID 3/3/1/1 or 3/3/1/2): the potion's ref and what is
/// left, the slot emptied at 0; or the code of the refusal.
fn take_potion(world: &mut World, uid: u32, slot: u8) -> Result<(u32, u16), u16> {
    let character = &world.player(uid).ok_or(NOT_IN_BAG)?.character;
    if !(BAG_START..character.inventory_size).contains(&slot) {
        return Err(NOT_IN_BAG);
    }
    let held = character.bag.iter().find(|item| item.slot == slot);
    let ref_id = held.ok_or(ITEM_USE_ERROR_ITEM_GONE)?.ref_id;
    let class = world.refdata().items().item_class(ref_id);
    if !matches!(
        class,
        ItemClass::Expendable {
            tid3: 1,
            tid4: 1 | 2
        }
    ) {
        return Err(CANNOT_BE_USED);
    }
    let bag = &mut world.player_mut(uid).ok_or(NOT_IN_BAG)?.character.bag;
    let at = bag.iter().position(|item| item.slot == slot);
    let at = at.ok_or(ITEM_USE_ERROR_ITEM_GONE)?;
    bag[at].count -= 1;
    let remaining = bag[at].count;
    if remaining == 0 {
        bag.remove(at);
    }
    Ok((ref_id, remaining))
}
