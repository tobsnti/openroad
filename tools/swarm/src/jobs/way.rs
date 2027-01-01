//! The way between the two markets of a scene with jobs.
//!
//! Idea: nobody keeps where on the way it is. Who goes somewhere asks anew each time, and the
//! answer is the end of the leg that it is on, toward the leg that its goal is nearest to. So a
//! fight, a scroll or a death may take a bot anywhere, and it goes on from there.

use packets::region::{region_id, sector, REGION_SIZE};
use serde::Deserialize;

use super::Rules;
use crate::fight::place;
use crate::matches::{apart, foot, nearest, At};

/// A region and x, y and z in it.
pub type Point = (u16, i32, i32, i32);

/// How near to a point of the way one turns to the next one.
pub const REACHED: f64 = 40.0;

/// A ferry on the way. Of two, the first stands for this side and the second for the other one.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Ferry {
    /// It goes from this point of the way to the next one, and back.
    pub from: usize,
    /// The ferrymen, by their rows in the character data.
    pub men: [u32; 2],
    /// Where they land, by the rows in the teleport data.
    pub lands: [u32; 2],
}

/// What comes next on a way.
pub enum Next {
    /// Straight to this place.
    To(At),
    /// With the ferry to the first or the second of its sides.
    Over(Ferry, usize),
}

impl Rules {
    /// The ferry that goes from this point of the way to the next one, if one does.
    pub(super) fn ferry(&self, from: usize) -> Option<Ferry> {
        self.ferry.iter().find(|ferry| ferry.from == from).copied()
    }

    /// What comes next for who is at `from` and wants to go `to` a place. It keeps `lane`
    /// beside the points of the way.
    pub(super) fn next(&self, from: At, to: At, lane: At) -> Next {
        let point = |number: usize| beside(spot(self.way[number]), lane);
        let off = |leg: usize, at: At| apart(at, foot(point(leg), point(leg + 1), at));
        let legs = || (0..self.way.len() - 1).filter(move |leg| self.ferry(*leg).is_none());
        let nearest_to = |at: At| nearest(legs(), |leg| off(*leg, at)).expect("a leg to go");
        let goal = nearest_to(to);
        let about = legs().filter(|leg| off(*leg, from) <= REACHED);
        let own = about.min_by_key(|leg| leg.abs_diff(goal));
        let own = own.unwrap_or_else(|| nearest_to(from));
        if own == goal {
            return Next::To(to);
        }
        let there = usize::from(goal > own);
        let end = point(own + there);
        let ferry = self.ferry(own + 2 * there - 1);
        match ferry.filter(|_| apart(from, end) <= REACHED) {
            Some(ferry) => Next::Over(ferry, there),
            None => Next::To(end),
        }
    }
}

/// Whether two points are in one region or in two that adjoin. The server does not answer who
/// rides farther at once.
pub fn adjoin(a: Point, b: Point) -> bool {
    let ((east, north), (to_east, to_north)) = (sector(a.0), sector(b.0));
    east.abs_diff(to_east) <= 1 && north.abs_diff(to_north) <= 1
}

/// Where a point is in the game's units, across regions.
pub fn spot((region, x, y, z): Point) -> At {
    let [east, north] = place(region, x.into(), z.into());
    [east, y.into(), north]
}

/// The point at a place.
pub fn point_at([east, y, north]: At) -> Point {
    let size = f64::from(REGION_SIZE);
    let region = region_id((east / size) as u8, (north / size) as u8);
    (
        region,
        (east % size) as i32,
        y as i32,
        (north % size) as i32,
    )
}

/// The place that is `off` a place.
pub fn beside(place: At, off: At) -> At {
    [0, 1, 2].map(|i| place[i] + off[i])
}
