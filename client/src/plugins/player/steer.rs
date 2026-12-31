//! The arrow keys steer the character [F OpenVSRO, e404152d5], and Auto Run sends it off.
//!
//! A held arrow is a walk to a place ahead, ordered again before it ends. So a wall, a
//! mount and all that a walk breaks off are treated as after a click on the ground. When
//! the key comes up, the character stops.
//!
//! **Ours** are three things. Which way each arrow leads is not in the source: here it is the
//! way it points on the screen. The original asks for a heading with an arrow (0x7021 kind 0),
//! not for a place. And nothing says how its Auto Run ends: here the next press ends it, as
//! does any other order.

use std::f32::consts::{PI, TAU};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use super::motion_lock::{Body, Busy};
use super::{ahead, Player, PlayerCommands, PlayerMoveOrder, Posture, AHEAD};
use crate::core::hands::{hands_are_free, Hands};
use crate::core::keys::{FixedKey, FixedKeys};
use crate::plugins::camera::{sight_axes, CameraRig};
use crate::plugins::cos::RiderState;
use crate::plugins::nav::ring::Ring;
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
    /// The arrows it was for, `None` once a skill or a blow broke it off.
    arrows: Option<Vec2>,
    yaw: f32,
    goal: Vec3,
    at: f32,
    /// What the body was at when an arrow first met it.
    since: Option<Busy>,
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
    pub(crate) fn goal(&self) -> Option<Vec3> {
        if self.rider.0.is_none() {
            return self.commands.move_destination();
        }
        self.movements.get(self.mount()?).ok()?.target
    }

    pub(crate) fn mount(&self) -> Option<Entity> {
        self.entities.get(self.rider.0?)
    }

    /// Whether it is on the way to `goal`, and nothing else was ordered since. A mount
    /// counts as long as it moves.
    fn to(&self, goal: Vec3) -> bool {
        let same = |to: Vec3| to.xz().distance(goal.xz()) <= SAME_PLACE;
        let bound_for = self.goal();
        bound_for.is_some_and(|to| self.rider.0.is_some() || same(to))
    }

    /// Where Auto Run sends the character, which is at `place`: on and on the way it looks,
    /// or, if it goes on already, to a stop.
    pub(crate) fn auto_run(&self, place: &Transform) -> Vec3 {
        let (here, way) = (place.translation, place.forward());
        let goal = self.goal();
        if goal.is_some_and(|goal| goal.distance(here) > AHEAD / 2.0) {
            here + way * STOP
        } else {
            ahead(here, *way)
        }
    }
}

/// Where the held arrows point on the screen: x to the right, y to the viewer.
fn arrows(keys: &FixedKeys) -> Vec2 {
    let axis = |to, from| f32::from(keys.held(to)) - f32::from(keys.held(from));
    Vec2::new(
        axis(FixedKey::ArrowRight, FixedKey::ArrowLeft),
        axis(FixedKey::ArrowDown, FixedKey::ArrowUp),
    )
}

pub fn steer(
    (keys, options, rig, time, hands): (
        FixedKeys,
        Res<GameOptions>,
        Res<CameraRig>,
        Res<Time>,
        Option<Res<Hands>>,
    ),
    players: Query<(&Transform, Has<Posture>), With<Player>>,
    body: Body,
    bound: Bound,
    (mut orders, mut ring): (MessageWriter<PlayerMoveOrder>, ResMut<Ring>),
    mut last: Local<Steered>,
) {
    let Ok((place, sits)) = players.single() else {
        return;
    };
    let arrows = arrows(&keys);
    let held = arrows != Vec2::ZERO;
    let busy = body.busy();
    last.since = busy.filter(|_| held).and(last.since.or(busy));
    // Nobody walks out of a skill or a blow, sitting, or with busy hands. An arrow held longer
    // counts as pressed again.
    if sits || !hands_are_free(hands) || busy.is_some_and(|busy| busy.holds(last.since)) {
        last.arrows = None;
        return;
    }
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
        // Such a walk has no goal to show [F OpenVSRO, e404152d5].
        *ring = Ring::Nowhere;
    }
    *last = Steered {
        arrows: Some(arrows),
        yaw,
        goal,
        at: now,
        since: last.since,
    };
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::core::hands::HandsAppExt;
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::player::{apply_local_move_order, ClipPriority, OneShotAttack};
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
            .init_resource::<Ring>()
            .add_message::<PlayerMoveOrder>()
            .add_systems(
                Update,
                (steer, apply_local_move_order.run_if(hands_are_free)).chain(),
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

    #[test]
    fn an_arrow_leaves_who_sits_where_it_is() {
        let mut app = app();
        let world = app.world_mut();
        let mut players = world.query_filtered::<Entity, With<Player>>();
        let player = players.single(world).expect("the player");
        world.entity_mut(player).insert(Posture::Sits);
        assert_eq!(bound_for(&mut app, 0.0, &[UP]), None);
        app.world_mut().entity_mut(player).remove::<Posture>();
        assert!(bound_for(&mut app, 0.0, &[UP]).is_some(), "still held");
    }

    #[test]
    fn nobody_walks_with_busy_hands() {
        #[derive(Resource)]
        struct Trade;
        let mut app = app();
        app.hold_hands_while(resource_exists::<Trade>);
        app.insert_resource(Trade);
        app.world_mut().write_message(PlayerMoveOrder(Vec3::X));
        assert_eq!(bound_for(&mut app, 0.0, &[UP]), None);
        assert_eq!(bound_for(&mut app, 0.0, &[UP]), None);
        app.world_mut().remove_resource::<Trade>();
        assert!(bound_for(&mut app, 0.0, &[UP]).is_some(), "still held");
    }

    #[test]
    fn an_arrow_waits_for_the_blow_but_not_for_the_next() {
        let mut app = app();
        let world = app.world_mut();
        let mut players = world.query_filtered::<Entity, With<Player>>();
        let player = players.single(world).expect("the player");
        let blow = || OneShotAttack(ClipPriority::Action);
        let body = world.spawn((blow(), ChildOf(player))).id();
        for _ in 0..2 {
            assert_eq!(bound_for(&mut app, 0.0, &[UP]), None);
        }
        app.world_mut().entity_mut(body).insert(blow());
        assert!(bound_for(&mut app, 0.0, &[UP]).is_some(), "still held");
    }

    /// Presses Auto Run: where it sends the character.
    fn auto_run(app: &mut App) -> Vec3 {
        let place = |bound: Bound, players: Query<&Transform, With<Player>>| {
            bound.auto_run(players.single().expect("the player"))
        };
        let goal = app.world_mut().run_system_once(place).expect("it runs");
        app.world_mut().write_message(PlayerMoveOrder(goal));
        app.update();
        goal
    }

    #[test]
    fn auto_run_goes_on_until_the_next_press() {
        let mut app = app();
        let looks = Vec3::NEG_Z;
        for way in [AHEAD, STOP, AHEAD] {
            assert_eq!(auto_run(&mut app), looks * way);
        }
        app.world_mut().resource_mut::<RiderState>().0 = Some(7);
        let mount = (NetworkId(7), RemoteMovement::default());
        let mount = app.world_mut().spawn(mount).id();
        assert_eq!(auto_run(&mut app), looks * AHEAD, "the mount stands");
        let mut goes = app.world_mut().get_mut::<RemoteMovement>(mount).unwrap();
        goes.target = Some(looks * AHEAD);
        assert_eq!(auto_run(&mut app), looks * STOP);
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
