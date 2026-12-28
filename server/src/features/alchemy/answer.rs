//! What the client is told: the answer to its request, and with that of alchemy
//! that ran what changed in the bag.

use packets::agent::alchemy::{AlchemyReinforceResponse, AlchemyStoneResponse};
use packets::agent::inventory::{
    InventoryItemUpdate, InventoryOperationResponse, InventoryOperationResult,
};
use packets::Packet;

use super::Kind;
use crate::held::held_item;
use crate::store::Item;
use crate::world::{SessionId, World};

/// The kind of 0xB034 for what alchemy used up or destroyed.
const BY_ALCHEMY: u8 = 4;

/// An elixir and a stone are answered on an opcode each, with the same body.
pub(super) fn answer(
    world: &mut World,
    session: SessionId,
    kind: Kind,
    answer: AlchemyReinforceResponse,
) {
    let answer = match kind {
        Kind::Elixir => Packet::AlchemyReinforceResponse(answer),
        Kind::AttributeStone | Kind::MagicStone => {
            Packet::AlchemyStoneResponse(AlchemyStoneResponse(answer))
        }
    };
    world.send(session, answer);
}

pub(super) fn refuse(world: &mut World, session: SessionId, kind: Kind, code: u16) {
    answer(
        world,
        session,
        kind,
        AlchemyReinforceResponse::refused(code),
    );
}

/// The equipment of the character `uid` is `now` what alchemy made of it.
pub(super) fn changed(
    world: &mut World,
    uid: u32,
    succeeded: bool,
    now: Item,
) -> AlchemyReinforceResponse {
    let bag = &mut world.player_mut(uid).expect("in the game").character.bag;
    let at = place_of(bag, now.serial);
    bag[at] = now;
    let shown = held_item(&now, world).expect("it has a row");
    let ack = AlchemyReinforceResponse::fused(succeeded, &shown, world.refdata().items());
    ack.expect("its record is that of its class")
}

/// Alchemy ran: one piece of each of `used` is gone, and `ack` says what came of
/// it. The client is told of a stack that is smaller now, then `ack`, and then of
/// the slots that are empty now.
pub(super) fn ran(
    world: &mut World,
    session: SessionId,
    uid: u32,
    kind: Kind,
    used: impl IntoIterator<Item = u64>,
    ack: AlchemyReinforceResponse,
) {
    let left = used.into_iter().map(|used| take(world, uid, used, 1));
    let (smaller, gone): (Vec<Item>, Vec<Item>) = left.partition(|left| left.count > 0);
    for left in &smaller {
        tell_left(world, session, left);
    }
    answer(world, session, kind, ack);
    for left in &gone {
        tell_left(world, session, left);
    }
}

/// The client is told what is `left` of a stack: its new count, or that its slot is
/// empty now.
pub(super) fn tell_left(world: &mut World, session: SessionId, left: &Item) {
    let Item { slot, count, .. } = *left;
    let told = if count > 0 {
        Packet::InventoryItemUpdate(InventoryItemUpdate {
            slot,
            mask: InventoryItemUpdate::QUANTITY,
            quantity: Some(count),
            ..InventoryItemUpdate::default()
        })
    } else {
        let kind = BY_ALCHEMY;
        Packet::InventoryOperationResponse(InventoryOperationResponse {
            result: 1,
            operation: Some(InventoryOperationResult::Removed { slot, kind }),
            error: None,
        })
    };
    world.send(session, told);
}

/// Takes `count` pieces off the item `serial` in the bag; what is left of it.
pub(super) fn take(world: &mut World, uid: u32, serial: u64, count: u16) -> Item {
    let bag = &mut world.player_mut(uid).expect("in the game").character.bag;
    let at = place_of(bag, serial);
    bag[at].count -= count;
    let left = bag[at];
    if left.count == 0 {
        bag.remove(at);
    }
    left
}

fn place_of(bag: &[Item], serial: u64) -> usize {
    let mut serials = bag.iter().map(|item| item.serial);
    let at = serials.position(|own| own == serial);
    at.expect("it was found in the bag")
}
