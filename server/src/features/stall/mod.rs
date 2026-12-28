//! A player's stall. Its owner opens it (0x70B1), puts items in at a price and
//! puts it on sale (0x70BA) and closes it (0x70B2); others enter (0x70B3), buy
//! (0x70B4) and leave (0x70B5). The checks, their order, their codes and the
//! order of the packets are the original's, as far as this server has the
//! states they read [F OpenVSRO, 3fd41c714]. What a stall in the stall network
//! sells is found and bought from anywhere in a town ([`network`]).
//!
//! Idea: a stall owns nothing. It is a list of what its owner sells ([`state`]),
//! so one that closes just goes away. A buy is a trade of an item for gold in
//! one handler, so the store writes both characters or neither.
//!
//! The original keeps a trade byte per player. Here it follows from the stalls
//! ([`occupation`]), so it cannot go stale.

mod network;
mod owner;
mod state;
#[cfg(test)]
mod tests;
mod visitor;

use bytes::Bytes;
use packets::agent::chat::chat_type;
use packets::agent::entity_spawn::{SpawnKind, SpawnedEntity};
use packets::agent::stall::{write_rows, StallItemRow};
use packets::Packet;

use crate::held::held_item;
use crate::question;
use crate::registrar::Registrar;
use crate::store::Item;
use crate::world::{SessionId, World};
use state::{Stall, Stalls};

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Stalls>();
    r.dimension("occupation", occupation);
    r.look(look);
    r.on_leave(gone);
    r.on_interrupt(gone);
    r.channel(chat_type::STALL, |world, uid| {
        everyone_at(world, uid).ok_or(NOT_AT_A_STALL)
    });
    network::register(r);
    owner::register(r);
    visitor::register(r);
}

/// Who is at no stall does not speak in its chat.
const NOT_AT_A_STALL: u16 = 5;
/// Who trades, or asks or is asked for a trade or into a party, neither opens
/// nor enters a stall. The original's client words it as "I am busy".
const BUSY: u16 = 0x3C16;

// Why a stall closes, as 0x30B9 says.
const OWNER_DIED: u16 = 0x3C0E;
/// The owner logs out, or leaves the world or the place.
const OWNER_LEFT: u16 = 0x3C15;

/// The item whose model stands for the stall; 0 is the model of the owner's
/// race. The original takes another from an item the owner used, which this
/// server does not have.
const DECORATION: u32 = 0;

/// The original's trade byte: 4 for who has a stall, 2 for who is at one.
fn occupation(world: &World, uid: u32) -> u8 {
    let stalls = world.state::<Stalls>();
    if stalls.of(uid).is_some() {
        4
    } else if stalls.visited_by(uid).is_some() {
        2
    } else {
        0
    }
}

/// Who comes near later sees the stall as well.
fn look(world: &World, uid: u32, shown: &mut SpawnedEntity) {
    let Some(mine) = world.state::<Stalls>().of(uid) else {
        return;
    };
    if let SpawnKind::Player { stall, .. } = &mut shown.kind {
        *stall = Some((mine.title().to_owned(), DECORATION));
    }
}

/// The character `uid` dies, asks to log out or leaves: its stall closes, or it
/// leaves the one it is at.
fn gone(world: &mut World, uid: u32) {
    let died = world.player(uid).is_some_and(|player| player.dead);
    let why = if died { OWNER_DIED } else { OWNER_LEFT };
    if !owner::close(world, uid, why) {
        visitor::go(world, uid);
    }
}

/// Whether something keeps the character `uid` from a stall ([`BUSY`]). The
/// dead and who talks to an NPC do not come this far (`server/data/msgfilter.tsv`).
fn is_busy(world: &World, uid: u32) -> bool {
    let asked = question::busy_with(world, uid).any(|q| q.petition.is_party());
    asked || world.occupation(uid) != 0
}

/// The sessions of everyone at the stall the character `uid` is at, its owner
/// first; `None` if it is at none.
fn everyone_at(world: &World, uid: u32) -> Option<Vec<SessionId>> {
    let there = world.state::<Stalls>().company_of(uid)?.into_iter();
    Some(there.filter_map(|uid| world.session_of(uid)).collect())
}

/// What `stall` sells, as the wire lists it.
fn rows(stall: &Stall, world: &World) -> Vec<StallItemRow> {
    let rows = stall.wares().map(|(slot, ware)| StallItemRow {
        item: held_item(&Item { slot, ..ware.item }, world).expect(SHOWN),
        inventory_slot: ware.item.slot,
        quantity: ware.item.count,
        price: ware.price,
    });
    rows.collect()
}

/// [`rows`] of the stall of `owner` as 0xB0BA and 0x30B7 carry them.
fn listing(world: &World, owner: u32) -> Bytes {
    let stall = world.state::<Stalls>().of(owner);
    let rows = stall.map_or(Vec::new(), |stall| rows(stall, world));
    write_rows(&rows, world.refdata().items()).expect(SHOWN)
}

/// Nothing goes on sale that cannot be written ([`owner`]).
const SHOWN: &str = "an item for sale can be written";

/// Sends `packet` to everyone at the stall the character `uid` is at.
fn tell_everyone_at(world: &mut World, uid: u32, packet: Packet) {
    let there = everyone_at(world, uid).unwrap_or_default();
    world.broadcast(&there, packet);
}
