mod ailing;
mod ailment;
mod ambush;
mod ammo;
mod area;
mod attack;
mod bait;
mod beasts;
mod bleed;
mod blow;
mod curse;
mod death;
mod falcon;
mod foes;
mod kill;
mod knockdown;
mod leap;
mod poisons;
mod recovery;
mod returns;
mod revive;
mod rival;
mod robber;
mod sight;
mod skill;
mod stance;
mod states;
mod stone;
mod stun;
mod taunt;
mod trace;
mod traps;
mod wall;
mod weaken;
mod wear;

use crate::features::testing::character;
use crate::features::testing::fight::{against, until_dead, MANGNYANG};
use crate::store::Character;

/// The Tiger Woman 10 units east of [`hero`].
const TIGER: &str = "1954\t25000\t979.0\t0.0\t1419.0\r\n";

fn hero() -> Character {
    character("Hero", 969.0, 1419.0)
}
