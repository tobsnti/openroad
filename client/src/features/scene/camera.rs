//! The camera of a scene. It stands somewhere, or rides along a curve through the points that the
//! scene gives it, and may shake [F OpenVSRO, e404152d5: CCameraScenario, SCameraScalarTrack,
//! SScriptCameraShake].

use std::f32::consts::{PI, TAU};

use bevy::prelude::*;
use rand::Rng;
use sro_formats::scene_script::{Step, View};

use super::{here, Cue, Over, Playing, Tell};
use crate::plugins::camera::told::CameraTold;
use crate::plugins::camera::CameraRig;
use crate::plugins::config::ClientConfig;
use crate::plugins::world_origin::WorldOrigin;

pub(super) fn plugin(app: &mut App) {
    let direct = direct.after(Tell).run_if(resource_exists::<Playing>);
    app.init_resource::<Director>()
        .add_observer(let_go)
        .add_systems(Update, direct);
}

/// What the camera looks at, and the pitch, the yaw and the distance from which it does.
type Look = [Vec3; 2];

fn look(view: &View, origin: &WorldOrigin) -> Look {
    // The original's x axis is the other way round, and its yaw 0 is in the south.
    let from = Vec3::new(view.pitch, PI - view.yaw, view.distance);
    [here(view.at, origin), from]
}

/// What the scene has told the camera so far.
#[derive(Resource, Default)]
struct Director {
    now: Option<Look>,
    /// The points of the ride, and how many seconds after its start the camera is there.
    points: Vec<(f32, Look)>,
    /// For how many seconds it has been riding.
    riding: Option<f32>,
    shake: Option<Shake>,
}

/// How far it goes to the side and up, for how many seconds, and how long it stays at a point.
struct Shake {
    reach: Vec2,
    seconds: f32,
    stay: f32,
    /// For how long it has been shaking, and for how long at this point, which is so far off.
    since: f32,
    stood: f32,
    off: Vec2,
}

impl Shake {
    /// Goes on for `secs`, `false` at its end. A `chance` is between -1 and 1. From point to
    /// point it loses the same share of its reach.
    fn pass(&mut self, secs: f32, mut chance: impl FnMut() -> f32) -> bool {
        self.since += secs;
        self.stood += secs;
        if self.stood >= self.stay {
            self.reach *= 1.0 - (self.stood / self.seconds).min(1.0);
            self.stood = 0.0;
            self.off = self.reach * Vec2::new(chance(), chance());
        }
        self.since < self.seconds
    }
}

fn direct(
    time: Res<Time>,
    config: Res<ClientConfig>,
    origin: Res<WorldOrigin>,
    mut cues: MessageReader<Cue>,
    mut director: ResMut<Director>,
    mut commands: Commands,
) {
    let secs = time.delta_secs();
    let director = &mut *director;
    if let Some(seconds) = &mut director.riding {
        *seconds += secs;
    }
    for Cue(step) in cues.read() {
        match step {
            Step::Look(view) => director.now = Some(look(view, &origin)),
            Step::Ride | Step::RideEnds => {
                director.points.clear();
                director.riding = None;
            }
            Step::RidePoint(at, view) => {
                let [to, mut from] = look(view, &origin);
                if let Some((_, [_, before])) = director.points.last() {
                    from = unrolled(from, *before);
                }
                director.points.push((*at, [to, from]));
            }
            Step::RideStarts => director.riding = Some(0.0),
            &Step::Shake {
                reach,
                seconds,
                stay,
            } => {
                director.shake = Some(Shake {
                    reach,
                    seconds,
                    stay,
                    since: 0.0,
                    stood: 0.0,
                    off: Vec2::ZERO,
                });
            }
            _ => {}
        }
    }
    let ride = director.riding.and_then(|at| ride(&director.points, at));
    director.now = ride.or(director.now);

    let mut off = Vec2::ZERO;
    if let Some(shake) = &mut director.shake {
        let share = config.input.camera_shake.share();
        if shake.pass(secs, || share * rand::rng().random_range(-1.0..=1.0)) {
            off = shake.off;
        } else {
            director.shake = None;
        }
    }
    if let Some([at, from]) = director.now {
        commands.insert_resource(CameraTold {
            at: at + off.extend(0.0),
            from: CameraRig {
                pitch: from.x,
                yaw: from.y,
                distance: from.z,
            },
        });
    }
}

/// `from` with its angles so that each goes the short way from the one `before`.
fn unrolled(from: Vec3, before: Vec3) -> Vec3 {
    let near = |angle: f32, before: f32| before + (angle - before + PI).rem_euclid(TAU) - PI;
    Vec3::new(near(from.x, before.x), near(from.y, before.y), from.z)
}

/// Where a ride is after so many seconds: on a curve through its points, and before the first
/// and after the last one there.
fn ride(points: &[(f32, Look)], seconds: f32) -> Option<Look> {
    let last = points.len().checked_sub(1)?;
    let next = points.partition_point(|(at, _)| *at <= seconds);
    if next == 0 || next > last {
        return Some(points[next.min(last)].1);
    }
    let from = next - 1;
    let around = [from.saturating_sub(1), from, next, (next + 1).min(last)];
    let around = around.map(|nth| points[nth].1);
    let t = (seconds - points[from].0) / (points[next].0 - points[from].0);
    Some([0, 1].map(|part| {
        let [a, b, c, d] = around.map(|look| look[part]);
        let turns = (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t;
        let twists = (3.0 * b - a - 3.0 * c + d) * t * t * t;
        0.5 * (2.0 * b + (c - a) * t + turns + twists)
    }))
}

/// The camera follows the character again.
fn let_go(
    over: On<Over>,
    told: Option<Res<CameraTold>>,
    mut rig: ResMut<CameraRig>,
    mut director: ResMut<Director>,
    mut commands: Commands,
) {
    if let Some(told) = told.filter(|_| over.stays) {
        *rig = told.from;
    }
    *director = Director::default();
    commands.remove_resource::<CameraTold>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ride_goes_through_its_points() {
        let points = [1.0, 2.0, 3.0, 5.0].map(|at| (at, [Vec3::X * at * 10.0, Vec3::ZERO]));
        let at = |seconds| ride(&points, seconds).unwrap()[0].x;
        assert_eq!([0.0, 1.0, 2.0, 9.0].map(at), [10.0, 10.0, 20.0, 50.0]);
        // It sets out from the first one slowly.
        assert_eq!(at(1.5), 14.375);
        assert_eq!(ride(&[], 1.0), None);
    }

    #[test]
    fn the_camera_turns_the_short_way() {
        let from = |yaw| Vec3::new(0.2, yaw, 90.0);
        let turned = |yaw, before| unrolled(from(yaw), from(before));
        assert!(turned(-3.0, 3.0).abs_diff_eq(from(TAU - 3.0), 1e-5));
        assert!(turned(3.0, -3.0).abs_diff_eq(from(3.0 - TAU), 1e-5));
        assert!(turned(0.1, TAU - 0.1).abs_diff_eq(from(TAU + 0.1), 1e-5));
    }

    #[test]
    fn a_shake_dies_down() {
        let mut shake = Shake {
            reach: Vec2::new(0.0, 8.0),
            seconds: 1.0,
            stay: 0.5,
            since: 0.0,
            stood: 0.0,
            off: Vec2::ZERO,
        };
        let mut pass = || (shake.pass(0.25, || 1.0), shake.off.y);
        let passes = [(); 4].map(|()| pass());
        assert_eq!(
            passes,
            [(true, 0.0), (true, 4.0), (true, 4.0), (false, 2.0)]
        );
    }
}
