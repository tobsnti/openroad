//! The arrow keys steer the character [F OpenVSRO, e404152d5].
//!
//! A held arrow is a walk to a place ahead, ordered again before it ends. So a wall, a
//! mount and all that a walk breaks off are treated as after a click on the ground. When
//! the key comes up, the character stops.
//!
//! **Ours** are two things. Which way each arrow leads is not in the source: here it is the
//! way it points on the screen. And the original asks to go on in a heading (0x7021 kind 0),
//! on which our server only turns.

use std::f32::consts::{PI, TAU};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use super::{is_mid_cast, CastingWrappers, Player, PlayerCommands, PlayerMoveOrder};
use crate::plugins::camera::{sight_axes, CameraRig};
use crate::plugins::cos::RiderState;
use crate::plugins::net::entities::{NetworkEntities, RemoteMovement};
use crate::plugins::settings::options::GameOptions;

/// How far ahead the place is. The server takes any in the regions around.
const LEAD: f32 = 300.0;
/// The character stops this far on, so that no last step turns it around.
const STOP: f32 = 4.0;
/// How near the goal the server names is to the one that was asked for, in whole units.
const SAME_PLACE: f32 = 2.0;
/// The view has turned if it is off by this much, in radians.
const TURNED: f32 = 0.07;
/// The shortest time between two orders, in seconds. The answers come as far apart, and one
/// that is late would lead the character back to where the order before sent it.
const PAUSE: f32 = 0.15;

/// The last order.
#[derive(Default)]
pub struct Steered {
    /// The arrows it was for, `None` once a skill broke it off.
    arrows: Option<Vec2>,
    yaw: f32,
    goal: Vec3,
    at: f32,
}

/// What tells where the character goes, or the mount under it.
#[derive(SystemParam)]
pub struct Bound<'w, 's> {
    commands: Res<'w, PlayerCommands>,
    rider: Res<'w, RiderState>,
    entities: Res<'w, NetworkEntities>,
    movements: Query<'w, 's, &'static RemoteMovement>,
}

impl Bound<'_, '_> {
    /// Whether it is on the way to `goal`, and nothing else was ordered since. A mount
    /// counts as long as it moves.
    fn to(&self, goal: Vec3) -> bool {
        let Some(mount) = self.rider.0 else {
            let to = self.commands.move_destination();
            return to.is_some_and(|to| to.xz().distance(goal.xz()) <= SAME_PLACE);
        };
        let mount = self.entities.get(mount);
        mount
            .and_then(|mount| self.movements.get(mount).ok())
            .is_some_and(|movement| movement.target.is_some())
    }
}

/// Where the held arrows point on the screen: x to the right, y to the viewer.
fn arrows(keys: &ButtonInput<KeyCode>) -> Vec2 {
    let axis = |to, from| f32::from(keys.pressed(to)) - f32::from(keys.pressed(from));
    Vec2::new(
        axis(KeyCode::ArrowRight, KeyCode::ArrowLeft),
        axis(KeyCode::ArrowDown, KeyCode::ArrowUp),
    )
}

pub fn steer(
    In(typing): In<bool>,
    (keys, options, rig, time): (
        Res<ButtonInput<KeyCode>>,
        Res<GameOptions>,
        Res<CameraRig>,
        Res<Time>,
    ),
    players: Query<(Entity, &Transform), With<Player>>,
    (children, casting): (Query<&Children>, CastingWrappers),
    bound: Bound,
    mut orders: MessageWriter<PlayerMoveOrder>,
    mut last: Local<Steered>,
) {
    let Ok((player, place)) = players.single() else {
        return;
    };
    // Nobody walks out of a skill. An arrow held longer counts as pressed again.
    if is_mid_cast(player, &children, &casting) {
        last.arrows = None;
        return;
    }
    let arrows = if typing { Vec2::ZERO } else { arrows(&keys) };
    let held = arrows != Vec2::ZERO;
    let changed = last.arrows != Some(arrows);
    // A view fixed behind the character turns with it. If the way turned with the view as
    // well, an arrow to the side would spin the character.
    let fixed = !sight_axes(options.camera.sight).yaw_is_free;
    let yaw = if fixed && !changed { last.yaw } else { rig.yaw };
    let turned = ((yaw - last.yaw + PI).rem_euclid(TAU) - PI).abs() > TURNED;
    let left = (last.goal - place.translation).xz();
    let on_the_way = bound.to(last.goal);
    let ends = on_the_way && left.length() < LEAD / 2.0;
    let due = changed || held && (turned || ends);
    let now = time.elapsed_secs();
    if !due || now - last.at < PAUSE {
        return;
    }
    let way = if held {
        Quat::from_rotation_y(yaw) * Vec3::new(arrows.x, 0.0, arrows.y).normalize() * LEAD
    } else {
        let left = left.normalize_or_zero() * STOP;
        Vec3::new(left.x, 0.0, left.y)
    };
    let goal = place.translation + way;
    if held || on_the_way {
        orders.write(PlayerMoveOrder(goal));
    }
    *last = Steered {
        arrows: Some(arrows),
        yaw,
        goal,
        at: now,
    };
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;
    use std::time::Duration;

    use super::*;
    use crate::plugins::player::apply_local_move_order;
    use crate::plugins::settings::options::SightMode;

    const UP: KeyCode = KeyCode::ArrowUp;
    const RIGHT: KeyCode = KeyCode::ArrowRight;

    fn app() -> App {
        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<GameOptions>()
            .init_resource::<CameraRig>()
            .init_resource::<PlayerCommands>()
            .init_resource::<RiderState>()
            .init_resource::<NetworkEntities>()
            .add_message::<PlayerMoveOrder>()
            .add_systems(
                Update,
                ((|| false).pipe(steer), apply_local_move_order).chain(),
            );
        app.world_mut().spawn((Player, Transform::default()));
        app
    }

    /// Where the character is bound for with the arrows `held`, seen from a yaw of `yaw`, a
    /// second after the last look.
    fn bound_for(app: &mut App, yaw: f32, held: &[KeyCode]) -> Option<Vec3> {
        let world = app.world_mut();
        world.resource_mut::<CameraRig>().yaw = yaw;
        let mut time = world.resource_mut::<Time>();
        time.advance_by(Duration::from_secs(1));
        let mut keys = world.resource_mut::<ButtonInput<KeyCode>>();
        keys.release_all();
        for key in held {
            keys.press(*key);
        }
        app.update();
        app.world().resource::<PlayerCommands>().move_destination()
    }

    /// At a yaw of 0 the camera sits on the side of +Z, a quarter on, on that of +X.
    #[test]
    fn the_arrows_lead_where_they_point_on_the_screen() {
        let mut app = app();
        let between = (Vec3::NEG_X + Vec3::NEG_Z).normalize();
        for (yaw, held, way) in [
            (0.0, &[UP][..], Vec3::NEG_Z),
            (0.0, &[RIGHT], Vec3::X),
            (FRAC_PI_2, &[UP], Vec3::NEG_X),
            (FRAC_PI_2, &[UP, RIGHT], between),
        ] {
            let goal = bound_for(&mut app, yaw, held).expect("it walks");
            assert!(goal.distance(way * LEAD) < 0.1, "{goal} and not {way}");
        }
    }

    #[test]
    fn without_an_arrow_it_stops_unless_it_was_sent_elsewhere() {
        let mut app = app();
        assert_eq!(bound_for(&mut app, 0.0, &[]), None);
        bound_for(&mut app, 0.0, &[UP]);
        let stop = bound_for(&mut app, 0.0, &[]).expect("a last step");
        assert!(stop.distance(Vec3::NEG_Z * STOP) < 0.1, "{stop}");

        bound_for(&mut app, 0.0, &[UP]);
        let clicked = Vec3::X * 500.0;
        app.world_mut().write_message(PlayerMoveOrder(clicked));
        assert_eq!(bound_for(&mut app, 0.0, &[UP]), Some(clicked));
        assert_eq!(bound_for(&mut app, 0.0, &[]), Some(clicked));
    }

    /// The free view leads the character, the one behind it only follows.
    #[test]
    fn only_a_free_view_turns_the_way() {
        for (sight, turns) in [(SightMode::Free, true), (SightMode::ThirdPerson, false)] {
            let mut app = app();
            let mut options = app.world_mut().resource_mut::<GameOptions>();
            options.camera.sight = sight;
            let before = bound_for(&mut app, 0.0, &[RIGHT]);
            assert_eq!(bound_for(&mut app, 1.0, &[RIGHT]) != before, turns);
        }
    }
}
