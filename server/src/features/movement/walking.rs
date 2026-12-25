//! Walking: a client asks to go somewhere (0x7021), and the world moves its
//! character there, a step at a time, at the speed of its gait ([`pace`]).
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
//!
//! It also turns on the spot (0x7024), as its client reports.
//!
//! Who rides does neither by itself: the mount walks and turns ([`go`],
//! [`face`]), and every frame about it names the mount ([`World::mover`]).

use packets::agent::ingame::{
    EntitySpeedUpdate, MovementAngleRequest, MovementAngleResponse, BODY_STATE_BERSERK,
};
use packets::agent::prelude::{MovementPositionUpdate, MovementRequest, MovementResponse};
use packets::region::{is_dungeon, REGION_SIZE};
use packets::Packet;

use super::motion::pace;
use crate::boosts::Value;
use crate::registrar::{Phases, Registrar};
use crate::store::Position;
use crate::walk::{in_region, in_world, short_of, Walk};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(request, Phases::GAME);
    r.handle(turn, Phases::GAME);
}

/// 0x7021. In the saddle the vSRO server left it unanswered, 2 of 2
/// [V capture, peer vSRO].
fn request(world: &mut World, session: SessionId, request: MovementRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    if !world.rides(uid) {
        go(world, uid, request);
    }
    Ok(())
}

/// The character `uid`, or the mount under it, goes where its client asks.
pub(crate) fn go(world: &mut World, uid: u32, request: MovementRequest) {
    let (mover, speed) = (world.mover(uid), pace(world, uid));
    let player = world
        .player_mut(uid)
        .expect("a character in the game has a player");
    let answer = match request {
        MovementRequest::ToLocation { region, x, y, z } => {
            let at = player.character.position;
            let inside = |v: i32| (0..=REGION_SIZE as i32).contains(&v);
            if is_dungeon(region) || is_dungeon(at.region) || !inside(x) || !inside(z) {
                return;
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
                goal: in_world(there),
                speed,
                steps: 0,
            });
            MovementResponse {
                unique_id: mover,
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
                unique_id: mover,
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
}

/// 0x7024: the character turned on the spot. In the saddle nothing happens
/// [F OpenVSRO, 3fd41c714].
fn turn(world: &mut World, session: SessionId, turn: MovementAngleRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    if !world.rides(uid) {
        face(world, uid, turn.angle);
    }
    Ok(())
}

/// The character `uid`, or the mount under it, turned on the spot to `angle`.
/// Whoever sees it is told (0xB024), its own client too. Nothing happens while
/// it walks to a place [F OpenVSRO, e404152d5].
pub(crate) fn face(world: &mut World, uid: u32, angle: u16) {
    let unique_id = world.mover(uid);
    let player = world
        .player_mut(uid)
        .expect("a character in the game has a player");
    if player.walk.is_some() {
        return;
    }
    player.character.position.heading = angle;
    let turned = MovementAngleResponse { unique_id, angle };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::MovementAngleResponse(turned));
}

/// The character `uid` stops where it is. If it walked, whoever sees it is told
/// where that is (0xB023) [F OpenVSRO, e404152d5].
pub(crate) fn halt(world: &mut World, uid: u32) {
    let unique_id = world.mover(uid);
    let walking = world.player_mut(uid).filter(|p| p.walk.is_some());
    let Some(player) = walking else {
        return;
    };
    player.walk = None;
    let at = player.character.position;
    let stopped = MovementPositionUpdate {
        unique_id,
        region: at.region,
        x: at.x,
        y: at.y,
        z: at.z,
        heading: at.heading,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::MovementPositionUpdate(stopped));
}

/// The character `uid` goes at the speeds of its model, in berserk at twice
/// those [F OpenVSRO, e404152d5], with what boosts them on top, and in the saddle
/// at those of its mount [F OpenVSRO, 3fd41c714]. Whoever sees it is told them
/// (0x30D0). For whatever changes them, or its gait. A walk goes on at the new
/// speed from where it is.
pub(crate) fn update_speeds(world: &mut World, uid: u32) {
    let player = world.player(uid).expect("who has speeds is a player");
    let (walk_speed, run_speed) = match world.mount(uid) {
        Some(mount) => {
            let model = world.refdata().mount(mount.ref_id);
            let model = model.expect("what is ridden has a mount's model");
            (model.walk_speed, model.run_speed)
        }
        None => {
            let model = world.refdata().character(player.character.ref_id);
            let model = model.expect("the join found it");
            let factor = match world.body_state(uid) {
                BODY_STATE_BERSERK => 2.0,
                _ => 1.0,
            };
            let boosts = world.boosts(uid);
            let boosted = |speed: f32| boosts.on(Value::Speed, speed * factor);
            (boosted(model.walk_speed), boosted(model.run_speed))
        }
    };
    let speeds = EntitySpeedUpdate {
        unique_id: world.mover(uid),
        walk_speed,
        run_speed,
    };
    let player = world.player_mut(uid).expect("checked above");
    (player.walk_speed, player.run_speed) = (speeds.walk_speed, speeds.run_speed);
    let speed = pace(world, uid);
    let player = world.player_mut(uid).expect("checked above");
    if let Some(walk) = player.walk.as_mut().filter(|w| w.speed != speed) {
        walk.from = in_world(player.character.position);
        walk.speed = speed;
        walk.steps = 0;
    }
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::EntitySpeedUpdate(speeds));
}

/// Walks character `uid` straight toward `there` until it is `short` units
/// from it; the clients that know it are told where, as for a requested walk.
pub(crate) fn approach(world: &mut World, uid: u32, there: Position, short: f32) {
    let (unique_id, speed) = (world.mover(uid), pace(world, uid));
    let player = world.player_mut(uid).expect("who approaches is a player");
    let here = in_world(player.character.position);
    let to = short_of(here, in_world(there), short);
    player.walk = Some(Walk {
        from: here,
        to,
        goal: to,
        speed,
        steps: 0,
    });
    let (region, local) = in_region(to);
    let told = MovementResponse {
        unique_id,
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
