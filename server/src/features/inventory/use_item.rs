//! What a character does with its bag. Using an item (0x704C) is answered the
//! way the vSRO server answers it: 0xB04C with the used slot, what is left of
//! the stack and the request's type word, then the item's effect on the user
//! (0x305C) for the clients that see it. HP and MP potions are used (decision
//! 0023 E4) and heal ([`combat::drink`]); so are return scrolls
//! ([`travel::start_scroll`]).

use packets::agent::character_data::{ItemClass, ItemClassResolver};
use packets::agent::prelude::{
    InventoryOperationResponse, InventoryOperationResult, ItemUseEffect, ItemUseRequest,
    ItemUseResponse, ITEM_USE_ERROR_ITEM_GONE, ITEM_USE_ERROR_REUSE_DELAY,
};
use packets::Packet;

use crate::features::combat::api as combat;
use crate::features::movement::api::{motion, Motion};
use crate::features::travel::api as travel;
use crate::registrar::{Phases, Registrar};
use crate::store::BAG_START;
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(use_item, Phases::GAME);
}

/// The client's refusal for a slot outside the bag. The vSRO server sent it
/// for slots 0x00, 0x06 and 0xFF [V capture, peer vSRO]; the client shows no
/// text for it [V original handler].
const NOT_IN_BAG: u16 = 0x1806;

/// The client's refusal "cannot be used" [V original handler]. Which code the
/// vSRO server sends for an item that is not used is not recorded [U].
const CANNOT_BE_USED: u16 = 0x183E;

/// The refusal of a return scroll for a character that sits
/// [F OpenVSRO, e404152d5].
const SITS: u16 = 5;

/// What a used item does.
#[derive(Clone, Copy)]
enum Use {
    /// An HP or MP potion, by its itemdata TypeID4.
    Potion(u32),
    /// A return scroll, working its `Param1` in milliseconds.
    Scroll(u64),
}

/// 0x704C. A potion or a return scroll in the bag loses one; anything else is
/// refused with the client's code for it. A scroll starts working before the
/// answer, a potion heals after the effect, as at the vSRO server
/// (`0x305c.log:13`, `0x3057.log:724`). The effect goes to every client that
/// knows the user; the captures show only the user's own [U]. Behind it the
/// user is told that a used-up item is gone (`0xb034.log`, seven of seven,
/// always kind 2) [V capture, peer vSRO].
fn use_item(world: &mut World, session: SessionId, request: ItemUseRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let (slot, type_id) = (request.slot(), request.type_id());
    match take(world, uid, slot) {
        Ok((ref_id, remaining, usage)) => {
            if let Use::Scroll(ms) = usage {
                travel::start_scroll(world, uid, ms);
            }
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
            if remaining == 0 {
                let gone = InventoryOperationResponse {
                    result: 1,
                    operation: Some(InventoryOperationResult::Removed { slot, kind: 2 }),
                    error: None,
                };
                world.send(session, Packet::InventoryOperationResponse(gone));
            }
            if let Use::Potion(kind) = usage {
                combat::drink(world, uid, ref_id, kind);
            }
        }
        Err(code) => world.send(
            session,
            Packet::ItemUseResponse(ItemUseResponse::Error { code }),
        ),
    }
    Ok(())
}

/// Takes one from the stack in `slot` of `uid`'s bag if it is an HP or MP
/// potion (itemdata TypeID 3/3/1/1 or 3/3/1/2) whose kind may be drunk again
/// or a return scroll while none works and the character does not sit: the
/// item's ref, what is left, the slot emptied at 0, and what it does; or the
/// code of the refusal. A second scroll while one works is refused [U].
fn take(world: &mut World, uid: u32, slot: u8) -> Result<(u32, u16, Use), u16> {
    let player = world.player(uid).ok_or(NOT_IN_BAG)?;
    let character = &player.character;
    if !(BAG_START..character.inventory_size).contains(&slot) {
        return Err(NOT_IN_BAG);
    }
    let held = character.bag.iter().find(|item| item.slot == slot);
    let ref_id = held.ok_or(ITEM_USE_ERROR_ITEM_GONE)?.ref_id;
    let items = world.refdata().items();
    let potion = match items.item_class(ref_id) {
        ItemClass::Expendable {
            tid3: 1,
            tid4: kind @ (1 | 2),
        } => Some(kind),
        _ => None,
    };
    let row = i32::try_from(ref_id).ok().and_then(|id| items.get(&id));
    let scroll = row
        .filter(|row| row.is_return_scroll())
        .and_then(|row| u64::try_from(row.param(1)?).ok());
    let usage = match (potion, scroll) {
        (Some(kind), _) if !combat::may_drink(world, uid, kind) => {
            return Err(ITEM_USE_ERROR_REUSE_DELAY);
        }
        (Some(kind), _) => Use::Potion(kind),
        (None, Some(_)) if motion(world, uid) == Motion::Sits => return Err(SITS),
        (None, Some(ms)) if !world.scroll_works(uid) => Use::Scroll(ms),
        _ => return Err(CANNOT_BE_USED),
    };
    let bag = &mut world.player_mut(uid).ok_or(NOT_IN_BAG)?.character.bag;
    let at = bag.iter().position(|item| item.slot == slot);
    let at = at.ok_or(ITEM_USE_ERROR_ITEM_GONE)?;
    bag[at].count -= 1;
    let remaining = bag[at].count;
    if remaining == 0 {
        bag.remove(at);
    }
    Ok((ref_id, remaining, usage))
}
