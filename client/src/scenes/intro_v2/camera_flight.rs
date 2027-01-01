//! How the camera of the lobby flies. Where it looks, its angles and how far it
//! stands off are tracks of their own, and each is a Catmull-Rom curve through
//! the keys of the flight [F OpenVSRO, e404152d5]. So the camera never turns a
//! corner at a key, and between two keys alone it sets off and arrives softly.

use std::f32::consts::TAU;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::assets::char_select_scene::{CameraShot, FlightKey};
use crate::plugins::camera::CinematicCamera2;

/// The way the camera is on; it goes when the camera has arrived.
#[derive(Component)]
pub struct CameraFlight {
    keys: Vec<FlightKey>,
    secs: f32,
    /// Whether the press that sent it off may still be read.
    just_sent: bool,
}

impl CameraFlight {
    /// Whether it was under way before this frame. Asked once a frame.
    pub fn under_way(&mut self) -> bool {
        !std::mem::take(&mut self.just_sent)
    }

    /// Arrives with the next [`fly_camera`].
    pub fn skip(&mut self) {
        self.secs = self.keys.last().map_or(0.0, |key| key.secs);
    }
}

/// How much each of the four keys around `t` counts, `t` from 0 at the second to
/// 1 at the third.
fn weights(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        0.5 * (2.0 * t2 - t - t3),
        0.5 * (2.0 - 5.0 * t2 + 3.0 * t3),
        0.5 * (t + 4.0 * t2 - 3.0 * t3),
        0.5 * (t3 - t2),
    ]
}

/// The same angles, each at most half a turn from the one before it.
fn short_way(mut angles: [f32; 4]) -> [f32; 4] {
    for i in 1..4 {
        angles[i] -= TAU * ((angles[i] - angles[i - 1]) / TAU).round();
    }
    angles
}

/// Where the camera is `secs` into the flight. The first and the last key count
/// twice, having no neighbour.
fn shot_at(keys: &[FlightKey], secs: f32) -> CameraShot {
    let last = keys.len() - 1;
    let next = keys.partition_point(|key| key.secs <= secs);
    if next == 0 || next > last {
        return keys[next.min(last)].shot;
    }
    let (from, to) = (keys[next - 1].secs, keys[next].secs);
    let weights = weights((secs - from) / (to - from));
    let around = [next.saturating_sub(2), next - 1, next, (next + 1).min(last)];
    let shots = around.map(|key| keys[key].shot);
    let blend = |track: [f32; 4]| -> f32 { (0..4).map(|i| track[i] * weights[i]).sum() };
    CameraShot {
        point: (0..4).map(|i| shots[i].point * weights[i]).sum(),
        pitch: blend(short_way(shots.map(|shot| shot.pitch))),
        yaw: blend(short_way(shots.map(|shot| shot.yaw))),
        distance: blend(shots.map(|shot| shot.distance)),
    }
}

type CameraState = (Entity, &'static CameraShot, Option<&'static CameraFlight>);

/// The camera of the lobby, and where to send it.
#[derive(SystemParam)]
pub struct LobbyCamera<'w, 's> {
    camera: Query<'w, 's, CameraState, With<CinematicCamera2>>,
    commands: Commands<'w, 's>,
}

impl LobbyCamera<'_, '_> {
    pub fn shot(&self) -> Option<CameraShot> {
        self.camera.single().ok().map(|(_, shot, _)| *shot)
    }

    /// Where it will come to rest.
    pub fn goal(&self) -> Option<CameraShot> {
        let (_, shot, flight) = self.camera.single().ok()?;
        let end = flight.and_then(|flight| flight.keys.last());
        Some(end.map_or(*shot, |key| key.shot))
    }

    /// Sends it along `keys`, the first `behind` seconds already flown.
    pub fn fly(&mut self, keys: Vec<FlightKey>, behind: f32) {
        if let Ok((camera, ..)) = self.camera.single() {
            let flight = CameraFlight {
                keys,
                secs: behind,
                just_sent: true,
            };
            self.commands.entity(camera).insert(flight);
        }
    }

    /// Sends it from where it is to `shot`.
    pub fn fly_to(&mut self, shot: CameraShot, secs: f32) {
        if let Some(here) = self.shot() {
            let keys = [(0.0, here), (secs, shot)].map(|(secs, shot)| FlightKey { secs, shot });
            self.fly(keys.into(), 0.0);
        }
    }
}

/// Puts a camera at the first of `keys` and sends it on its way.
pub fn set_off(commands: &mut Commands, camera: Entity, keys: Vec<FlightKey>) {
    let first = keys[0].shot;
    let flight = CameraFlight {
        keys,
        secs: 0.0,
        just_sent: true,
    };
    let mut camera = commands.entity(camera);
    camera.insert((first.pose(), first, flight));
}

pub fn fly_camera(
    time: Res<Time>,
    mut cameras: Query<(Entity, &mut CameraFlight, &mut CameraShot, &mut Transform)>,
    mut commands: Commands,
) {
    for (camera, mut flight, mut shot, mut transform) in &mut cameras {
        flight.secs += time.delta_secs();
        *shot = shot_at(&flight.keys, flight.secs);
        *transform = shot.pose();
        if flight.keys.last().is_none_or(|key| flight.secs >= key.secs) {
            commands.entity(camera).remove::<CameraFlight>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(secs: f32, x: f32, yaw: f32) -> FlightKey {
        let shot = CameraShot {
            point: Vec3::new(x, 0.0, 0.0),
            pitch: 0.0,
            yaw,
            distance: 30.0,
        };
        FlightKey { secs, shot }
    }

    #[test]
    fn a_flight_passes_its_keys_without_a_corner() {
        let keys = [
            (0.0, 1.0, 3.0),
            (2.0, 5.0, 2.2),
            (4.0, 3.0, 1.8),
            (6.0, 9.0, 2.5),
        ];
        let keys = keys.map(|(secs, x, yaw)| key(secs, x, yaw));
        for key in &keys {
            let shot = shot_at(&keys, key.secs);
            assert!(shot.point.abs_diff_eq(key.shot.point, 1e-5));
            assert!((shot.yaw - key.shot.yaw).abs() < 1e-5);
        }
        let x = |secs: f32| shot_at(&keys, secs).point.x;
        for inner in [2.0, 4.0] {
            let before = (x(inner) - x(inner - 0.01)) / 0.01;
            let after = (x(inner + 0.01) - x(inner)) / 0.01;
            assert!((before - after).abs() < 0.1, "{before} {after}");
        }
    }

    #[test]
    fn between_two_keys_it_sets_off_and_arrives_softly() {
        let keys = [key(0.0, 0.0, 0.0), key(2.0, 1.0, 0.0)];
        for t in [0.1_f32, 0.25, 0.5, 0.9] {
            let way = 0.5 * t + 1.5 * t * t - t * t * t;
            assert!((shot_at(&keys, 2.0 * t).point.x - way).abs() < 1e-5);
        }
        assert_eq!(shot_at(&keys, 9.0), keys[1].shot);
    }

    #[test]
    fn it_turns_the_short_way() {
        let keys = [key(0.0, 0.0, 0.1), key(1.0, 0.0, TAU - 0.1)];
        assert!(shot_at(&keys, 0.5).yaw.abs() < 1e-5);
    }
}
