mod attack;
mod death;
mod recovery;
mod skill;

use crate::features::testing::fight::armed;
use crate::features::testing::{character, shard};
use crate::refdata::RefData;
use crate::store::Character;
use crate::world::{SessionId, World};

/// The Mangnyang and the Tiger Woman 10 units east of [`hero`].
const MANGNYANG: &str = "1933\t25000\t979.0\t0.0\t1419.0\r\n";
const TIGER: &str = "1954\t25000\t979.0\t0.0\t1419.0\r\n";

fn hero() -> Character {
    character("Hero", 969.0, 1419.0)
}

/// `hero` with the sword in the game, in a world of `refdata`: its session,
/// its uid and the first monster's.
fn against(refdata: RefData, hero: Character) -> (World, SessionId, u32, u32) {
    let (world, cast) = shard(refdata, |_| {}, vec![armed(hero)]);
    let monster = world.monsters().next().expect("it is placed").0;
    (world, cast[0].0, cast[0].1, monster)
}
