//! A leap brings who casts it to another place at once ([`LeapKind`]), be it that its client
//! asks for a place on the ground or that it charges at its target; or as far on the way there
//! as the skill reaches. The first wall on the way ends it [F OpenVSRO, e404152d5].

use packets::agent::ingame::{ActionKind, HitPosition};

use super::attack::{FROZEN, NO_TARGET};
use super::target;
use crate::features::buff::api as buff;
use crate::refdata::{AttackSkill, Leap, LeapKind};
use crate::store::Position;
use crate::walk::{apart, in_world, span};
use crate::world::World;

/// Why `uid` may not leap to `place`, or charge at `target`: there is none, it may not attack
/// it, it holds a wall, or a root holds it, from which only a teleport gets it away. To a place
/// it may leap in a town [F OpenVSRO, e404152d5].
pub(super) fn refusal(
    world: &World,
    uid: u32,
    leap: Leap,
    target: Option<u32>,
    place: Option<HitPosition>,
) -> Option<u16> {
    let barred = match leap.kind {
        LeapKind::Charge => target::barred(world, uid, target),
        LeapKind::Run | LeapKind::Teleport => place.is_none().then_some(NO_TARGET),
    };
    let rooted = world.rooted(uid) && leap.kind != LeapKind::Teleport;
    let held = rooted || buff::wall(world, uid).is_some();
    barred.or(held.then_some(FROZEN))
}

/// Where `uid` comes to that casts `skill` on `target` or at `place`, if it is a leap. A charge
/// ends where the bodies of both meet, but one from further off than it reaches goes all it can
/// [F OpenVSRO, e404152d5].
pub(super) fn end(
    world: &World,
    uid: u32,
    skill: &AttackSkill,
    target: Option<u32>,
    place: Option<HitPosition>,
) -> Option<Position> {
    let Leap { far, kind } = skill.leaps?;
    let ground = &world.refdata().ground;
    let player = world.player(uid)?;
    let here = ground.place(player.walk, player.character.position);
    let (there, bodies) = match kind {
        LeapKind::Charge => target::aim(world, uid, target?, Some(skill.cast.skill))?,
        LeapKind::Run | LeapKind::Teleport => {
            let HitPosition { region, x, y, z } = place?;
            let (x, y, z) = (x as f32, y as f32, z as f32);
            let there = Position {
                region,
                x,
                y,
                z,
                ..here
            };
            (there, 0.0)
        }
    };
    let (from, to) = (in_world(here), in_world(there));
    let angle = (to.z - from.z).atan2(to.x - from.x);
    let away = apart(from, to);
    let goes = if away > far { far } else { away - bodies };
    let share = goes / away.max(f32::EPSILON);
    let end = ground.beside(here, angle, span(from, to) * share);
    Some(end.unwrap_or_else(|before_wall| before_wall))
}

/// What is told of a `leap` that ends at `to` and did `before` where it began.
pub(super) fn kind(leap: Leap, to: Position, before: &ActionKind) -> ActionKind {
    ActionKind::Leap {
        to: told(to),
        runs: leap.kind != LeapKind::Teleport,
        damage: before.damage().cloned(),
    }
}

/// `place` in whole units, as it is told.
pub(super) fn told(place: Position) -> HitPosition {
    HitPosition {
        region: place.region,
        x: place.x as i32,
        y: place.y as i32,
        z: place.z as i32,
    }
}
