//! How near the camera comes, how low it looks up from, and what it looks at then
//! [F OpenVSRO, e404152d5: CGInterface]. Ours goes higher up than the original, which ends at
//! a pitch of 1.07, and further away than its [`FAR`] if `input.camera_farthest` says so.

use std::f32::consts::FRAC_PI_2;

use bevy::prelude::*;

use super::CameraRig;

const NEAREST: f32 = 10.0;
const FAR: f32 = 150.0;
/// What a notch of the wheel is, up to [`FAR`] and beyond. The second is ours: at 6 a notch
/// the way from there to 400 would be over forty notches long.
const STEP: f32 = 6.0;
const FAR_STEP: f32 = 20.0;

pub(super) const LOWEST: f32 = -1.070_796_4;
/// Ours: nearly straight down, for a look at the ground around oneself. Stays below `PI / 2`,
/// so that `look_at` knows where up is.
pub(super) const HIGHEST: f32 = 1.45;
/// From below this pitch one looks through the own character. The camera is nearest there.
const LOOKS_THROUGH: f32 = -0.9;

/// How high over the feet of a character the camera looks from afar, at the chest.
const CHEST: f32 = 14.2;

impl CameraRig {
    /// How far the camera is from what it looks at: the lower it looks up from, the nearer.
    pub(super) fn reach(&self) -> f32 {
        if self.pitch >= 0.0 {
            return self.distance;
        }
        let low = (FRAC_PI_2 * self.pitch / LOOKS_THROUGH).sin();
        self.distance.min(40.0 + 110.0 * (1.0 - low))
    }

    /// The wheel pulls the camera in from where it is, or lets it out up to `farthest`.
    pub(super) fn pull(&mut self, notches: f32, farthest: f32) {
        let from = self.reach();
        let step = if from > FAR { FAR_STEP } else { STEP };
        self.distance = (from - notches * step).clamp(NEAREST, farthest.max(NEAREST));
    }

    pub fn looks_through_oneself(&self) -> bool {
        self.pitch < LOOKS_THROUGH
    }
}

/// How high over the ground the camera looks at a character of this `scale` from `distance`
/// away: from nearby into the eyes. `ride` is the height of what he rides, where it looks at
/// his hips from nearby.
pub(super) fn aim(scale: f32, ride: Option<f32>, distance: f32) -> f32 {
    let height = 20.0 * scale;
    let (ground, near) = match ride {
        Some(ride) => (ride - 13.0, height / 4.0),
        None => (0.0, height - 3.8),
    };
    let nearness = (FAR - distance) / (FAR - NEAREST);
    ground + CHEST.lerp(near, nearness.max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FARTHEST: f32 = 400.0;

    fn rig(distance: f32, pitch: f32) -> CameraRig {
        CameraRig {
            distance,
            yaw: 0.0,
            pitch,
        }
    }

    #[test]
    fn the_lower_one_looks_up_from_the_nearer_is_the_camera() {
        let far = [0.0, -0.45, -0.9].map(|pitch| rig(400.0, pitch).reach().round());
        assert_eq!(far, [400.0, 72.0, 40.0]);
        assert_eq!(rig(20.0, -0.45).reach(), 20.0);
    }

    #[test]
    fn the_wheel_pulls_the_camera_in_from_where_it_is() {
        let pulled = |distance, pitch, notches| {
            let mut rig = rig(distance, pitch);
            rig.pull(notches, FARTHEST);
            rig.distance.round()
        };
        assert_eq!(pulled(40.0, 0.5, 1.0), 34.0);
        assert_eq!(pulled(40.0, 0.5, 9.0), NEAREST);
        assert_eq!(pulled(200.0, 0.5, -1.0), 220.0);
        assert_eq!(pulled(390.0, 0.5, -1.0), FARTHEST);
        assert_eq!(pulled(150.0, -0.9, 1.0), 34.0);
    }

    #[test]
    fn from_nearby_one_looks_into_the_eyes() {
        let looks_at = |ride| {
            [NEAREST, FAR, FARTHEST].map(|distance| (10.0 * aim(1.0, ride, distance)).round())
        };
        assert_eq!(looks_at(None), [162.0, 142.0, 142.0]);
        assert_eq!(looks_at(Some(25.0)), [170.0, 262.0, 262.0]);
    }
}
