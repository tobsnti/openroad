mod drop;
mod ground;

use crate::features::testing::character;
use crate::store::Character;

/// It runs 50 units a second.
fn hero() -> Character {
    character("Hero", 969.0, 1419.0)
}
