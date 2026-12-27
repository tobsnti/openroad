//! A wall ([`Wall`]) that a character holds up. It takes hits for them until it breaks, until
//! they lack the MP for it, or until they are frozen, stunned or dead. Meanwhile they stand
//! where they are, and end it to walk on [F OpenVSRO, e404152d5].

use super::cast::{end, on};
use crate::refdata::{Buff, Wall};
use crate::registrar::Registrar;
use crate::world::World;

/// The motion of who holds a wall, by its number in 0x3015 and in the dimension `movement`
/// of `server/data/msgfilter.tsv`.
const MOTION_WALL: u8 = 17;

/// Why nobody holds two walls.
const HOLDS_ONE: u16 = 0x3009;

pub(super) fn register(r: &mut Registrar) {
    r.dimension("movement", |world, uid| motion(world, uid).unwrap_or(0));
    r.look(|world, uid, shown| {
        if let (Some(state), Some(motion)) = (&mut shown.state, motion(world, uid)) {
            state.motion_state = motion;
        }
    });
}

fn motion(world: &World, uid: u32) -> Option<u8> {
    wall(world, uid).map(|_| MOTION_WALL)
}

/// The wall that `uid` holds, and what it still takes.
pub(crate) fn wall(world: &World, uid: u32) -> Option<(Wall, u32)> {
    let holds = on(world, uid).find_map(|b| Some((b.buff.wall?, b.left?)));
    holds.filter(|(_, left)| *left > 0)
}

/// Why `uid` may not raise `buff` now, if it is a wall and it may not.
pub(super) fn refusal(world: &World, uid: u32, buff: &Buff) -> Option<u16> {
    let second = buff.wall.is_some() && wall(world, uid).is_some();
    second.then_some(HOLDS_ONE)
}

/// `uid` lets its wall go.
pub(crate) fn let_go(world: &mut World, uid: u32) {
    end(world, uid, |b| b.buff.wall.is_some());
}
