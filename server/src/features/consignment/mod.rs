//! Consignment: a character leaves goods with a merchant, and what nobody buys in
//! time it takes back ([`packets::agent::consignment`]). Nobody can buy yet.
//!
//! Idea: the goods of all accounts are in memory, by their numbers. What a request
//! changes is one change set (ADR 0018): the item is in the bag or with the
//! merchant, never in both or in none, whenever the server stops, and the deposit
//! is paid for a good that is there.
//!
//! What has no other mark is [F OpenVSRO, e404152d5].

mod back;
mod goods;
mod leave;
mod tables;
#[cfg(test)]
mod tests;

use packets::agent::prelude::{ConsignmentListRequest, ConsignmentListResponse};
use packets::Packet;

use crate::registrar::{Phases, Registrar};
use crate::talk;
use crate::tick::Stage;
use crate::world::{Reason, SessionId, World};
use goods::Goods;

pub(crate) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_goods.sql")];
    r.persist::<Goods>("consignment", steps);
    r.handle(list, Phases::GAME);
    r.handle(leave::leave, Phases::GAME);
    r.handle(back::back, Phases::GAME);
    r.timer(Stage::Timers, goods::run_out);
}

/// The merchant does not deal with the character.
const NO_MERCHANT: u16 = 0x7009;
/// The item or the good is not what the client takes it for.
const NOT_THERE: u16 = 3;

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
