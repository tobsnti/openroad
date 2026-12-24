mod drop;
mod ground;

use crate::features::testing::character;
use crate::features::testing::fight::{arena, MANGNYANG};
use crate::features::testing::gold::add_piles;
use crate::refdata::RefData;
use crate::store::Character;

/// It runs 50 units a second.
fn hero() -> Character {
    character("Hero", 969.0, 1419.0)
}

/// The Mangnyang, a level 1 monster, which drops 28 to 59 gold
/// (`levelgold.txt:1`), and the first six columns of `leveldata.txt:1`.
fn golden() -> RefData {
    let mut refdata = arena(MANGNYANG);
    refdata.add_levels("1\t118\t1\t0\t0\t24\r\n").unwrap();
    add_piles(&mut refdata);
    refdata.add_level_gold("1\t28\t59\r\n");
    refdata
}
