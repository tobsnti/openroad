//! A click on the ground leads around what stands in between.
//!
//! `sro_nav` finds the way, and the server hears of it only as one ordinary walk after the
//! other: each goes to the next corner, and is ordered when the character stands at the one
//! before. The server tells of no arrival, but it goes as fast as the client. A walk counts
//! as begun with the server's answer: one that came after the next order would lead the
//! character back.
//!
//! Whatever else the player does ends the way, and so does a stop anywhere but at the corner,
//! which is how a refusal shows.
//!
//! **Ours** (`input.walk_around`): the original walks straight on until a wall stops it
//! [F OpenVSRO, e404152d5].

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use packets::agent::ingame::MovementResponse;

use super::{NavLocation, NavMeshRaycast};
use crate::core::hands::Hands;
use crate::plugins::combat::{AttackOrder, PickupOrder};
use crate::plugins::config::ClientConfig;
use crate::plugins::cos::RiderState;
use crate::plugins::hud::death::PlayerDeath;
use crate::plugins::net::entities::{NetworkEntities, NetworkId};
use crate::plugins::player::motion_lock::MoveOrders;
use crate::plugins::player::sit::Posture;
use crate::plugins::player::steer::Bound;
use crate::plugins::player::{Player, PlayerMoveOrder};
use crate::plugins::skills::cast::CastRequest;
use crate::plugins::system_window::LogoutPending;
use crate::plugins::world_origin::WorldOrigin;
use crate::scenes::game_scene::{in_reach, server_position_to_sro};

/// How near a place is to the one that was asked for, which goes out in whole units.
const SAME_PLACE: f32 = 2.0;

/// The way the player is on, as long as another walk follows the present one.
#[derive(Resource, Default)]
pub struct WayAround(Option<Way>);

struct Way {
    /// The corner the player walks to now, and whether that walk has begun.
    corner: Vec3,
    has_begun: bool,
    /// The corners after it, the goal first.
    rest: Vec<Vec3>,
}

impl WayAround {
    /// Keeps what comes after the walk to the last of `corners`, which is returned.
    fn begin(&mut self, mut corners: Vec<Vec3>) -> Option<Vec3> {
        let corner = corners.pop()?;
        self.0 = (!corners.is_empty()).then_some(Way {
            corner,
            has_begun: false,
            rest: corners,
        });
        Some(corner)
    }

    pub fn end(&mut self) {
        self.0 = None;
    }
}

fn same_place(a: Vec3, b: Vec3) -> bool {
    a.xz().distance(b.xz()) <= SAME_PLACE
}

/// Finds the way of a click. Scenes without the game have not all of it, and there every way
/// is straight.
#[derive(SystemParam)]
pub(super) struct SetOut<'w, 's> {
    pub way: ResMut<'w, WayAround>,
    config: Option<Res<'w, ClientConfig>>,
    origin: Option<Res<'w, WorldOrigin>>,
    rider: Option<Res<'w, RiderState>>,
    entities: Option<Res<'w, NetworkEntities>>,
    players: Query<'w, 's, Entity, (With<Player>, With<NetworkId>)>,
    places: Query<'w, 's, (&'static Transform, &'static NavLocation)>,
}

impl SetOut<'_, '_> {
    /// Where to walk first on the way to `goal`.
    pub fn to(&mut self, goal: Vec3, nav: &NavMeshRaycast) -> Vec3 {
        let mut corners = self.corners(goal, nav).unwrap_or_else(|| vec![goal]);
        corners.reverse();
        self.way.begin(corners).unwrap_or(goal)
    }

    fn corners(&self, goal: Vec3, nav: &NavMeshRaycast) -> Option<Vec<Vec3>> {
        if !self.config.as_ref()?.input.walk_around {
            return None;
        }
        let player = self.players.single().ok()?;
        let walker = match self.rider.as_ref()?.0 {
            Some(mount) => self.entities.as_ref()?.get(mount)?,
            None => player,
        };
        let (place, on) = self.places.get(walker).ok()?;
        let corners = nav.path(place.translation, *on, goal);
        // A walk out of reach goes out as a direction, which has no end.
        let origin = self.origin.as_ref()?;
        let starts = std::iter::once(&place.translation).chain(&corners);
        let mut walks = starts.zip(&corners);
        let in_reach = walks.all(|(from, to)| in_reach(*from, *to, origin));
        in_reach.then_some(corners)
    }
}

/// Whether the player does something else, or cannot go on.
#[allow(clippy::too_many_arguments)]
pub(super) fn end_way(
    mut way: ResMut<WayAround>,
    hands: Option<Res<Hands>>,
    death: Res<PlayerDeath>,
    // The next walk would call it off.
    logout: Option<Res<LogoutPending>>,
    sitting: Query<(), (With<Player>, With<Posture>)>,
    mut walks: MessageReader<PlayerMoveOrder>,
    mut attacks: MessageReader<AttackOrder>,
    mut pickups: MessageReader<PickupOrder>,
    mut casts: MessageReader<CastRequest>,
) {
    let walk = walks.read().last().map(|order| order.0);
    let acts = attacks.read().count() + pickups.read().count() + casts.read().count() > 0;
    let is_held = hands.is_some_and(|hands| !hands.are_free())
        || death.dead
        || logout.is_some()
        || !sitting.is_empty();
    let Some(now) = &way.0 else {
        return;
    };
    let elsewhere = walk.is_some_and(|goal| goal != now.corner);
    if acts || is_held || elsewhere {
        way.end();
    }
}

/// Orders the next walk once the player is at the corner.
pub(super) fn go_on(
    mut way: ResMut<WayAround>,
    players: Query<(Entity, &NetworkId), With<Player>>,
    places: Query<&Transform>,
    bound: Bound,
    origin: Res<WorldOrigin>,
    mut answers: MessageReader<MovementResponse>,
    mut orders: MoveOrders,
) {
    let (Some(now), Ok((player, id))) = (&mut way.0, players.single()) else {
        answers.clear();
        return;
    };
    let answers = answers.read().filter(|to| {
        let (x, y, z) = (to.x as f32, to.y as f32, to.z as f32);
        let goal = origin.to_render(server_position_to_sro(to.region, x, y, z));
        to.unique_id == id.0 && to.has_destination && same_place(goal, now.corner)
    });
    let is_answered = answers.count() > 0;
    let (mount, goal) = (bound.mount(), bound.goal());
    let goes_there = goal.is_some_and(|goal| same_place(goal, now.corner));
    if !now.has_begun {
        // A mount does not set off before the answer.
        now.has_begun = is_answered || mount.is_some() && goes_there;
        return;
    }
    if goes_there {
        return;
    }
    let place = places.get(mount.unwrap_or(player));
    let is_there = place.is_ok_and(|place| same_place(place.translation, now.corner));
    let rest = std::mem::take(&mut now.rest);
    way.end();
    if goal.is_none() && is_there {
        if let Some(corner) = way.begin(rest) {
            orders.go_to(corner);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::plugins::config::tests::example_config;
    use crate::plugins::nav::raycast::tests::{app_with_deck, spawn_flat_terrain};
    use crate::plugins::player::PlayerCommands;
    use crate::scenes::game_scene::render_to_server_position;

    const PLAYER: u32 = 1;
    const HORSE: u32 = 2;
    const FROM: Vec3 = Vec3::new(-60.0, 0.0, 10.0);
    const GOAL: Vec3 = Vec3::new(-2.0, 0.0, 10.0);

    /// A house whose west wall is 40 long, at x = -20, and the player west of it.
    fn app() -> App {
        let (mut app, _) = app_with_deck(0.0, 0.0, true);
        spawn_flat_terrain(&mut app, 0.0);
        app.insert_resource(example_config())
            .init_resource::<Time>()
            .init_resource::<WorldOrigin>()
            .init_resource::<RiderState>()
            .init_resource::<NetworkEntities>()
            .init_resource::<PlayerCommands>()
            .init_resource::<PlayerDeath>()
            .init_resource::<WayAround>()
            .add_message::<PlayerMoveOrder>()
            .add_message::<AttackOrder>()
            .add_message::<PickupOrder>()
            .add_message::<CastRequest>()
            .add_message::<MovementResponse>()
            .add_systems(Update, (end_way, go_on).chain());
        let place = Transform::from_translation(FROM);
        app.world_mut().spawn((Player, NetworkId(PLAYER), place));
        app
    }

    /// The first walk of a click on [`GOAL`].
    fn click(app: &mut App) -> Vec3 {
        let click = |nav: NavMeshRaycast, mut set_out: SetOut, mut orders: MoveOrders| {
            let corner = set_out.to(GOAL, &nav);
            orders.go_to(corner);
        };
        app.world_mut().run_system_once(click).expect("a click");
        ordered(app).expect("a walk")
    }

    /// The walk that the next frame orders.
    fn ordered(app: &mut App) -> Option<Vec3> {
        app.update();
        let mut orders = app.world_mut().resource_mut::<Messages<PlayerMoveOrder>>();
        orders.drain().last().map(|order| order.0)
    }

    fn answer(app: &mut App, goal: Vec3) {
        let (region, x, y, z) = render_to_server_position(goal, &WorldOrigin::default());
        app.world_mut().write_message(MovementResponse {
            unique_id: PLAYER,
            has_destination: true,
            region,
            x: x.round() as i32,
            y: y.round() as i32,
            z: z.round() as i32,
            ..default()
        });
        app.world_mut()
            .resource_mut::<PlayerCommands>()
            .move_to(goal);
    }

    /// The player, or its mount, stops there.
    fn stops(app: &mut App, who: u32, at: Vec3) {
        let world = app.world_mut();
        world.resource_mut::<PlayerCommands>().stop();
        let who = world.resource::<NetworkEntities>().get(who).unwrap();
        world.get_mut::<Transform>(who).unwrap().translation = at;
    }

    #[test]
    fn one_walk_after_the_other_leads_to_the_goal() {
        let mut app = app();
        let mut corner = click(&mut app);
        assert_ne!(corner, GOAL, "the wall is in between");
        for _ in 0..5 {
            stops(&mut app, PLAYER, corner);
            assert_eq!(ordered(&mut app), None, "the server has not answered");
            answer(&mut app, corner);
            for _ in 0..2 {
                assert_eq!(ordered(&mut app), None, "it walks");
            }
            stops(&mut app, PLAYER, corner);
            let Some(next) = ordered(&mut app) else {
                break;
            };
            corner = next;
        }
        assert_eq!(corner, GOAL);
    }

    #[test]
    fn the_original_goes_straight() {
        let mut app = app();
        let mut config = app.world_mut().resource_mut::<ClientConfig>();
        config.input.walk_around = false;
        assert_eq!(click(&mut app), GOAL);
    }

    #[test]
    fn a_mount_goes_on_as_well() {
        use crate::plugins::net::entities::RemoteMovement;

        let mut app = app();
        let place = Transform::from_translation(FROM);
        let world = app.world_mut();
        let horse = (NetworkId(HORSE), place, NavLocation::Terrain);
        let horse = world.spawn((horse, RemoteMovement::default())).id();
        world.insert_resource(RiderState(Some(HORSE)));
        let corner = click(&mut app);
        let goes_to = |app: &mut App, goal| {
            let mut horse = app.world_mut().get_mut::<RemoteMovement>(horse).unwrap();
            horse.target = goal;
        };
        assert_eq!(ordered(&mut app), None, "it has not set off");
        goes_to(&mut app, Some(corner));
        assert_eq!(ordered(&mut app), None);
        goes_to(&mut app, None);
        stops(&mut app, HORSE, corner);
        assert!(ordered(&mut app).is_some());
    }

    #[test]
    fn whatever_else_happens_ends_the_way() {
        type Act = fn(&mut World);
        let acts: [(&str, bool, Act); 9] = [
            ("nothing", true, |_| ()),
            ("walks elsewhere", false, |world| {
                world.write_message(PlayerMoveOrder(Vec3::X));
            }),
            ("strikes", false, |world| {
                world.write_message(AttackOrder(Entity::PLACEHOLDER));
            }),
            ("picks up", false, |world| {
                world.write_message(PickupOrder(Entity::PLACEHOLDER));
            }),
            ("casts", false, |world| {
                world.write_message(CastRequest {
                    skill_id: 7,
                    target: None,
                });
            }),
            ("sits down", false, |world| {
                let player = world.resource::<NetworkEntities>().get(PLAYER).unwrap();
                world.entity_mut(player).insert(Posture::Sits);
            }),
            ("dies", false, |world| {
                world.resource_mut::<PlayerDeath>().dead = true;
            }),
            ("is led elsewhere", false, |world| {
                world.resource_mut::<PlayerCommands>().move_to(FROM);
            }),
            ("is stopped on its way", false, |world| {
                world.resource_mut::<PlayerCommands>().stop();
            }),
        ];
        for (what, goes_on, act) in acts {
            let mut app = app();
            let corner = click(&mut app);
            answer(&mut app, corner);
            app.update();
            act(app.world_mut());
            app.update();
            stops(&mut app, PLAYER, corner);
            app.world_mut()
                .resource_mut::<Messages<PlayerMoveOrder>>()
                .clear();
            assert_eq!(ordered(&mut app).is_some(), goes_on, "{what}");
        }
    }
}
