//! The view shakes when a skill or a hard blow does so [F OpenVSRO, e404152d5:
//! CGInterface]. It goes up and down and along the x axis of the world, and looks the same
//! way all the while.

use bevy::prelude::*;
use rand::Rng;

use super::PlayerCamera;
use crate::assets::textdata::skilleffect::Shake;
use crate::plugins::config::ClientConfig;

/// How long a shake is, in seconds.
const LASTS: f32 = 0.5;

/// A shake that waits for its time.
#[derive(Component)]
pub struct DelayedShake {
    pub shake: Shake,
    timer: Timer,
}

/// Shakes the view in `delay` seconds, unless `who` is interrupted.
pub fn shake_in(delay: f32, who: Entity, shake: Shake, commands: &mut Commands) {
    let timer = Timer::from_seconds(delay, TimerMode::Once);
    commands.spawn((DelayedShake { shake, timer }, ChildOf(who)));
}

/// What shakes a camera.
#[derive(Component, Default)]
pub struct Shaking {
    /// And how many seconds ago it began.
    now: Option<(Shake, f32)>,
    /// How far the camera is off its place.
    off: Vec3,
}

impl Shaking {
    /// Goes on for `secs`. A `chance` is between -1 and 1.
    fn pass(&mut self, secs: f32, mut chance: impl FnMut() -> f32) {
        let Some((shake, since)) = &mut self.now else {
            return;
        };
        // How far it goes at first, in units, and how long the camera stays where it is.
        let (reach, stay) = match shake {
            Shake::Light => (0.5, 0.02),
            Shake::Strong => (2.0, 0.025),
            Shake::Stronger => (3.0, 0.025),
            Shake::Strongest => (4.0, 0.025),
        };
        let stays = (*since / stay) as u32;
        *since += secs;
        if *since >= LASTS {
            *self = Shaking::default();
        } else if (*since / stay) as u32 > stays {
            let reach = reach * (1.0 - *since / LASTS);
            self.off = Vec3::new(chance(), chance(), 0.0) * reach;
        }
    }
}

/// Puts the camera back on its place, so that it does not follow its own shake.
pub(super) fn rest(mut cameras: Query<(&mut Transform, &Shaking), With<PlayerCamera>>) {
    for (mut at, shaking) in &mut cameras {
        if shaking.off != Vec3::ZERO {
            at.translation -= shaking.off;
        }
    }
}

/// Shakes the camera, once it has its place. A new shake ends the one before, and of those
/// that begin together the strongest counts.
pub(super) fn shake(
    time: Res<Time>,
    config: Res<ClientConfig>,
    mut waiting: Query<(Entity, &mut DelayedShake)>,
    mut cameras: Query<(&mut Transform, &mut Shaking), With<PlayerCamera>>,
    mut commands: Commands,
) {
    let share = config.input.camera_shake.share();
    let mut begins = None;
    for (entity, mut waits) in &mut waiting {
        if waits.timer.tick(time.delta()).is_finished() {
            begins = begins.max(Some(waits.shake));
            commands.entity(entity).try_despawn();
        }
    }
    for (mut at, mut shaking) in &mut cameras {
        if let Some(shake) = begins {
            shaking.now = Some((shake, 0.0));
        }
        shaking.pass(time.delta_secs(), || {
            rand::rng().random_range(-share..=share)
        });
        if shaking.off != Vec3::ZERO {
            at.translation += shaking.off;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::plugins::camera::render_scale_tests::test_config;
    use crate::plugins::config::input::CameraShake;

    #[test]
    fn a_shake_dies_down_in_half_a_second() {
        let mut shaking = Shaking::default();
        let mut pass = |begins: Option<Shake>| {
            if let Some(shake) = begins {
                shaking.now = Some((shake, 0.0));
            }
            shaking.pass(0.1, || 1.0);
            (shaking.off.x * 10.0).round() / 10.0
        };
        assert_eq!(pass(None), 0.0);
        assert_eq!(pass(Some(Shake::Strongest)), 3.2);
        assert_eq!(pass(None), 2.4);
        assert_eq!(pass(Some(Shake::Light)), 0.4);
        assert_eq!([(); 4].map(|()| pass(None)), [0.3, 0.2, 0.1, 0.0]);
    }

    /// Who is interrupted shakes nothing any more. Afterwards the camera is on its place.
    #[test]
    fn the_strongest_of_the_shakes_that_begin_together_counts() {
        let mut world = World::new();
        world.init_resource::<Time>();
        world.insert_resource(test_config());
        let place = Transform::from_xyz(3.0, 40.0, -7.0);
        let camera = world.spawn((PlayerCamera, place)).id();
        let [caster, gone] = [(); 2].map(|()| world.spawn_empty().id());
        let cast = move |mut commands: Commands| {
            shake_in(0.2, caster, Shake::Strong, &mut commands);
            shake_in(0.2, caster, Shake::Light, &mut commands);
            shake_in(0.2, gone, Shake::Strongest, &mut commands);
        };
        world.run_system_once(cast).unwrap();
        world.despawn(gone);

        let mut pass = |millis| {
            let mut time = world.resource_mut::<Time>();
            time.advance_by(Duration::from_millis(millis));
            world.run_system_once(rest).unwrap();
            world.run_system_once(shake).unwrap();
            let shaking = world.get::<Shaking>(camera).unwrap();
            let now = shaking.now.map(|(shake, _)| shake);
            let at = world.get::<Transform>(camera).unwrap().translation;
            (now, at.distance(place.translation))
        };
        assert_eq!(pass(150), (None, 0.0));
        let (now, off) = pass(100);
        assert_eq!(now, Some(Shake::Strong));
        assert!(off > 0.0 && off < 3.0, "it is {off} off");
        let (now, off) = pass(500);
        assert_eq!(now, None);
        assert!(off < 0.001, "it is {off} off");
    }

    #[test]
    fn the_view_stands_still_with_the_shaking_off() {
        let mut world = World::new();
        world.init_resource::<Time>();
        let mut config = test_config();
        config.input.camera_shake = CameraShake::Off;
        world.insert_resource(config);
        let camera = world.spawn((PlayerCamera, Transform::default())).id();
        world.get_mut::<Shaking>(camera).unwrap().now = Some((Shake::Strongest, 0.0));
        let mut time = world.resource_mut::<Time>();
        time.advance_by(Duration::from_millis(100));
        world.run_system_once(shake).unwrap();
        let at = world.get::<Transform>(camera).unwrap();
        assert_eq!(at.translation, Vec3::ZERO);
    }
}
