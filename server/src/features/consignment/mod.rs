//! Consignment: a character leaves goods with a merchant, every other one can search
//! and buy them, and the seller fetches the gold, or what nobody bought in time
//! ([`packets::agent::consignment`]).
//!
//! Idea: the goods of all accounts are in memory, by their numbers. What a request
//! changes is one change set (ADR 0018): the item is in the bag or with the
//! merchant, never in both or in none, whenever the server stops, and gold goes
//! together with what it is for.
//!
//! What has no other mark is [F OpenVSRO, e404152d5].

mod back;
mod buy;
mod goods;
mod leave;
mod search;
mod settle;
mod tables;
#[cfg(test)]
mod tests;
mod ticket;

use packets::agent::prelude::{ConsignmentListRequest, ConsignmentListResponse};
use packets::Packet;

use crate::registrar::{Phases, Registrar};
use crate::talk;
use crate::tick::Stage;
use crate::world::{Reason, SessionId, World};
use goods::Goods;
use search::Found;

pub(crate) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_goods.sql")];
    r.persist::<Goods>("consignment", steps);
    r.handle(list, Phases::GAME);
    r.handle(leave::leave, Phases::GAME);
    r.handle(back::back, Phases::GAME);
    r.state::<Found>();
    r.on_leave(search::forget);
    r.handle(search::search, Phases::GAME);
    r.handle(search::look, Phases::GAME);
    r.handle(search::close, Phases::GAME);
    r.handle(buy::buy, Phases::GAME);
    r.handle(settle::settle, Phases::GAME);
    r.timer(Stage::Timers, goods::run_out);
    ticket::register(r);
}

/// The merchant does not deal with the character.
const NO_MERCHANT: u16 = 0x7009;
/// The item or the good is not what the client takes it for.
const NOT_THERE: u16 = 3;
/// The bag has no free slot.
const NO_ROOM: u16 = 0x700E;

/// Whether the character `uid` deals with the merchant, which all requests but
/// 0x750E need.
fn at_merchant(world: &World, uid: u32) -> Result<(), u16> {
    let there = world.occupation(uid) == talk::CONSIGNMENT;
    there.then_some(()).ok_or(NO_MERCHANT)
}

/// The id of the account that the character `uid` belongs to.
fn account(world: &World, uid: u32) -> u32 {
    let jid = world.jid(uid);
    jid.expect("a character in the game has an account")
}

/// 0x750E, which the original client sends after the entry, wherever its
/// character is.
fn list(world: &mut World, session: SessionId, _: ConsignmentListRequest) -> Result<(), Reason> {
    let account = account(world, world.uid(session)?);
    let own = world.state::<Goods>().of(account);
    let goods = own.map(|(id, good)| good.entry(id)).collect();
    let answer = ConsignmentListResponse::Goods { goods };
    world.send(session, Packet::ConsignmentListResponse(answer));
    Ok(())
}
