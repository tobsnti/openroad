//! What the other modules may use of this feature (ADR 0016).

use super::roster::{self, party_of, Why};
use crate::world::World;

/// The character `uid` leaves the party it is in, if any.
pub(crate) fn leave(world: &mut World, uid: u32) {
    if let Some((number, place)) = party_of(world, uid) {
        roster::leave(world, number, place, Why::Left);
    }
}
