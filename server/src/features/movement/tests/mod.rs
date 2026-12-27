mod motion;
mod riding;
mod walking;
mod walls;

use crate::features::testing::{character, shard};
use crate::refdata::RefData;
use crate::store::Character;
use crate::world::{SessionId, World};

/// It runs 50 units a second.
fn hero() -> Character {
    character("Hero", 969.0, 1419.0)
}

/// [`hero`] in the game, in a world of `refdata`.
fn entered(refdata: RefData) -> (World, SessionId, u32) {
    let (world, cast) = shard(refdata, |_| {}, vec![hero()]);
    (world, cast[0].0, cast[0].1)
}
