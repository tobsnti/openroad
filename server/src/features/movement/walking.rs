//! Walking: a client asks to go somewhere (0x7021), and the world moves its
//! character there, a step at a time, at the speed of its gait ([`pace`]). It
//! goes straight, and a wall in the way stops it. Every client that sees it is
//! told so then (0xB023), its own too (2,796 halts) [V capture, peer vSRO].
//!
//! An accepted request gets exactly one 0xB021, to the client and to every
//! client the character is shown to; a refused one gets none: the
//! original server builds 0xB021 only at the end of its success path
//! [V original server]. The answer carries no start position; the captured
//! vSRO server leaves it out in a quarter of its frames (1,543 of 6,180)
//! [V capture, peer vSRO], and the client walks from where it is.
//!
//! A client may also name a direction instead of a place. Its character goes on
//! that way until something else is asked of it or a wall stops it, in legs of
//! which nobody is told ([`go_on`]). The vSRO server led one so for 59 s,
//! 2,958 units in a straight line [V capture, peer vSRO].
//!
//! In a dungeon it is the same, but a walk leads nowhere outside it.
//!
//! It also turns on the spot (0x7024), as its client reports.
//!
//! Who rides does neither by itself: the mount walks and turns ([`go`],
//! [`face`]), and every frame about it names the mount ([`World::mover`]).

use packets::agent::ingame::{
    EntitySpeedUpdate, MovementAngleRequest, MovementAngleResponse, MovementSource,
    MovementStopRequest, BODY_STATE_BERSERK,
};
use packets::agent::prelude::{MovementRequest, MovementResponse};
use packets::region::{is_dungeon, sector, REGION_SIZE};
use packets::Packet;

use super::motion::pace;
use crate::boosts::Value;
use crate::registrar::{Disguise, Phases, Registrar};
use crate::store::Position;
use crate::tick::Stage;
use crate::walk::{ahead, heading, in_region, in_world, short_of, span, Point, Walk, AT_A_WALL};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(request, Phases::GAME);
    r.handle(stop, Phases::GAME);
    r.handle(turn, Phases::GAME);
    r.timer(Stage::Movement, lead_on);
}

/// A place at most so far from where a character is bound for already is the
/// same to it: it gets no answer and goes on as it goes [F OpenVSRO, e404152d5]
/// (157 requests) [V capture, peer vSRO].
const SAME_GOAL: f32 = 5.0;

/// How long a leg of a way in a direction is.
const LEG: f32 = REGION_SIZE;

/// 0x7021. In the saddle the vSRO server left it unanswered, 2 of 2
/// [V capture, peer vSRO].
fn request(world: &mut World, session: SessionId, request: MovementRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    if !world.rides(uid) {
        go(world, uid, request);
    }
    Ok(())
}

/// The character `uid`, or the mount under it, goes where its client asks. It
/// gets no answer for a place more than one region away (61 of 61). One outside
/// the region it is said to be in lies in another one (11 of 11)
/// [V capture, peer vSRO]. Nor does one that is rooted [F OpenVSRO, e404152d5].
pub(crate) fn go(world: &mut World, uid: u32, request: MovementRequest) {
    if world.rooted(world.mover(uid)) {
        return;
    }
    let player = world
        .player(uid)
        .expect("a character in the game has a player");
    let (here, walk) = (player.character.position.region, player.walk);
    match request {
        MovementRequest::ToLocation { region, x, y, z } => {
            let goal = in_world(Position::at(region, x as f32, y as f32, z as f32));
            let near = in_reach(here, in_region(goal).0);
            let walk = walk.filter(|walk| !walk.onward);
            let goes_there = walk.is_some_and(|walk| span(walk.goal, goal) <= SAME_GOAL);
            if near && !goes_there {
                let walk = way(world, uid, goal);
                set_out(world, uid, walk);
                world.stir(uid);
            }
        }
        MovementRequest::ToAngle { angle } => {
            let player = world.player_mut(uid).expect("found above");
            player.character.position.heading = angle;
            let Some(here) = go_on(world, uid) else {
                return;
            };
            let Position {
                region, x, y, z, ..
            } = here;
            let told = MovementResponse {
                unique_id: world.mover(uid),
                angle,
                moving: true,
                source: Some(MovementSource { region, x, y, z }),
                ..Default::default()
            };
            let observers = world.observers(uid);
            world.broadcast(&observers, Packet::MovementResponse(told));
            world.stir(uid);
        }
    }
}

/// The character `uid`, or the mount under it, sets out on a leg in the direction
/// it looks. The place it does so from, or `None` if it stops there, as the land
/// or the dungeon ends.
fn go_on(world: &mut World, uid: u32) -> Option<Position> {
    let here = place(world, uid);
    let goal = ahead(in_world(here), here.heading, LEG);
    if !in_reach(here.region, in_region(goal).0) {
        halt(world, uid);
        return None;
    }
    let walk = Walk {
        onward: true,
        ..way(world, uid, goal)
    };
    let player = world.player_mut(uid).expect("who goes on is a player");
    player.walk = Some(walk);
    Some(here)
}

/// Who goes in a direction gets its next leg when half of one is left, unless a
/// wall ends it.
fn lead_on(world: &mut World) {
    let players = world.players().filter(|(_, player)| {
        let walk = player
            .walk
            .filter(|walk| walk.onward && !walk.ends_at_a_wall());
        let at = in_world(player.character.position);
        walk.is_some_and(|walk| span(at, walk.to) < LEG / 2.0)
    });
    let led: Vec<u32> = players.map(|(uid, _)| uid).collect();
    for uid in led {
        go_on(world, uid);
    }
}

/// Where the character `uid` is on the ground, also on its way.
fn place(world: &World, uid: u32) -> Position {
    let player = world.player(uid).expect("who gets about is a player");
    let ground = &world.refdata().ground;
    ground.place(player.walk, player.character.position)
}

/// The straight way of the character `uid`, or of the mount under it, to `goal`
/// or to the first wall before it.
fn way(world: &World, uid: u32, goal: Point) -> Walk {
    let here = place(world, uid);
    let to = match world.refdata().ground.way(here, goal) {
        Ok(height) => Point { y: height, ..goal },
        Err(stop) => stop,
    };
    Walk {
        from: in_world(here),
        to,
        goal,
        speed: pace(world, uid),
        steps: 0,
        onward: false,
    }
}

/// Whether a character in region `from` can set out for region `to`: for its own
/// or one of the eight around it, but not into a dungeon or out of it.
pub(crate) fn in_reach(from: u16, to: u16) -> bool {
    if is_dungeon(from) || is_dungeon(to) {
        return from == to;
    }
    let ((x, z), (to_x, to_z)) = (sector(from), sector(to));
    x.abs_diff(to_x) <= 1 && z.abs_diff(to_z) <= 1
}

/// The character `uid`, or the mount under it, sets out on `walk`, and whoever
/// sees it is told its goal (0xB021), though a wall may end the walk before: the
/// vSRO server named the place that was asked for in 3,254 of 3,290 answers
/// [V capture, peer vSRO].
fn set_out(world: &mut World, uid: u32, walk: Walk) {
    let player = world.player_mut(uid).expect("who sets out is a player");
    player.character.position.heading = heading(walk.from, walk.goal);
    player.walk = Some(walk);
    let (region, local) = in_region(walk.goal);
    let told = MovementResponse {
        unique_id: world.mover(uid),
        has_destination: true,
        region,
        x: local.x.round() as i32,
        y: local.y.round() as i32,
        z: local.z.round() as i32,
        ..Default::default()
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::MovementResponse(told));
}

/// 0x7023: the character stands if it goes in a direction. On its way to a place
/// it goes on [F OpenVSRO, e404152d5].
fn stop(world: &mut World, session: SessionId, _: MovementStopRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let walk = world.player(uid).and_then(|player| player.walk);
    if walk.is_some_and(|walk| walk.onward) {
        halt(world, uid);
    }
    Ok(())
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
/// it walks to a place [F OpenVSRO, e404152d5] or in a direction (52 times in
/// 16 s) [V capture, peer vSRO].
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
    let here = place(world, uid);
    let player = world.player_mut(uid).expect("who stands is a player");
    player.character.position = here;
    if player.walk.take().is_some() {
        world.tell_stop(uid);
    }
}

/// The character `uid` goes at the speeds of its model, in berserk at twice
/// those [F OpenVSRO, e404152d5], and in the saddle at those of its mount
/// [F OpenVSRO, 3fd41c714], with what boosts or slows the one that walks on top.
/// As a monster it goes at that one's, whatever is on it [F OpenVSRO, e404152d5].
/// Whoever sees it is told them (0x30D0). For whatever changes them, or its gait.
/// A walk goes on at the new speed from where it is.
pub(crate) fn update_speeds(world: &mut World, uid: u32) {
    let player = world.player(uid).expect("who has speeds is a player");
    // One that does not move lends its looks alone, or nobody could leave the spot (ADR 0009).
    let goes_as = match world.disguise(uid) {
        Some(Disguise::Monster(model)) => world.refdata().monster(model),
        _ => None,
    };
    let goes_as = goes_as.filter(|monster| monster.run_speed > 0.0);
    let speeds = match (world.mount(uid), goes_as) {
        (Some(mount), _) => {
            let model = world.refdata().mount(mount.ref_id);
            let model = model.expect("what is ridden has a mount's model");
            [model.walk_speed, model.run_speed]
        }
        (None, Some(monster)) => [monster.walk_speed, monster.run_speed],
        (None, None) => {
            let model = world.refdata().character(player.character.ref_id);
            let model = model.expect("the join found it");
            let factor = match world.body_state(uid) {
                BODY_STATE_BERSERK => 2.0,
                _ => 1.0,
            };
            [model.walk_speed * factor, model.run_speed * factor]
        }
    };
    let mover = world.mover(uid);
    let boosts = world.boosts(mover);
    let [walk_speed, run_speed] = match goes_as {
        Some(_) => speeds,
        None => speeds.map(|speed| boosts.on(Value::Speed, speed)),
    };
    let speeds = EntitySpeedUpdate {
        unique_id: mover,
        walk_speed,
        run_speed,
    };
    let player = world.player_mut(uid).expect("checked above");
    (player.walk_speed, player.run_speed) = (speeds.walk_speed, speeds.run_speed);
    let (speed, here) = (pace(world, uid), place(world, uid));
    let player = world.player_mut(uid).expect("checked above");
    if let Some(walk) = player.walk.as_mut().filter(|w| w.speed != speed) {
        walk.from = in_world(here);
        walk.speed = speed;
        walk.steps = 0;
    }
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::EntitySpeedUpdate(speeds));
}

/// Walks character `uid` straight toward `there` until it is `short` units
/// from it; the clients that know it are told where, as for a requested walk.
/// At a wall it stands until there is a way. The vSRO server tried again about
/// every 100 ms and told each try, a way and a halt [V capture, peer vSRO];
/// this one says nothing until the character moves. One that is rooted stands.
pub(crate) fn approach(world: &mut World, uid: u32, there: Position, short: f32) {
    let here = in_world(place(world, uid));
    let walk = way(world, uid, short_of(here, in_world(there), short));
    let stuck = walk.ends_at_a_wall() && span(walk.from, walk.to) < AT_A_WALL;
    if stuck || world.rooted(world.mover(uid)) {
        halt(world, uid);
    } else {
        set_out(world, uid, walk);
    }
}
