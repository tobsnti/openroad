//! A leap (`'tele'`, the ghost walk): the skill goes out for the place on the ground under the
//! pointer, and the server answers with the one where it ends. Its caster runs there, faster than
//! anyone walks, rather than being there at once [F OpenVSRO, e404152d5].

use std::f32::consts::PI;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use packets::agent::ingame::{ActionKind, HitPosition};
use packets::agent::prelude::ObjectActionUpdate;

use super::{ActiveAttack, FaceTarget};
use crate::plugins::cursor::GameCursorCamera;
use crate::plugins::dungeon::ActiveDungeon;
use crate::plugins::nav::NavMeshRaycast;
use crate::plugins::net::entities::NetworkEntities;
use crate::plugins::player::{Player, Thrown};
use crate::plugins::textdata::Tables;
use crate::plugins::world_origin::WorldOrigin;
use crate::scenes::game_scene::{server_position_to_sro, to_server_position};

/// Units a second that a body leaps [F OpenVSRO, e404152d5].
const SPEED: f32 = 500.0;

/// How far ahead of its caster a leap is for where the pointer is on no ground
/// [F OpenVSRO, e404152d5]. The server ends it where the skill reaches no further.
const AHEAD: f32 = 500.0;

/// What a leap is aimed with.
#[derive(SystemParam)]
pub(super) struct Aim<'w, 's> {
    tables: Res<'w, Tables>,
    cameras: Query<'w, 's, &'static GameCursorCamera>,
    ground: NavMeshRaycast<'w, 's>,
    players: Query<'w, 's, &'static Transform, With<Player>>,
    origin: Res<'w, WorldOrigin>,
    dungeon: Option<Res<'w, ActiveDungeon>>,
}

impl Aim<'_, '_> {
    /// The place that a cast of `skill` is for, if it is a leap.
    pub fn place(&self, skill: u32) -> Option<HitPosition> {
        self.tables.skill_data.get(&(skill as i32))?.param("tele")?;
        let ray = self.cameras.iter().find_map(|camera| camera.cursor_ray)?;
        let goal = match self.ground.cast(&ray) {
            Some(hit) => hit.point,
            None => {
                let way = ray.direction.with_y(0.0).normalize_or_zero();
                self.players.single().ok()?.translation + way * AHEAD
            }
        };
        let (region, x, y, z) = to_server_position(goal, &self.origin, self.dungeon.as_deref());
        let [x, y, z] = [x, y, z].map(|at| at.round() as i32);
        Some(HitPosition { region, x, y, z })
    }
}

/// Whoever leaps runs to where that ends, turned that way, and is done with whom it fought.
pub(super) fn run_leaps(
    mut updates: MessageReader<ObjectActionUpdate>,
    net: Res<NetworkEntities>,
    origin: Res<WorldOrigin>,
    mut active: ResMut<ActiveAttack>,
    mut bodies: Query<(&mut Transform, Has<Player>)>,
    mut commands: Commands,
) {
    for update in updates.read() {
        let ObjectActionUpdate::Success {
            source,
            kind: ActionKind::Teleport { to },
            ..
        } = update
        else {
            continue;
        };
        let Some(body) = net.get(*source) else {
            continue;
        };
        let Ok((mut transform, own)) = bodies.get_mut(body) else {
            continue;
        };
        let to = server_position_to_sro(to.region, to.x as f32, to.y as f32, to.z as f32);
        let to = origin.to_render(to);
        let way = (to - transform.translation).xz();
        if way != Vec2::ZERO {
            transform.rotation = Quat::from_rotation_y(way.x.atan2(way.y) + PI);
        }
        if own {
            active.target = None;
        }
        commands
            .entity(body)
            .try_remove::<FaceTarget>()
            .try_insert(Thrown {
                to,
                left: way.length() / SPEED,
            });
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::plugins::net::entities::NetworkId;

    #[test]
    fn who_leaps_runs_there_and_fights_nobody_any_more() {
        let mut world = World::new();
        world.init_resource::<Messages<ObjectActionUpdate>>();
        world.init_resource::<NetworkEntities>();
        let origin = WorldOrigin::default();
        let here = |x: f32| origin.to_render(server_position_to_sro(25000, x, 0.0, 900.0));
        let start = Transform::from_translation(here(900.0));
        let foe = world.spawn_empty().id();
        let body = (start, NetworkId(7), Player, FaceTarget(foe));
        let body = world.spawn(body).id();
        let far = here(1000.0);
        world.insert_resource(origin);
        world.insert_resource(ActiveAttack {
            target: Some(foe),
            ..default()
        });
        let to = HitPosition {
            region: 25000,
            x: 1000,
            y: 0,
            z: 900,
        };
        world.write_message(ObjectActionUpdate::Success {
            unknown: 0x3002,
            skill_id: 114,
            source: 7,
            instance: 1,
            target: 0,
            kind: ActionKind::Teleport { to },
        });
        world.run_system_once(run_leaps).unwrap();
        let body = world.entity(body);
        let leaps = body.get::<Thrown>().expect("it runs");
        assert_eq!((leaps.to, leaps.left), (far, 0.2));
        let ahead = body.get::<Transform>().unwrap().rotation * Vec3::NEG_Z;
        assert!(ahead.abs_diff_eq((far - start.translation).normalize(), 1e-4));
        assert!(!body.contains::<FaceTarget>());
        assert_eq!(world.resource::<ActiveAttack>().target, None);
    }
}
