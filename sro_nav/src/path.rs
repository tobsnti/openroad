//! The way around what stands in between.
//!
//! The land has no triangles to go by, only edges and closed cells, and the objects on it have
//! meshes of their own. So the search asks nothing but [`Walk::step`], which knows them all: it
//! is an A* over places [`PITCH`] apart, and a way it finds can be walked by the same rules.
//! The grid lies along the straight line, with both ends on it.
//!
//! **Ours**: the original walks straight on until a wall stops it [F OpenVSRO, e404152d5].

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use glam::{IVec2, Vec2, Vec3, Vec3Swizzles};

use crate::{Location, NavMeshes, Step, Walk};

/// How far apart the places are, about: a tile of the land.
const PITCH: f32 = 20.0;
/// How far a leg keeps off a wall on either side. The server takes whole units and gets the
/// next leg a moment early or late, so it does not turn exactly at the corner.
const MARGIN: f32 = 4.0;
/// Two floors are at least this far apart, and no step climbs as much.
const STOREY: f32 = 50.0;
/// The most steps one search takes. It bounds how long a click on a place without a way holds
/// up the frame.
const MOST_STEPS: u32 = 4000;

/// A place that the search got to.
#[derive(Clone, Copy)]
struct Place<O> {
    at: Vec3,
    on: Location<O>,
    cell: IVec2,
    cost: f32,
    /// The number of the place before it.
    before: usize,
}

impl<M: NavMeshes> Walk<'_, M> {
    /// The corners of a short way from `from` to `to`, which is the last of them. It is the
    /// straight line if that is free or not loaded, and also if no way is found.
    pub fn path(&self, from: Vec3, on: Location<M::Object>, to: Vec3) -> Vec<Vec3> {
        let mut search = Search {
            walk: Walk(self.0),
            steps_left: MOST_STEPS,
        };
        let around = search.around(from, on, to);
        around.unwrap_or_else(|| vec![to])
    }
}

struct Search<'a, M> {
    walk: Walk<'a, M>,
    steps_left: u32,
}

impl<M: NavMeshes> Search<'_, M> {
    /// The corners of a way around, or `None` if the straight line has to do.
    fn around(&mut self, from: Vec3, on: Location<M::Object>, to: Vec3) -> Option<Vec<Vec3>> {
        let line = to.xz() - from.xz();
        if line.length() < PITCH / 2.0 {
            return None;
        }
        let is_level = |a: f32, b: f32| (a - b).abs() < STOREY;
        match self.leg(from, on, to.xz()) {
            Step::Blocked => {}
            // It leads past below the goal, or above.
            Step::Moved { position, .. } if !is_level(position.y, to.y) => {}
            Step::Moved { .. } | Step::Unknown => return None,
        }

        let count = (line.length() / PITCH).round().max(1.0);
        let along = line / count;
        let across = line.normalize().perp() * PITCH;
        let place = |cell: IVec2| from.xz() + along * cell.x as f32 + across * cell.y as f32;
        let goal = IVec2::new(count as i32, 0);

        let mut places = vec![Place {
            at: from,
            on,
            cell: IVec2::ZERO,
            cost: 0.0,
            before: 0,
        }];
        // The heights at which each cell was reached: floors lie above each other.
        let mut reached = HashMap::from([(IVec2::ZERO, vec![from.y])]);
        // What to try next, by the length of the whole way. The bits of positive floats are in
        // the order of the floats. A step is only taken once it is its turn.
        let mut open = BinaryHeap::new();
        let mut last = 0;
        while places[last].cell != goal || !is_level(places[last].at.y, to.y) {
            let here = places[last];
            for turn in 0..9 {
                let cell = here.cell + IVec2::new(turn % 3 - 1, turn / 3 - 1);
                let there = place(cell);
                let length = here.at.xz().distance(there) + there.distance(to.xz());
                let length = (here.cost + length).to_bits();
                open.push(Reverse((length, last, cell.to_array())));
            }
            last = loop {
                let Reverse((_, before, cell)) = open.pop()?;
                let (cell, here) = (IVec2::from_array(cell), places[before]);
                let heights = reached.entry(cell).or_default();
                if heights.iter().any(|&height| is_level(height, here.at.y)) {
                    continue;
                }
                let Some((at, on)) = self.wide_leg(here.at, here.on, place(cell)) else {
                    continue;
                };
                heights.push(at.y);
                places.push(Place {
                    at,
                    on,
                    cell,
                    cost: here.cost + here.at.distance(at),
                    before,
                });
                break places.len() - 1;
            };
        }

        let mut way = vec![places[last]];
        while last != 0 {
            last = places[last].before;
            way.push(places[last]);
        }
        way.reverse();

        // From each corner on to the farthest place that a free line leads to, about: half as
        // far each time that it does not.
        let mut corners = Vec::new();
        let mut here = 0;
        while here + 1 < way.len() {
            let mut next = way.len() - 1;
            while next > here + 1 {
                let there = way[next].at;
                let end = self.wide_leg(way[here].at, way[here].on, there.xz());
                if end.is_some_and(|(end, _)| is_level(end.y, there.y)) {
                    break;
                }
                next = here + (next - here) / 2;
            }
            corners.push(way[next].at);
            here = next;
        }
        *corners.last_mut()? = to;
        (self.steps_left > 0).then_some(corners)
    }

    /// Where a straight line to `to` ends, taken in steps short enough to notice a closed cell
    /// and the edge of an object. `Unknown` as well once there are no steps left.
    fn leg(&mut self, from: Vec3, on: Location<M::Object>, to: Vec2) -> Step<M::Object> {
        let count = (from.xz().distance(to) / PITCH).ceil().max(1.0);
        let (mut position, mut location) = (from, on);
        for step in 1..=count as u32 {
            if self.steps_left == 0 {
                return Step::Unknown;
            }
            self.steps_left -= 1;
            let next = from.xz().lerp(to, step as f32 / count);
            match self.walk.step(position, next, location) {
                Step::Moved {
                    position: at,
                    location: on,
                } => (position, location) = (at, on),
                stop => return stop,
            }
        }
        Step::Moved { position, location }
    }

    /// Like [`Self::leg`], with [`MARGIN`] on both sides.
    fn wide_leg(
        &mut self,
        from: Vec3,
        on: Location<M::Object>,
        to: Vec2,
    ) -> Option<(Vec3, Location<M::Object>)> {
        let Step::Moved { position, location } = self.leg(from, on, to) else {
            return None;
        };
        let side = (to - from.xz()).normalize_or_zero().perp() * MARGIN;
        for side in [side, -side] {
            let beside = from + Vec3::new(side.x, 0.0, side.y);
            if self.leg(beside, on, to + side) == Step::Blocked {
                return None;
            }
        }
        Some((position, location))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use glam::Affine3A;
    use sro_formats::bms::navmesh::{
        BmsNavMesh, NavCell, NavEdge, NavVertex, OutlineLookupGrid, NO_CELL,
    };
    use sro_formats::nav_mesh_edge_flag::NavMeshEdgeFlag;
    use sro_formats::nvm::REGION_SIZE;

    use super::*;
    use crate::Circle;

    /// One flat region from the origin on, and what stands in it.
    #[derive(Default)]
    struct Land {
        walls: Vec<(Vec2, Vec2)>,
        circle: Option<Circle>,
        /// Floors of 80 by 80 units, each with its middle.
        floors: Vec<(Vec3, BmsNavMesh)>,
        steps: Cell<u32>,
    }

    /// The region counts x the other way.
    fn local(x: f32, z: f32) -> Vec2 {
        Vec2::new(REGION_SIZE - x, z)
    }

    fn edge(src_vertex: u16, dst_vertex: u16, src_cell: u16, dst_cell: u16, flag: u8) -> NavEdge {
        NavEdge {
            src_vertex,
            dst_vertex,
            src_cell,
            dst_cell,
            flag: NavMeshEdgeFlag(flag),
            event_zone: None,
        }
    }

    impl NavMeshes for Land {
        type Region = Self;
        type Object = usize;

        fn regions(&self, _: Vec2, _: Vec2) -> impl Iterator<Item = (Vec3, &Self)> {
            std::iter::once((Vec3::X * REGION_SIZE, self))
        }

        fn height(_: &Self, _: Vec2) -> f32 {
            0.0
        }

        fn is_open(_: &Self, _: Vec2) -> bool {
            true
        }

        fn walls(land: &Self, _: Vec2, _: Vec2) -> impl Iterator<Item = (Vec2, Vec2)> {
            land.walls.iter().copied()
        }

        fn objects(&self, _: Vec2, _: Vec2) -> impl Iterator<Item = usize> {
            0..self.floors.len()
        }

        fn object(&self, at: usize) -> Option<(Affine3A, impl Iterator<Item = &BmsNavMesh>)> {
            let (middle, mesh) = self.floors.get(at)?;
            let transform = Affine3A::from_translation(*middle);
            Some((transform, std::iter::once(mesh)))
        }

        // Every step asks for them once.
        fn circles(&self) -> impl Iterator<Item = Circle> {
            self.steps.set(self.steps.get() + 1);
            self.circle.into_iter()
        }
    }

    impl Land {
        /// With a wall from corner to corner.
        fn with_wall(mut self, corners: &[(f32, f32)]) -> Self {
            let lines = corners.windows(2);
            let lines =
                lines.map(|ends| (local(ends[0].0, ends[0].1), local(ends[1].0, ends[1].1)));
            self.walls.extend(lines);
            self
        }

        fn with_bridge(self, x: f32, z: f32) -> Self {
            self.with_floor(x, z, edge(0, 2, 0, 1, 0))
        }

        /// A floor of two cells, the first one towards +x and -z, and the edge between them.
        fn with_floor(mut self, x: f32, z: f32, between: NavEdge) -> Self {
            let half = 40.0;
            let vertices = [(-half, -half), (half, -half), (half, half), (-half, half)];
            let vertices = vertices.map(|(x, z)| NavVertex {
                position: Vec3::new(x, 0.0, z),
                bisector_index: 0,
            });
            let cells = [[0, 1, 2], [0, 2, 3]].map(|vertices| NavCell {
                vertices,
                flag: 0,
                event_zone: None,
            });
            let mesh = BmsNavMesh {
                vertices: vertices.into(),
                cells: cells.into(),
                outline_edges: vec![
                    edge(0, 1, 0, NO_CELL, 0),
                    edge(1, 2, 0, NO_CELL, 0),
                    edge(2, 3, 1, NO_CELL, 0),
                    edge(3, 0, 1, NO_CELL, 0),
                ],
                inline_edges: vec![between],
                events: Vec::new(),
                outline_lookup: OutlineLookupGrid {
                    origin: Vec2::ZERO,
                    width: 0,
                    height: 0,
                    cells: Vec::new(),
                },
                bounds: (Vec3::new(-half, 0.0, -half), Vec3::new(half, 0.0, half)),
                index: None,
            };
            self.floors.push((Vec3::new(x, 0.0, z), mesh));
            self
        }

        /// The way from (400, 500) to (600, 500).
        fn path(&self) -> Vec<Vec3> {
            let path = Walk(self).path(FROM, Location::Terrain, TO);
            assert!(self.steps.get() <= MOST_STEPS);
            path
        }

        /// How long the way is, walked as the game does: in short steps, from one corner in
        /// whole units to the next.
        fn walked(&self) -> f32 {
            let (mut at, mut on, mut length) = (FROM, Location::Terrain, 0.0);
            for corner in self.path() {
                let (start, corner) = (at.xz(), corner.xz().round());
                let way = start.distance(corner);
                for step in 1..=way.ceil() as u32 {
                    let next = start.lerp(corner, step as f32 / way.ceil());
                    let Step::Moved { position, location } = Walk(self).step(at, next, on) else {
                        panic!("stopped at {at} on the way to {corner}");
                    };
                    (at, on) = (position, location);
                }
                length += way;
            }
            assert_eq!(at, TO);
            length
        }
    }

    const FROM: Vec3 = Vec3::new(400.0, 0.0, 500.0);
    const TO: Vec3 = Vec3::new(600.0, 0.0, 500.0);

    #[test]
    fn a_free_way_is_straight() {
        assert_eq!(Land::default().path(), [TO]);
        let beside = Land::default().with_wall(&[(500.0, 510.0), (500.0, 900.0)]);
        assert_eq!(beside.path(), [TO]);
    }

    /// The shortest ways are 219 and 290 long, and out of the pocket 412. No step of 20 ends
    /// on a wall itself: who stands there is on neither side of it.
    #[test]
    fn a_way_leads_around_a_wall() {
        let end = Land::default().with_wall(&[(505.0, 455.0), (505.0, 900.0)]);
        let middle = Land::default().with_wall(&[(505.0, 395.0), (505.0, 605.0)]);
        let pocket = [
            (350.0, 395.0),
            (505.0, 395.0),
            (505.0, 605.0),
            (350.0, 605.0),
        ];
        let pocket = Land::default().with_wall(&pocket);
        for (land, shortest) in [(end, 219.0), (middle, 290.0), (pocket, 412.0)] {
            let length = land.walked();
            assert!((shortest..shortest * 1.2).contains(&length), "{length}");
        }
    }

    #[test]
    fn a_way_leads_around_a_stone() {
        let circle = Circle {
            center: Vec2::new(500.0, 500.0),
            y: 0.0,
            radius: 30.0,
        };
        let land = Land {
            circle: Some(circle),
            ..Land::default()
        };
        assert!(land.walked() < 240.0);
    }

    #[test]
    fn a_way_leads_over_the_bridge() {
        let river = || Land::default().with_wall(&[(500.0, -50.0), (500.0, 2000.0)]);
        assert!(river().with_bridge(500.0, 700.0).walked() < 480.0);
        assert_eq!(river().path(), [TO], "and straight on without one");
    }

    /// As around the start places of the arenas, each of which stands there in copies.
    #[test]
    fn a_block_bit_shuts_one_direction() {
        let (first, second) = (Vec3::new(520.0, 0.0, 480.0), Vec3::new(480.0, 0.0, 520.0));
        for (src, dst) in [(0, 2), (2, 0)] {
            for (flag, from, to) in [(1, first, second), (2, second, first)] {
                let floor = |land: Land| land.with_floor(500.0, 500.0, edge(src, dst, 0, 1, flag));
                let land = floor(floor(Land::default()));
                let step = |from: Vec3, to: Vec3| {
                    Walk(&land).step(from, to.xz(), Location::OnObject { object: 0 })
                };
                assert!(matches!(step(from, to), Step::Moved { .. }));
                assert!(matches!(step(to, from), Step::Blocked));
            }
        }
    }

    #[test]
    fn a_way_leads_over_an_edge_only_where_it_is_open() {
        let river = |flag| {
            let land = Land::default().with_wall(&[(500.0, -50.0), (500.0, 2000.0)]);
            land.with_floor(500.0, 700.0, edge(0, 2, 0, 1, flag))
        };
        assert!(river(2).walked() < 480.0);
        assert_eq!(river(1).path(), [TO]);
    }

    #[test]
    fn without_a_way_it_is_the_straight_line() {
        let corners = [
            (550.0, 450.0),
            (650.0, 450.0),
            (650.0, 550.0),
            (550.0, 550.0),
            (550.0, 450.0),
        ];
        let land = Land::default().with_wall(&corners);
        assert_eq!(land.path(), [TO]);
    }

    /// Where nothing is loaded, the game goes on as if the way were free.
    #[test]
    fn a_way_into_the_unknown_is_straight() {
        let beyond = Vec3::new(400.0, 0.0, -300.0);
        let path = Walk(&Land::default()).path(FROM, Location::Terrain, beyond);
        assert_eq!(path, [beyond]);
    }
}
