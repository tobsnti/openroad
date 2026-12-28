//! An operation on the inventory (0x7034): one opcode with a sub-kind for each
//! way an item or gold goes in or out.
//!
//! Idea: what the sub-kinds have in common is here, so that each belongs to
//! its feature and is only the operation itself. For all of them the original
//! first stops the character, then checks the same things, and answers once,
//! with 0xB034 [F OpenVSRO, e404152d5].

use packets::agent::inventory::{
    ExchangeGoldRequest, ExchangePutRequest, ExchangeTakeBackRequest, InventoryOperationRequest,
    InventoryOperationResponse, InventoryOperationResult,
};
use packets::agent::mall::MallBuyRequest;
use packets::{Packet, SubKind};

use crate::features::movement::api as movement;
use crate::registrar::{Body, Phases, Registrar};
use crate::world::World;

/// The dead move nothing, but they may buy in the item mall [F OpenVSRO, e404152d5].
/// The client shows no text.
const DEAD: u16 = 2;
/// The character has a stall, or trades and asks for something else
/// [F OpenVSRO, 3fd41c714].
const BUSY: u16 = 0x1834;

/// What the traders do in the window of a trade.
const IN_A_TRADE: [u8; 3] = [
    ExchangePutRequest::KIND,
    ExchangeTakeBackRequest::KIND,
    ExchangeGoldRequest::KIND,
];

// Codes that several operations refuse with [F OpenVSRO, e404152d5].
/// Nothing goes that way: from one worn slot to another, into the storage from
/// a worn slot, or a part of a stack inside the storage or the bag of a pet.
pub(crate) const NOT_POSSIBLE: u16 = 5;
/// The same slot twice, or one outside its container.
pub(crate) const NO_SUCH_SLOT: u16 = 0x1806;
pub(crate) const NO_ROOM: u16 = 0x1807;
pub(crate) const NOTHING_THERE: u16 = 0x1809;
pub(crate) const NOT_ENOUGH_GOLD: u16 = 0x180F;
/// More than the stack holds.
pub(crate) const TOO_MANY: u16 = 0x1814;
pub(crate) const NO_AMOUNT: u16 = 0x1829;

/// `handler` does the operation `P` for the character with the unique id it is
/// given. It returns what was done, or the code of the refusal. What it sends
/// goes out ahead of the answer, as at the vSRO server: the new gold of a sale
/// came 13 ms before its 0xB034 [V capture, peer vSRO].
pub(crate) fn operation<P>(
    r: &mut Registrar,
    handler: fn(&mut World, u32, P) -> Result<InventoryOperationResult, u16>,
) where
    P: SubKind<Whole = InventoryOperationRequest> + Body,
{
    lasting_operation(r, move |world, uid, request| {
        handler(world, uid, request).map(Some)
    });
}

/// As [`operation`], for one that is not always over at once: with `None`, the
/// client gets its answer from whoever ends it.
pub(super) fn lasting_operation<P>(
    r: &mut Registrar,
    handler: impl Fn(&mut World, u32, P) -> Result<Option<InventoryOperationResult>, u16>
        + Send
        + Sync
        + 'static,
) where
    P: SubKind<Whole = InventoryOperationRequest> + Body,
{
    let run = move |world: &mut World, session, request| {
        let uid = world.uid(session)?;
        movement::halt(world, uid);
        let allowed = allowed(world, uid, P::KIND).map(|()| world.stir(uid));
        let done = allowed.and_then(|()| handler(world, uid, request));
        if let Some(done) = done.transpose() {
            world.send(session, answer(done));
        }
        Ok(())
    };
    r.handle_sub(run, Phases::GAME);
}

/// What the client is told of an operation (0xB034): what was done, or the code
/// of the refusal.
pub(crate) fn answer(done: Result<InventoryOperationResult, u16>) -> Packet {
    let (result, operation, error) = match done {
        Ok(operation) => (1, Some(operation), None),
        Err(code) => (2, None, Some(code)),
    };
    Packet::InventoryOperationResponse(InventoryOperationResponse {
        result,
        operation,
        error,
    })
}

/// Whether the character `uid` may do an operation of this `kind` now. Its
/// occupation is 4 with a stall of its own, and 2 or 7 in a trade
/// (`server/data/msgfilter.tsv`).
fn allowed(world: &World, uid: u32, kind: u8) -> Result<(), u16> {
    let dead = world.player(uid).is_some_and(|player| player.dead);
    if dead && kind != MallBuyRequest::KIND {
        return Err(DEAD);
    }
    match world.occupation(uid) {
        4 => Err(BUSY),
        2 | 7 if !IN_A_TRADE.contains(&kind) => Err(BUSY),
        _ => Ok(()),
    }
}
