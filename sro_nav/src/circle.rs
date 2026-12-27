//! Obstacles that have no mesh, only a circle.

use glam::{Vec2, Vec3, Vec3Swizzles};

use crate::OBJECT_BLOCK_Y_BAND;

/// The circle around a thing in a dungeon that nobody walks into.
#[derive(Clone, Copy, Debug)]
pub struct Circle {
    pub center: Vec2,
    /// The height of the thing, which is that of the floor it stands on.
    pub y: f32,
    pub radius: f32,
}

impl Circle {
    /// Whether it stops the step from `from` to `to`. Who is in it already can
    /// leave: there only a step towards the centre is stopped, as in the
    /// original [F OpenVSRO, e404152d5].
    ///
    /// The thing on the floor above or below is not in the way, by the same
    /// band as the edges of objects ([`OBJECT_BLOCK_Y_BAND`]).
    pub(crate) fn stops(&self, from: Vec3, to: Vec2) -> bool {
        if (self.y - from.y).abs() > OBJECT_BLOCK_Y_BAND {
            return false;
        }
        let (from, step) = (from.xz(), to - from.xz());
        let inwards = self.center - from;
        if inwards.length() < self.radius {
            return step.dot(inwards) > 0.0;
        }
        let nearest = step.dot(inwards) / step.length_squared().max(f32::EPSILON);
        let nearest = from + step * nearest.clamp(0.0, 1.0);
        nearest.distance(self.center) < self.radius
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CIRCLE: Circle = Circle {
        center: Vec2::ZERO,
        y: 0.0,
        radius: 10.0,
    };

    fn stops(from: (f32, f32), to: (f32, f32)) -> bool {
        CIRCLE.stops(Vec3::new(from.0, 0.0, from.1), to.into())
    }

    #[test]
    fn a_circle_is_not_entered_nor_crossed() {
        assert!(stops((20.0, 0.0), (5.0, 0.0)));
        assert!(stops((20.0, 0.0), (-20.0, 0.0)));
        assert!(!stops((20.0, 15.0), (-20.0, 15.0)));
        assert!(!stops((20.0, 0.0), (20.0, 0.0)));
    }

    #[test]
    fn who_is_in_a_circle_can_only_leave_it() {
        assert!(!stops((5.0, 0.0), (8.0, 0.0)));
        assert!(!stops((5.0, 0.0), (30.0, 0.0)));
        assert!(stops((5.0, 0.0), (1.0, 0.0)));
        assert!(stops((5.0, 0.0), (-30.0, 0.0)));
    }

    #[test]
    fn a_circle_on_another_floor_is_not_in_the_way() {
        let there = Vec2::new(-20.0, 0.0);
        assert!(!CIRCLE.stops(Vec3::new(20.0, -200.0, 0.0), there));
        assert!(CIRCLE.stops(Vec3::new(20.0, -50.0, 0.0), there));
    }
}
