//! A match: two teams that fight each other for a while in a copy of a world of their own
//! [F OpenVSRO, e404152d5]. The Battle Arena has matches, and so has Capture the Flag.
//!
//! Idea: here is what they have in common ([`fight`]), and what the two teams fight for is up to
//! each game. A match is known by its layer, and who is in it by the id in the store: a teleport
//! gives a character a new unique id.

pub(crate) mod api;
mod fight;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    fight::register(r);
}
