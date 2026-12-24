mod attack;
mod death;
mod kill;
mod recovery;
mod skill;
mod wear;

use crate::features::testing::fight::{armed, attack};
use crate::features::testing::{character, frames, opcodes, send, shard};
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

/// Hero attacks the Mangnyang `mob` until it dies, within ten swings of 39
/// steps; what its client is sent in that step.
fn until_dead(world: &mut World, session: SessionId, mob: u32) -> Vec<(u16, Vec<u8>)> {
    send(world, session, attack(mob));
    for _ in 0..10 * 39 {
        world.step();
        let seen = frames(world, session);
        if opcodes(&seen).contains(&0x30BF) {
            return seen;
        }
    }
    panic!("the Mangnyang lives");
}
