//! The walks of characters and monsters. A walk may cross into other regions,
//! so it runs in world coordinates (`packets::region`). A dungeon has none: its
//! coordinates are its own, outside the region grid.

use std::f32::consts::TAU;

use packets::region::{region_id, sector, REGION_SIZE};

use crate::store::Position;
use crate::tick::STEPS_PER_SECOND;

/// A walk in world coordinates, its speed in world units per second, and the
/// steps it has taken so far.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Walk {
    pub from: Point,
    /// Where it ends: at its goal, or at a wall before that.
    pub to: Point,
    /// Where it was said to go, which is what the clients are told.
    pub goal: Point,
    pub speed: f32,
    pub steps: u32,
}

/// Who has less than this between it and a wall stands at it.
pub(crate) const AT_A_WALL: f32 = 1.0;

impl Walk {
    /// Whether a wall ends it, short of its goal.
    pub(crate) fn ends_at_a_wall(&self) -> bool {
        span(self.to, self.goal) > 0.0
    }
}

/// A point in world units: in world coordinates, or in those of a region
/// ([`in_region`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// One step along `walk`, for a character or a monster: `at` moves, and the
/// walk ends at its target. The position follows from the steps the walk has
/// taken, not from adding up per-step moves, so the float error does not grow
/// with the walk. Within a millionth of a unit of the target counts as there.
/// True when a wall ends it: who sees the walker then has to be told where it
/// stands.
pub(crate) fn advance(walk: &mut Option<Walk>, at: &mut Position) -> bool {
    let Some(w) = walk else {
        return false;
    };
    w.steps += 1;
    let (from, to, at_a_wall) = (w.from, w.to, w.ends_at_a_wall());
    let (dx, dy, dz) = (to.x - from.x, to.y - from.y, to.z - from.z);
    let length = f64::from(dx).hypot(f64::from(dz));
    let covered = f64::from(w.steps) * f64::from(w.speed) / STEPS_PER_SECOND as f64;
    let ends = covered + 1e-6 >= length;
    let now = if ends {
        *walk = None;
        to
    } else {
        let share = (covered / length) as f32;
        Point {
            x: from.x + dx * share,
            y: from.y + dy * share,
            z: from.z + dz * share,
        }
    };
    let (region, local) = in_region(now);
    (at.region, at.x, at.y, at.z) = (region, local.x, local.y, local.z);
    ends && at_a_wall
}

/// A position of the overworld in world coordinates: its region's sector times
/// [`REGION_SIZE`], plus where it is in the region.
pub(crate) fn in_world(at: Position) -> Point {
    let (x, z) = sector(at.region);
    Point {
        x: f32::from(x) * REGION_SIZE + at.x,
        y: at.y,
        z: f32::from(z) * REGION_SIZE + at.z,
    }
}

/// The region a world point lies in, and the point in it.
pub(crate) fn in_region(world: Point) -> (u16, Point) {
    let (x, z) = (
        (world.x / REGION_SIZE).floor(),
        (world.z / REGION_SIZE).floor(),
    );
    let local = Point {
        x: world.x - x * REGION_SIZE,
        y: world.y,
        z: world.z - z * REGION_SIZE,
    };
    (region_id(x as u8, z as u8), local)
}

/// The distance between two positions on the ground, across regions.
pub(crate) fn distance(a: Position, b: Position) -> f32 {
    span(in_world(a), in_world(b))
}

/// The distance between two points on the ground.
pub(crate) fn span(a: Point, b: Point) -> f32 {
    (b.x - a.x).hypot(b.z - a.z)
}

/// The distance between two points, their heights counted.
pub(crate) fn apart(a: Point, b: Point) -> f32 {
    span(a, b).hypot(b.y - a.y)
}

/// The heading of a way from `from` to `to`, a full circle being 65,536: 0
/// looks along x, a quarter along z (326 of 326 halts on a way)
/// [V capture, peer vSRO].
pub(crate) fn heading(from: Point, to: Point) -> u16 {
    let turn = (to.z - from.z).atan2(to.x - from.x) / TAU;
    (turn.rem_euclid(1.0) * 65_536.0) as u16
}

/// Where a straight way from `here` ends `short` units before `there`; `here` if
/// both are one place.
pub(crate) fn short_of(here: Point, there: Point, short: f32) -> Point {
    let (dx, dz) = (there.x - here.x, there.z - here.z);
    let way = dx.hypot(dz);
    let share = if way > 0.0 { 1.0 - short / way } else { 0.0 };
    Point {
        x: here.x + dx * share,
        y: there.y,
        z: here.z + dz * share,
    }
}
