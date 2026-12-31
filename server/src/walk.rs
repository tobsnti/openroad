//! The walks of characters and monsters. A walk may cross into other regions,
//! so it runs in world coordinates (`packets::region`). A dungeon has
//! coordinates of its own, outside the region grid: here it lies beyond the
//! land ([`corner`]).

use std::f32::consts::TAU;

use packets::region::{is_dungeon, region_id, sector, REGION_SIZE};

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
    /// Whether it leads on beyond its goal in the same direction. The clients are
    /// told that one then, and no goal.
    pub onward: bool,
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

/// The rows of sectors that the land has.
pub(crate) const LAND: i32 = 128;

/// Beyond the land each dungeon has a square of so many sectors a side, eight
/// squares to a row. Its places are within 21,000 units of its middle.
const SQUARE: i32 = 32;

/// The sector from whose corner the places in `region` count. For a dungeon it
/// is the middle one of its square.
pub(crate) fn corner(region: u16) -> (i32, i32) {
    if !is_dungeon(region) {
        let (x, z) = sector(region);
        return (x.into(), z.into());
    }
    let dungeon = i32::from(region & 0x7FFF);
    let middle = |square: i32| square * SQUARE + SQUARE / 2;
    (middle(dungeon % 8), LAND + middle(dungeon / 8))
}

/// A position in world coordinates: the [`corner`] of its region times
/// [`REGION_SIZE`], plus where it is in the region.
pub(crate) fn in_world(at: Position) -> Point {
    let (x, z) = corner(at.region);
    Point {
        x: x as f32 * REGION_SIZE + at.x,
        y: at.y,
        z: z as f32 * REGION_SIZE + at.z,
    }
}

/// The region a world point lies in, and the point in it.
pub(crate) fn in_region(world: Point) -> (u16, Point) {
    let sector = |v: f32| (v / REGION_SIZE).floor();
    let (x, z) = (sector(world.x), sector(world.z));
    let beyond = z as i32 - LAND;
    let region = if beyond < 0 {
        region_id(x as u8, z as u8)
    } else {
        0x8000 | (beyond / SQUARE * 8 + (x as i32).div_euclid(SQUARE)) as u16
    };
    let (x, z) = corner(region);
    let local = Point {
        x: world.x - x as f32 * REGION_SIZE,
        y: world.y,
        z: world.z - z as f32 * REGION_SIZE,
    };
    (region, local)
}

/// The distance between two positions on the ground, across regions. Between two
/// layers there is no way however long, so whatever has a reach stays in its own.
pub(crate) fn distance(a: Position, b: Position) -> f32 {
    if a.layer != b.layer {
        return f32::INFINITY;
    }
    span(in_world(a), in_world(b))
}

/// The [`distance`] between two positions, their heights counted.
pub(crate) fn air_distance(a: Position, b: Position) -> f32 {
    distance(a, b).hypot(b.y - a.y)
}

/// Two heights this far apart are on two floors: in a dungeon the one lies at least
/// 110 units above the other.
const FLOOR: f32 = 100.0;

/// Whether two positions are on one floor, as all of the land of a layer is. Nobody sees,
/// hits or takes what is on another. The original goes further, it looks only around the
/// room that one is in and those next to it [F OpenVSRO, e404152d5].
pub(crate) fn on_one_floor(a: Position, b: Position) -> bool {
    a.layer == b.layer && (!is_dungeon(a.region) || (a.y - b.y).abs() < FLOOR)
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

/// The direction `angle` ([`heading`]) in radians, half a circle to either side of x at most.
pub(crate) fn radians(angle: u16) -> f32 {
    f32::from(angle as i16) / 65_536.0 * TAU
}

/// The place `distance` units from `here` in the direction `angle` ([`heading`]).
pub(crate) fn ahead(here: Point, angle: u16, distance: f32) -> Point {
    let turn = radians(angle);
    Point {
        x: here.x + distance * turn.cos(),
        z: here.z + distance * turn.sin(),
        ..here
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer::Layer;

    fn at(region: u16, x: f32, z: f32) -> Position {
        Position::at(region, x, 7.0, z)
    }

    /// A place in the world is one of its region again, also in the first and
    /// the last dungeon there is room for, and none is so far out that an `f32`
    /// has coarser steps than on the land.
    #[test]
    fn a_dungeon_lies_beyond_the_land() {
        for (region, x, z) in [
            (25000, 1919.5, 0.5),
            (0x8001, -20_000.5, 20_000.25),
            (0x8001, 0.0, 0.0),
            (0x801F, 30_000.0, 30_000.0),
        ] {
            let world = in_world(at(region, x, z));
            assert!(world.x.max(world.z) < 491_520.0, "{world:?}");
            assert_eq!(in_region(world), (region, Point { x, y: 7.0, z }));
        }
        let (land, dungeon) = (at(1, 0.0, 0.0), at(0x8001, 0.0, 0.0));
        assert!(distance(land, dungeon) > 128.0 * REGION_SIZE);
    }

    /// Two layers are infinitely far apart, wherever in them one is.
    #[test]
    fn two_layers_are_nowhere_near_each_other() {
        let here = at(25000, 10.0, 10.0);
        let copy = here.in_layer(Layer::copy(63, 1));
        assert_eq!(distance(copy, copy), 0.0);
        assert!(on_one_floor(copy, copy));
        for other in [here, copy.in_layer(Layer::copy(63, 2))] {
            assert_eq!(distance(copy, other), f32::INFINITY);
            assert_eq!(air_distance(copy, other), f32::INFINITY);
            assert!(!on_one_floor(copy, other));
        }
    }

    /// A place outside its square is not one of the dungeon.
    #[test]
    fn a_dungeon_ends_at_its_square() {
        let side = SQUARE as f32 / 2.0 * REGION_SIZE;
        for dungeon in [0x8007, 0x8009, 0x8010] {
            for (x, z) in [(side, 0.0), (-side - 1.0, 0.0), (0.0, side)] {
                assert_ne!(in_region(in_world(at(dungeon, x, z))).0, dungeon);
            }
        }
    }
}
