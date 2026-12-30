//! What the other modules may use of this feature (ADR 0016).

use super::level;
use crate::world::World;

pub(crate) use super::points::points;

/// The berserk of the character `uid` has this `level` from now on, up to six and 0 for none.
/// False if the character is not in the game.
pub fn set_level(world: &mut World, uid: u32, level: u8) -> bool {
    let there = world.player(uid).is_some();
    if there {
        level::set(world, uid, level);
    }
    there
}
