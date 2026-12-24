//! Walking: a client asks to go somewhere (0x7021), and the world moves its
//! character there, a step at a time, at its run speed.
//!
//! An accepted request gets exactly one 0xB021, to the client and to every
//! client the character is shown to; a refused one gets none: the
//! original server builds 0xB021 only at the end of its success path
//! [V original server]. The answer carries no start position; the captured
//! vSRO server leaves it out in a quarter of its frames (1,543 of 6,180)
//! [V capture, peer vSRO], and the client walks from where it is.
//!
//! Dungeons are refused: their coordinates are outside the region grid
//! ([`crate::walk`]).

use packets::agent::prelude::{MovementPositionUpdate, MovementRequest, MovementResponse};
use packets::region::{is_dungeon, REGION_SIZE};
use packets::Packet;

use crate::registrar::{Phases, Registrar};
use crate::store::Position;
use crate::walk::{in_region, in_world, Point, Walk};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(request, Phases::GAME);
}

/// 0x7021.
fn request(world: &mut World, session: SessionId, request: MovementRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let player = world
        .player_mut(uid)
        .expect("a character in the game has a player");
    let answer = match request {
        MovementRequest::ToLocation { region, x, y, z } => {
            let at = player.character.position;
            let inside = |v: i32| (0..=REGION_SIZE as i32).contains(&v);
            if is_dungeon(region) || is_dungeon(at.region) || !inside(x) || !inside(z) {
                return Ok(());
            }
            let there = Position {
                region,
                x: x as f32,
                y: y as f32,
                z: z as f32,
                heading: 0,
            };
            player.walk = Some(Walk {
                from: in_world(at),
                to: in_world(there),
                speed: player.run_speed,
                steps: 0,
            });
            MovementResponse {
                unique_id: uid,
                has_destination: true,
                region,
                x,
                y,
                z,
                angle: 0,
            }
        }
        MovementRequest::ToAngle { angle } => {
            player.walk = None;
            player.character.position.heading = angle;
            MovementResponse {
                unique_id: uid,
                has_destination: false,
                region: 0,
                x: 0,
                y: 0,
                z: 0,
                angle,
            }
        }
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::MovementResponse(answer));
    Ok(())
}

/// The character `uid` stops where it is. If it walked, whoever sees it is told
/// where that is (0xB023) [F OpenVSRO, e404152d5].
pub(crate) fn halt(world: &mut World, uid: u32) {
    let walking = world.player_mut(uid).filter(|p| p.walk.is_some());
    let Some(player) = walking else {
        return;
    };
    player.walk = None;
    let at = player.character.position;
    let stopped = MovementPositionUpdate {
        unique_id: uid,
        region: at.region,
        x: at.x,
        y: at.y,
        z: at.z,
        heading: at.heading,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::MovementPositionUpdate(stopped));
}

/// Walks character `uid` straight toward `there` until it is `short` units
/// from it; the clients that know it are told where, as for a requested walk.
pub(crate) fn approach(world: &mut World, uid: u32, there: Position, short: f32) {
    let player = world.player_mut(uid).expect("who approaches is a player");
    let (here, there) = (in_world(player.character.position), in_world(there));
    let (dx, dz) = (there.x - here.x, there.z - here.z);
    let share = 1.0 - short / dx.hypot(dz);
    let to = Point {
        x: here.x + dx * share,
        y: there.y,
        z: here.z + dz * share,
    };
    player.walk = Some(Walk {
        from: here,
        to,
        speed: player.run_speed,
        steps: 0,
    });
    let (region, local) = in_region(to);
    let told = MovementResponse {
        unique_id: uid,
        has_destination: true,
        region,
        x: local.x.round() as i32,
        y: local.y.round() as i32,
        z: local.z.round() as i32,
        angle: 0,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::MovementResponse(told));
}
