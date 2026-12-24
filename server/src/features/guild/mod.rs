//! Guilds: found one at the NPC for guilds (0x70F0) and disband it there
//! (0x70F1), be shown with it, and talk to its members.
//!
//! Idea: a guild is the list of its members, and each is kept as the record the
//! wire has of it (0x3101) ([`roster`]). It names a member by the character's
//! id in the store, so it keeps one that teleports or logs out ([`presence`]).
//! Who goes for good waits for three days before the next guild ([`penalty`]).

pub(crate) mod api;
mod codes;
mod found;
mod penalty;
mod presence;
mod roster;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    roster::register(r);
    presence::register(r);
    penalty::register(r);
    found::register(r);
}
