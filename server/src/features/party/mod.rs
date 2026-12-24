//! Parties: found one with another character (0x7060), ask others in (0x7062),
//! leave it (0x7061) and expel a member (0x7063).
//!
//! Idea: a party is the list of its members, the leader first ([`roster`]).
//! The world knows a character by its unique id, which every teleport changes;
//! the party keeps the character's id in the store and so outlasts it. The
//! wire names a member by its JID. For each member the party keeps the record
//! the others were last told ([`member`]), and that is what the roster repeats
//! to who comes in, as the vSRO server does [V capture, peer vSRO].
//!
//! The original keeps a party byte per player: 0 none, 1 asking or asked, 2 in
//! a party [F OpenVSRO, 3fd41c714]. Here it follows from the parties and the
//! open questions ([`crate::question`]), so it cannot go stale.

mod invite;
mod leave;
mod member;
mod roster;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    roster::register(r);
    invite::register(r);
    leave::register(r);
}
