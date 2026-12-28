//! A leap (`'tele'`, the ghost walk): the skill goes out for the place on the ground under the
//! pointer, and the server answers with the one where it ends. Its caster runs there, faster than
//! anyone walks, rather than being there at once [F OpenVSRO, e404152d5].

use std::f32::consts::PI;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use packets::agent::ingame::{ActionKind, HitPosition};
use packets::agent::prelude::ObjectActionUpdate;

use super::{ActiveAttack, FaceTarget, TimedEffect};
use crate::assets::textdata::skilleffect::EffectPhase;
use crate::commands::SkeletonBinding;
use crate::plugins::cursor::GameCursorCamera;
use crate::plugins::dungeon::ActiveDungeon;
use crate::plugins::nav::NavMeshRaycast;
use crate::plugins::net::entities::NetworkEntities;
use crate::plugins::player::{Player, Thrown};
use crate::plugins::skills::status::spawn_emission;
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
pub struct Aim<'w, 's> {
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

/// Whoever leaps trails what its skill loops on the way (`WAIT`): lightning, for the ghost walk.
pub(super) fn trail_leaps(
    mut updates: MessageReader<ObjectActionUpdate>,
    net: Res<NetworkEntities>,
    tables: Res<Tables>,
    leaping: Query<(&Thrown, &Children)>,
    skeletons: Query<&SkeletonBinding>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for update in updates.read() {
        let ObjectActionUpdate::Success {
            source,
            skill_id,
            kind: ActionKind::Teleport { .. },
            ..
        } = update
        else {
            continue;
        };
        let leaps = net.get(*source).and_then(|who| leaping.get(who).ok());
        let skill = tables.skill_data.get(&(*skill_id as i32));
        let effects = skill.and_then(|row| tables.skill_effects.get(row.basic_group()?));
        let (Some((leap, children)), Some(effects)) = (leaps, effects) else {
            continue;
        };
        let Some(body) = children.iter().find(|child| skeletons.contains(*child)) else {
            continue;
        };
        let loops = effects.emissions.iter();
        for emission in loops.filter(|emission| emission.phase == EffectPhase::Wait) {
            spawn_emission(emission, body, &skeletons, &asset_server, &mut commands)
                .insert(TimedEffect::new(leap.left));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use bevy::app::TaskPoolPlugin;
    use bevy::asset::AssetPlugin;
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::assets::efp::JMXVEFF;
    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::assets::textdata::test_row;
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::textdata::{ClientSkillData, ClientSkillEffects};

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

    /// What the skill loops for its `WAIT` is on the bone it names, and nothing of another phase.
    #[test]
    fn who_leaps_trails_what_its_skill_loops() {
        let row = |width: usize, cells: &[(usize, &str)]| {
            let mut row = vec![""; width];
            for &(at, cell) in cells {
                row[at] = cell;
            }
            row.join("\t")
        };
        let effect = |phase, file| row(28, &[(1, "LEAP"), (2, phase), (18, file), (19, "Bip01")]);
        let sheet = [
            "#section\tskillaniset2".to_string(),
            row(27, &[(0, "1"), (2, "LEAP")]),
            "#section\tskilleffectset".to_string(),
            effect("READY", "swing.efp"),
            effect("WAIT", "lightning.efp"),
        ];
        let effects = parse_skilleffect(&sheet.join("\n")).expect("two sections of a sheet");
        let mut columns = vec!["0".to_string(); 119];
        (columns[1], columns[5]) = ("114".to_string(), "LEAP".to_string());

        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<JMXVEFF>()
            .add_message::<ObjectActionUpdate>()
            .init_resource::<NetworkEntities>()
            .insert_resource(Tables {
                skill_data: ClientSkillData::from_rows([(114, test_row(columns))]),
                skill_effects: ClientSkillEffects::from_table(effects),
                ..default()
            })
            .add_systems(Update, trail_leaps);
        let world = app.world_mut();
        let leap = Thrown {
            to: Vec3::ZERO,
            left: 0.5,
        };
        let who = world.spawn((NetworkId(7), leap)).id();
        let bone = world.spawn_empty().id();
        let body = SkeletonBinding {
            bones: HashMap::from([("Bip01".to_string(), bone)]),
            bind_poses: HashMap::new(),
        };
        world.spawn((body, ChildOf(who)));
        world.write_message(ObjectActionUpdate::Success {
            unknown: 0x3002,
            skill_id: 114,
            source: 7,
            instance: 1,
            target: 0,
            kind: ActionKind::Teleport {
                to: HitPosition {
                    region: 25000,
                    x: 1000,
                    y: 0,
                    z: 900,
                },
            },
        });
        app.update();
        let trail = app.world().get::<Children>(bone).expect("it trails");
        let names = trail
            .iter()
            .map(|effect| app.world().get::<Name>(effect).unwrap().as_str());
        assert_eq!(Vec::from_iter(names), ["skill effect: lightning.efp"]);
        assert!(app.world().get::<TimedEffect>(trail[0]).is_some());
    }
}
