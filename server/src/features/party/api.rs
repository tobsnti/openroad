//! What the other modules may use of this feature (ADR 0016).

use super::roster::{self, party_of, Why};
use crate::world::World;

/// Whether the character `uid` leads a party.
pub(crate) fn leads(world: &World, uid: u32) -> bool {
    party_of(world, uid).is_some_and(|(_, place)| place == 0)
}

/// The character `uid` leaves the party it is in, if any.
pub(crate) fn leave(world: &mut World, uid: u32) {
    if let Some((number, place)) = party_of(world, uid) {
        roster::leave(world, number, place, Why::Left);
    }
}
