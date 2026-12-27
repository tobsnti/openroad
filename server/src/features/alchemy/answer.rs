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
    let mut gone = Vec::new();
    for used in used {
        let Item { slot, count, .. } = take_one(world, uid, used);
        if count == 0 {
            gone.push(slot);
            continue;
        }
        let left = InventoryItemUpdate {
            slot,
            mask: InventoryItemUpdate::QUANTITY,
            quantity: Some(count),
            ..InventoryItemUpdate::default()
        };
        world.send(session, Packet::InventoryItemUpdate(left));
    }
    answer(world, session, kind, ack);
    for slot in gone {
        let gone = InventoryOperationResponse {
            result: 1,
            operation: Some(InventoryOperationResult::Removed {
                slot,
                kind: BY_ALCHEMY,
            }),
            error: None,
        };
        world.send(session, Packet::InventoryOperationResponse(gone));
    }
}

/// Takes one piece off the item `serial` in the bag; what is left of it.
fn take_one(world: &mut World, uid: u32, serial: u64) -> Item {
    let bag = &mut world.player_mut(uid).expect("in the game").character.bag;
    let at = place_of(bag, serial);
    bag[at].count -= 1;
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
