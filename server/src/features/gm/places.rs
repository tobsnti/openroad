//! The commands that take a character to another place [F OpenVSRO,
//! e404152d5]. Each is a teleport: whoever travels leaves its trade and its
//! stall, and nobody asks whether it fights or is dead.

use packets::agent::ingame::{gm_error, GmPlace};

use super::{named, Done, Outcome};
use crate::features::travel::api::return_point;
use crate::store::Position;
use crate::walk::{in_region, in_world};
use crate::world::{Player, World};

/// The world everybody is in, `INS_DEFAULT` of the user's
/// `gameworlddata.txt`. There are no others yet.
const WORLD: u16 = 1;

/// 0x02 and 0x03: the character `uid` goes to its own return point.
pub(super) fn home(world: &World, uid: u32) -> Outcome {
    let character = &player(world, uid)?.character;
    let home = return_point(world.refdata().teleports(), character);
    Ok(leaves(uid, home.ok_or(gm_error::PLACE)?))
}

/// 0x08: `uid` goes to where the character `name` is.
pub(super) fn join(world: &World, uid: u32, name: &str) -> Outcome {
    let (_, other) = named(world, name)?;
    Ok(leaves(uid, other.character.position))
}

/// 0x10: `uid` goes to `to`.
pub(super) fn go(world: &World, uid: u32, to: GmPlace) -> Outcome {
    Ok(leaves(uid, place(world, to)?))
}

/// 0x11: the character `name` comes to `to`, or to where `uid` is.
pub(super) fn fetch(world: &World, uid: u32, name: &str, to: Option<GmPlace>) -> Outcome {
    let (other, _) = named(world, name)?;
    let to = match to {
        Some(to) => place(world, to)?,
        None => player(world, uid)?.character.position,
    };
    Ok(leaves(other, to))
}

fn leaves(uid: u32, to: Position) -> Done {
    Done {
        goes: Some((uid, to)),
        ..Done::default()
    }
}

fn player(world: &World, uid: u32) -> Result<&Player, u16> {
    world.player(uid).ok_or(gm_error::NOBODY)
}

/// `to`, if its region is one of the user's `refregion.txt`. That the point has
/// to lie in it is this server's [S]: a client that is told of one outside
/// would load a place where the character is not.
fn place(world: &World, to: GmPlace) -> Result<Position, u16> {
    let at = Position {
        region: to.region,
        x: to.x,
        y: to.y,
        z: to.z,
        heading: 0,
    };
    let known = to.world == WORLD && world.refdata().regions.contains(&at.region);
    let point = [at.x, at.y, at.z].iter().all(|v| v.is_finite());
    let inside = point && in_region(in_world(at)).0 == at.region;
    (known && inside).then_some(at).ok_or(gm_error::PLACE)
}
