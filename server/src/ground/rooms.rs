//! The way through the rooms of a dungeon: from triangle to triangle of their
//! floors, by the middles of the edges between them.
//!
//! The original has such ways worked out for each pair of rooms, 70 MB in all
//! [F OpenVSRO, e404152d5]. Here one is looked for when it is needed.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use glam::{Affine3A, Vec2, Vec3, Vec3Swizzles};
use sro_formats::bms::navmesh::{BmsNavMesh, NavEdge, NO_CELL};
use sro_nav::{edges_coincide, ray_triangle_intersection, NavMeshes, SEAM_EPSILON};

use super::{Ground, View};
use crate::store::Position;
use crate::walk::{in_world, Point};

/// No way is looked for that is longer, three times as far as a monster goes after
/// a target.
const LONGEST: f32 = 1500.0;

/// A room and one of the triangles of its floor.
type Cell = (u32, u16);

/// How one comes to a cell on the shortest way that is known.
struct Reached {
    /// How far it is from the start to `at`.
    far: f32,
    /// Where one steps into it.
    at: Vec3,
    /// The cell before.
    from: Cell,
}

impl Ground {
    /// Where to go first to get from `from` through the rooms of a dungeon to `to`:
    /// the last place on the shortest way that one gets to straight ahead. `None`
    /// if there is no way.
    pub(crate) fn through_rooms(&self, from: Position, to: Point) -> Option<Point> {
        let view = View::from(self, from.region);
        view.dungeon?;
        let way = view.way(view.point(in_world(from)), view.point(to))?;
        let mut places = way.into_iter().map(|place| view.world(place));
        places.find(|place| self.way(from, *place).is_ok())
    }
}

impl View<'_> {
    /// The shortest way from `start` to `goal`, from its end on: `goal`, and where
    /// it steps from cell to cell.
    fn way(&self, start: Vec3, goal: Vec3) -> Option<Vec<Vec3>> {
        let (first, last) = (self.cell(start)?, self.cell(goal)?);
        let whole = |far: f32, at: Vec3| (far + at.distance(goal)) as u32;
        let begins = Reached {
            far: 0.0,
            at: start,
            from: first,
        };
        let mut open = BinaryHeap::from([(Reverse(whole(0.0, start)), first)]);
        let mut reached = HashMap::from([(first, begins)]);
        while let Some((Reverse(length), cell)) = open.pop() {
            if cell == last {
                break;
            }
            let Reached { far, at, .. } = reached[&cell];
            if whole(far, at) < length {
                continue;
            }
            for (next, door) in self.next_to(cell) {
                let far = far + at.distance(door);
                let shorter = reached.get(&next).is_none_or(|known| far < known.far);
                if shorter && far + door.distance(goal) <= LONGEST {
                    let step = Reached {
                        far,
                        at: door,
                        from: cell,
                    };
                    reached.insert(next, step);
                    open.push((Reverse(whole(far, door)), next));
                }
            }
        }
        let mut cell = last;
        let mut way = vec![goal];
        while cell != first {
            let step = reached.get(&cell)?;
            way.push(step.at);
            cell = step.from;
        }
        Some(way)
    }

    /// The cell above or below `at` that is nearest.
    fn cell(&self, at: Vec3) -> Option<Cell> {
        const ABOVE: f32 = 1000.0;
        let cells = self.objects(at.xz(), at.xz()).flat_map(|room| {
            let (transform, mesh) = self.room(room);
            let above = transform.inverse().transform_point3(at) + Vec3::Y * ABOVE;
            let cells = (0..).zip(&mesh.cells);
            cells.filter_map(move |(cell, corners)| {
                let (a, b, c) = mesh.cell_triangle(corners);
                let down = ray_triangle_intersection(above, Vec3::NEG_Y, a, b, c)?;
                Some(((down - ABOVE).abs(), (room, cell)))
            })
        });
        let nearest = cells.min_by(|a, b| a.0.total_cmp(&b.0));
        nearest.map(|(_, cell)| cell)
    }

    /// The cells one can step to from `cell`, each with the middle of the edge
    /// between them.
    fn next_to(&self, (room, cell): Cell) -> Vec<(Cell, Vec3)> {
        let (transform, mesh) = self.room(room);
        let (a, b, c) = mesh.cell_triangle(&mesh.cells[usize::from(cell)]);
        let (a, b, c) = (a.xz(), b.xz(), c.xz());
        let (mut seen, mut next) = (Vec::new(), Vec::new());
        for (edge, is_outline) in mesh.edges_near(a.min(b).min(c), a.max(b).max(c)) {
            let sides = [edge.src_cell, edge.dst_cell];
            let corners = (edge.src_vertex, edge.dst_vertex);
            // As in `sro_nav`, each block bit shuts one direction, and nobody steps off
            // the outline where it is an underpass.
            let shut = cell == edge.src_cell && edge.flag.is_blocked_src_to_dst()
                || cell == edge.dst_cell && edge.flag.is_blocked_dst_to_src()
                || is_outline && edge.flag.is_underpass();
            if shut || !sides.contains(&cell) || seen.contains(&corners) {
                continue;
            }
            seen.push(corners);
            let ends = ends(&transform, mesh, edge);
            let door = ends.0.midpoint(ends.1);
            if is_outline {
                let behind = self.behind(room, ends).into_iter();
                next.extend(behind.map(|cell| (cell, door)));
            } else {
                next.extend(sides.map(|side| ((room, side), door)));
            }
        }
        next
    }

    /// The cells of other rooms that meet the outline of `room` at `edge`.
    fn behind(&self, room: u32, edge: (Vec3, Vec3)) -> Vec<Cell> {
        let pad = Vec2::splat(SEAM_EPSILON);
        let (a, b) = (edge.0.xz(), edge.1.xz());
        let others = self.objects(a.min(b) - pad, a.max(b) + pad);
        let mut cells = Vec::new();
        for other in others.filter(|other| *other != room) {
            let (transform, mesh) = self.room(other);
            let there = transform.inverse();
            let a = there.transform_point3(edge.0).xz();
            let b = there.transform_point3(edge.1).xz();
            for (its, is_outline) in mesh.edges_near(a.min(b) - pad, a.max(b) + pad) {
                let open = is_outline && !its.flag.is_blocked();
                if open && edges_coincide(ends(&transform, mesh, its), edge) {
                    let sides = [its.src_cell, its.dst_cell].into_iter();
                    let inside = sides.filter(|side| *side != NO_CELL);
                    cells.extend(inside.map(|side| (other, side)));
                }
            }
        }
        cells
    }

    fn room(&self, room: u32) -> (Affine3A, &BmsNavMesh) {
        let (transform, mut mesh) = self.object(room).expect("a room is there");
        (transform, mesh.next().expect("it has one mesh"))
    }
}

/// Where the ends of `edge` of `mesh` are in the dungeon.
fn ends(transform: &Affine3A, mesh: &BmsNavMesh, edge: &NavEdge) -> (Vec3, Vec3) {
    let end = |corner: u16| {
        let corner = &mesh.vertices[usize::from(corner)];
        transform.transform_point3(corner.position)
    };
    (end(edge.src_vertex), end(edge.dst_vertex))
}

#[cfg(test)]
mod tests {
    use packets::region::is_dungeon;

    use super::super::tests::dungeons;
    use super::*;
    use crate::walk::{in_region, span};

    fn inside(x: f32, z: f32) -> Position {
        Position::at(0x8001, x, 0.0, z)
    }

    /// Three rooms of 40 by 40 units around a corner, and one apart from them.
    fn rooms() -> Ground {
        let places = [(0.0, 0.0), (40.0, 0.0), (40.0, 40.0), (200.0, 0.0)];
        let rooms = places.into_iter();
        rooms.fold(Ground::default(), |ground, (x, z)| {
            ground.with_floor(inside(x, z), 0.0, 8)
        })
    }

    /// How often one who follows the ways turns between `at` and `goal`.
    fn turns(ground: &Ground, mut at: Position, goal: Point) -> usize {
        let mut turns = 0;
        loop {
            let next = ground.through_rooms(at, goal).expect("there is a way");
            let height = ground.way(at, next);
            if next == goal {
                return turns;
            }
            let (region, place) = in_region(next);
            at = Position {
                region,
                x: place.x,
                y: height.expect("it is straight ahead"),
                z: place.z,
                ..at
            };
            turns += 1;
            assert!(turns < 10, "{at:?} {goal:?}");
        }
    }

    /// The way from the first room to the third leads by the second. There is none
    /// to the one apart, or to where no room is.
    #[test]
    fn a_way_leads_around_a_corner() {
        let ground = rooms();
        let start = inside(-15.0, 10.0);
        let goal = in_world(inside(30.0, 55.0));
        assert!((1..4).contains(&turns(&ground, start, goal)));
        for (x, z) in [(200.0, 0.0), (100.0, 0.0)] {
            assert_eq!(ground.through_rooms(start, in_world(inside(x, z))), None);
        }
    }

    /// Where a wall is between two nests and a way around it, one gets there.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, SRO_PK2_PATH, the folder of the user's Data.pk2, and its key"]
    fn a_monster_gets_from_nest_to_nest() {
        let (refdata, ground) = dungeons();
        let nests = refdata.nests.iter().map(|nest| nest.position);
        let nests = nests.filter(|nest| is_dungeon(nest.region));
        let nests: Vec<_> = nests.map(|nest| ground.nearest(nest)).collect();
        let mut ways = 0;
        for start in &nests {
            for goal in nests.iter().filter(|goal| goal.region == start.region) {
                let goal = in_world(*goal);
                let near = span(in_world(*start), goal) <= LONGEST / 3.0;
                if near && ground.way(*start, goal).is_err() {
                    let way = ground.through_rooms(*start, goal);
                    ways += way.map_or(0, |_| turns(&ground, *start, goal));
                }
            }
        }
        assert!(ways > 100, "{ways}");
    }
}
