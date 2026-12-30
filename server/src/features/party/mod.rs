//! Parties: found one with another character (0x7060), ask others in (0x7062),
//! leave it (0x7061) and expel a member (0x7063), look for members on the board
//! ([`board`]) and apply there for a place in one ([`apply`]).
//!
//! Idea: a party is the list of its members, the leader first ([`roster`]).
//! The world knows a character by its unique id, which every teleport changes;
//! the party keeps the character's id in the store and so outlasts it. The
//! wire names a member by its JID. For each member the party keeps the record
//! the others were last told ([`member`]), and that is what the roster repeats
//! to who comes in, as the vSRO server does [V capture, peer vSRO]. Who of
//! them gains from a monster's death is in [`sharing`].
//!
//! The original keeps a party byte per player ([`standing`]). Here it follows
//! from the parties and the open questions ([`crate::question`]), so it cannot
//! go stale.

pub(crate) mod api;
mod apply;
mod board;
mod codes;
mod invite;
mod leave;
mod member;
mod roster;
mod sharing;
#[cfg(test)]
mod tests;

use crate::question;
use crate::registrar::Registrar;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.dimension("party", standing);
    r.hunters(sharing::hunters);
    r.sharers(sharing::sharers);
    r.comrades(sharing::comrades);
    r.gainers(sharing::gainers);
    r.bars_suit(|world, uid| {
        let party = roster::party_of(world, uid).is_some();
        (party || board::entry_of(world, uid).is_some()).then_some(codes::IN_PARTY)
    });
    roster::register(r);
    invite::register(r);
    leave::register(r);
    board::register(r);
    apply::register(r);
}

/// The original's party byte: 2 for a member, 1 for who is about to become one
/// ([`asked`]), else 0 [F OpenVSRO, 3fd41c714]. It decides which requests about
/// a party a client may send (`server/data/msgfilter.tsv`). The original also
/// counts an entry on the board, for which that table has no rule.
fn standing(world: &World, uid: u32) -> u8 {
    match roster::party_of(world, uid) {
        Some(_) => 2,
        None => u8::from(asked(world, uid)),
    }
}

/// Whether the character `uid` founds a party, is asked into one or applies
/// for one.
fn asked(world: &World, uid: u32) -> bool {
    question::busy_with(world, uid).any(|q| q.petition.is_party()) || apply::applies(world, uid)
}
