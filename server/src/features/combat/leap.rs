//! A leap (`'tele'`): who casts it is at once at the place on the ground that its client asks
//! for, or as far on the way there as the skill reaches. The first wall on the way ends it
//! [F OpenVSRO, e404152d5].

use packets::agent::ingame::HitPosition;

use super::attack::{FROZEN, NO_TARGET};
use crate::features::buff::api as buff;
use crate::refdata::AttackSkill;
use crate::store::Position;
use crate::walk::{apart, in_world, span};
use crate::world::World;

/// Why `uid` may not leap with `skill`, if it is a leap and it may not: `place` is missing,
/// or it holds a wall [F OpenVSRO, e404152d5].
pub(super) fn refusal(
    world: &World,
    uid: u32,
    skill: &AttackSkill,
    place: Option<HitPosition>,
) -> Option<u16> {
    skill.leaps?;
    let nowhere = place.is_none().then_some(NO_TARGET);
    nowhere.or_else(|| buff::wall(world, uid).map(|_| FROZEN))
}

/// Where `uid` comes to that casts `skill` at `place`, if it is a leap.
pub(super) fn end(
    world: &World,
    uid: u32,
    skill: &AttackSkill,
    place: Option<HitPosition>,
) -> Option<Position> {
    let (far, place) = skill.leaps.zip(place)?;
    let ground = &world.refdata().ground;
    let player = world.player(uid)?;
    let here = ground.place(player.walk, player.character.position);
    let there = Position {
        region: place.region,
        x: place.x as f32,
        y: place.y as f32,
        z: place.z as f32,
        heading: here.heading,
    };
    let (from, to) = (in_world(here), in_world(there));
    let angle = (to.z - from.z).atan2(to.x - from.x);
    let share = (far / apart(from, to)).min(1.0);
    let end = ground.beside(here, angle, span(from, to) * share);
    Some(end.unwrap_or_else(|before_wall| before_wall))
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
