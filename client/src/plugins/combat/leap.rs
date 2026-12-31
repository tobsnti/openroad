//! A leap: a skill that brings its caster to another place, and only the server says to which.
//! The ghost walk (`'tele'`) and the teleport (`'tel2'`) go out for the place on the ground under
//! the pointer, the charge (`'tel3'`) for a target. A teleport is over at once. On the other two
//! he runs, faster than anyone walks, and what his skill shows is left standing behind him all
//! along the way [F OpenVSRO, e404152d5].

use std::f32::consts::PI;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use packets::agent::ingame::{ActionKind, HitPosition};
use packets::agent::prelude::ObjectActionUpdate;

use super::{ActiveAttack, FaceTarget};
use crate::assets::textdata::skilldata::SkillDataRow;
use crate::assets::textdata::skilleffect::EffectPhase;
use crate::plugins::cursor::GameCursorCamera;
use crate::plugins::dungeon::ActiveDungeon;
use crate::plugins::nav::NavMeshRaycast;
use crate::plugins::net::character_info::MovementSpeed;
use crate::plugins::net::entities::NetworkEntities;
use crate::plugins::player::{Player, Thrown};
use crate::plugins::skills::cast::{resolve_online_swing, spawn_impact_effect, SkillSwing};
use crate::plugins::textdata::Tables;
use crate::plugins::world_origin::WorldOrigin;
use crate::scenes::game_scene::{server_position_to_sro, to_server_position};

/// Units a second that a body leaps [F OpenVSRO, e404152d5].
const SPEED: f32 = 500.0;

/// How far ahead of its caster a leap is for where the pointer is on no ground
/// [F OpenVSRO, e404152d5]. The server ends it where the skill reaches no further.
const AHEAD: f32 = 500.0;

/// After every so many units of a leap something is left standing [F OpenVSRO, e404152d5].
const APART: f32 = 20.0;

/// Whether the skill of `row` is a leap.
pub(crate) fn is_leap(row: &SkillDataRow) -> bool {
    is_for_a_place(row) || row.param("tel3").is_some()
}

fn is_for_a_place(row: &SkillDataRow) -> bool {
    ["tele", "tel2"].iter().any(|key| row.param(key).is_some())
}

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
    /// The place that a cast of `skill` is for, if it is a leap to one.
    pub fn place(&self, skill: u32) -> Option<HitPosition> {
        let row = self.tables.skill_data.get(&(skill as i32))?;
        is_for_a_place(row).then_some(())?;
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

/// What a leap leaves standing on its way.
#[derive(Component)]
pub(super) struct Trail {
    efp: String,
    /// So many units before the end of the leap the next one stands.
    next: f32,
}

/// Whoever leaps comes to where that ends, and is done with whom it fought unless it charges at
/// one. Whoever runs there is turned that way, and all that a ghost walk does goes on until then.
/// What the others do shows as with any other skill.
pub(super) fn run_leaps(
    mut updates: MessageReader<ObjectActionUpdate>,
    net: Res<NetworkEntities>,
    origin: Res<WorldOrigin>,
    tables: Res<Tables>,
    speeds: Query<&MovementSpeed>,
    mut active: ResMut<ActiveAttack>,
    mut bodies: Query<(&mut Transform, Has<Player>)>,
    mut swings: MessageWriter<SkillSwing>,
    mut commands: Commands,
) {
    for update in updates.read() {
        let ObjectActionUpdate::Success {
            source,
            skill_id,
            instance,
            target,
            kind: ActionKind::Leap { to, runs, damage },
            ..
        } = update
        else {
            continue;
        };
        let Some(body) = net.get(*source) else {
            continue;
        };
        let foe = net.get(*target).and_then(|foe| bodies.get(foe).ok());
        let foe = foe.map(|(place, _)| place.translation);
        let Ok((mut transform, own)) = bodies.get_mut(body) else {
            continue;
        };
        let to = server_position_to_sro(to.region, to.x as f32, to.y as f32, to.z as f32);
        let to = origin.to_render(to);
        let way = (to - transform.translation).xz().length();
        let left = if *runs { way / SPEED } else { 0.0 };
        commands.entity(body).try_insert(Thrown { to, left });
        if *target == 0 {
            commands.entity(body).try_remove::<FaceTarget>();
            if own {
                active.target = None;
            }
        }
        if !runs {
            continue;
        }
        // Who charges at one too near steps back from it, and still looks at it.
        let ahead = (foe.unwrap_or(to) - transform.translation).xz();
        if ahead != Vec2::ZERO {
            transform.rotation = Quat::from_rotation_y(ahead.x.atan2(ahead.y) + PI);
        }

        let Some(look) = resolve_online_swing(*skill_id, &tables.skill_data, &tables.skill_effects)
        else {
            continue;
        };
        if let Some(efp) = left_behind(&look.codename, damage.is_some(), &tables) {
            let next = way - APART;
            commands.entity(body).try_insert(Trail { efp, next });
        }
        if damage.is_some() {
            continue;
        }
        let mut swing = look.by(body, *skill_id, None);
        // It takes as long as the way does, whatever the tempo of its caster.
        let tempo = speeds.get(body).map_or(1.0, MovementSpeed::action_lasts);
        swing.charge_secs = left / tempo;
        swing.preparing_secs = 0.0;
        swing.instance = Some(*instance);
        swings.write(swing);
    }
}

/// What stands behind who runs with the skill of `codename`: that of the row which begins last
/// on the way, the lightning of the ghost walk. Who `strikes` is at that from the first step.
fn left_behind(codename: &str, strikes: bool, tables: &Tables) -> Option<String> {
    let mut rows = tables.skill_effects.get(codename)?.emissions.iter();
    let last = rows.rfind(|row| match row.phase {
        EffectPhase::Ready | EffectPhase::Wait => true,
        EffectPhase::Shot => strikes && row.start_event == 0,
        _ => false,
    })?;
    Some(last.efp_path.clone())
}

/// Behind whoever leaps one after the other is left standing, where he has just been.
pub(super) fn leave_trails(
    mut leaping: Query<(Entity, &Transform, &mut Trail, Option<&Thrown>)>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (who, place, mut trail, leap) in &mut leaping {
        let ahead = leap.map_or(0.0, |leap| leap.left.max(0.0) * SPEED);
        while trail.next > ahead {
            let behind = place.rotation * Vec3::Z * (trail.next - ahead);
            let at = place.translation + behind;
            let looks = place.rotation;
            spawn_impact_effect(&mut commands, &asset_server, &trail.efp, looks, at, 0.0);
            trail.next -= APART;
        }
        if leap.is_none() {
            commands.entity(who).try_remove::<Trail>();
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::TaskPoolPlugin;
    use bevy::asset::AssetPlugin;
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::ingame::DamageContent;

    use super::*;
    use crate::assets::efp::JMXVEFF;
    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::assets::textdata::test_row;
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::textdata::{ClientSkillData, ClientSkillEffects};

    const WALK: u32 = 114;
    const TELEPORT: u32 = 10619;
    const CHARGE: u32 = 8479;

    /// The tables of a ghost walk and a charge. The one sounds, runs with a clip of its own and
    /// has lightning on the way, and what a buff would have comes last in its sheet. The other
    /// burns until its hit, which has more to show.
    fn tables() -> Tables {
        let row = |width: usize, cells: &[(usize, &str)]| {
            let mut row = vec![""; width];
            for &(at, cell) in cells {
                row[at] = cell;
            }
            row.join("\t")
        };
        let effect =
            |look, phase, event, file| row(28, &[(1, look), (2, phase), (3, event), (18, file)]);
        let sheet = [
            "#section\tskillaniset2".to_string(),
            row(27, &[(0, "1"), (2, "WALK"), (8, "ANI_SKILL_7")]),
            row(27, &[(0, "1"), (2, "CHARGE"), (9, "ANI_SKILL_30")]),
            "#section\tskilleffectset".to_string(),
            effect("WALK", "READY", "0", "swing.efp"),
            effect("WALK", "WAIT", "0", "lightning.efp"),
            effect("WALK", "SHOT", "0", "there.efp"),
            effect("WALK", "ACT_L", "0", "buff.efp"),
            effect("CHARGE", "SHOT", "0", "fire.efp"),
            effect("CHARGE", "SHOT", "1", "hit.efp"),
        ];
        let effects = parse_skilleffect(&sheet.join("\n")).expect("two sections of a sheet");
        let skills = [(WALK, "WALK"), (CHARGE, "CHARGE")].map(|(id, look)| {
            let mut columns = vec!["0".to_string(); 119];
            (columns[1], columns[5]) = (id.to_string(), look.to_string());
            (id as i32, test_row(columns))
        });
        Tables {
            skill_data: ClientSkillData::from_rows(skills),
            skill_effects: ClientSkillEffects::from_table(effects),
            ..default()
        }
    }

    /// Someone who stands at x = 900 and is told of `skill`, which brings him to `x`: a charge at
    /// his foe, who stands at 1010. That one, where he goes, and what he shows for it.
    fn leaps(
        world: &mut World,
        speed: MovementSpeed,
        skill: u32,
        x: i32,
    ) -> (Entity, Vec3, Vec<SkillSwing>) {
        world.init_resource::<Messages<ObjectActionUpdate>>();
        world.init_resource::<Messages<SkillSwing>>();
        world.init_resource::<NetworkEntities>();
        world.init_resource::<ActiveAttack>();
        world.insert_resource(tables());
        let origin = WorldOrigin::default();
        let here = |x: f32| origin.to_render(server_position_to_sro(25000, x, 0.0, 900.0));
        let [start, there] = [900.0, 1010.0].map(|x| Transform::from_translation(here(x)));
        let foe = world.spawn((there, NetworkId(8))).id();
        let body = world
            .spawn((start, NetworkId(7), Player, FaceTarget(foe), speed))
            .id();
        let far = here(x as f32);
        world.insert_resource(origin);
        world.resource_mut::<ActiveAttack>().target = Some(foe);
        let to = HitPosition {
            region: 25000,
            x,
            y: 0,
            z: 900,
        };
        let damage = (skill == CHARGE).then(|| DamageContent {
            instance_count: 1,
            entities: Vec::new(),
        });
        world.write_message(ObjectActionUpdate::Success {
            unknown: 0x3002,
            skill_id: skill,
            source: 7,
            instance: 1,
            target: if damage.is_some() { 8 } else { 0 },
            kind: ActionKind::Leap {
                to,
                runs: skill != TELEPORT,
                damage,
            },
        });
        world.run_system_once(run_leaps).unwrap();
        let mut swings = world.resource_mut::<Messages<SkillSwing>>();
        (body, far, swings.drain().collect())
    }

    #[test]
    fn who_leaps_runs_there_and_fights_nobody_any_more() {
        let mut world = World::new();
        let (who, far, _) = leaps(&mut world, MovementSpeed::DEFAULT, WALK, 1000);
        let body = world.entity(who);
        let leap = body.get::<Thrown>().expect("it runs");
        assert_eq!((leap.to, leap.left), (far, 0.2));
        let ahead = body.get::<Transform>().unwrap();
        let way = (far - ahead.translation).normalize();
        assert!((ahead.rotation * Vec3::NEG_Z).abs_diff_eq(way, 1e-4));
        assert!(!body.contains::<FaceTarget>());
        assert_eq!(world.resource::<ActiveAttack>().target, None);
    }

    /// He turns nowhere on his way, for there is none.
    #[test]
    fn who_teleports_is_there_at_once() {
        let mut world = World::new();
        let (who, far, swings) = leaps(&mut world, MovementSpeed::DEFAULT, TELEPORT, 1000);
        let body = world.entity(who);
        let leap = body.get::<Thrown>().expect("he is brought there");
        assert_eq!((leap.to, leap.left), (far, 0.0));
        assert_eq!(body.get::<Transform>().unwrap().rotation, Quat::IDENTITY);
        assert!(!body.contains::<FaceTarget>() && !body.contains::<Trail>());
        assert_eq!(world.resource::<ActiveAttack>().target, None);
        assert!(swings.is_empty());
    }

    /// He looks at his foe, be it that he steps back from it, and fights on. What shows of his
    /// skill is for whoever shows the hit.
    #[test]
    fn who_charges_runs_to_his_foe_and_fights_on() {
        for (x, secs) in [(1000, 0.2), (895, 0.01)] {
            let mut world = World::new();
            let (who, far, swings) = leaps(&mut world, MovementSpeed::DEFAULT, CHARGE, x);
            let foe = world.resource::<ActiveAttack>().target.expect("he fights");
            let ahead = world.get::<Transform>(foe).unwrap().translation;
            let body = world.entity(who);
            let leap = body.get::<Thrown>().expect("he runs");
            assert!(leap.to == far && (leap.left - secs).abs() < 1e-4);
            assert_eq!(body.get::<FaceTarget>().map(|at| at.0), Some(foe));
            let place = body.get::<Transform>().unwrap();
            let way = (ahead - place.translation).normalize();
            assert!((place.rotation * Vec3::NEG_Z).abs_diff_eq(way, 1e-4));
            assert!(swings.is_empty());
        }
    }

    /// The clip of the way, and all that belongs to it, takes as long as the way.
    #[test]
    fn who_leaps_shows_his_skill_until_he_is_there() {
        for tempo in [1.0, 2.0] {
            let mut world = World::new();
            let speed = MovementSpeed {
                hwan: 100.0 * tempo,
                ..MovementSpeed::DEFAULT
            };
            let lasts = speed.action_lasts();
            let (who, _, swings) = leaps(&mut world, speed, WALK, 1000);
            let [swing] = &swings[..] else {
                panic!("one cast, not {}", swings.len());
            };
            assert_eq!((swing.owner, swing.instance), (who, Some(1)));
            assert!((swing.charge_secs * lasts - 0.2).abs() < 1e-6);
            assert_eq!(swing.preparing_secs, 0.0);
            assert!(swing.wait_anim_type.is_some());
        }
    }

    /// The lightning of the way, or the fire of a charge, stands at every 20 units of it, however
    /// far a frame reaches, and none where it ends.
    #[test]
    fn who_runs_leaves_one_standing_after_every_part_of_his_way() {
        stand_on_the_way(WALK, "skill impact: lightning.efp");
        stand_on_the_way(CHARGE, "skill impact: fire.efp");
    }

    fn stand_on_the_way(skill: u32, trail: &str) {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<JMXVEFF>()
            .add_systems(Update, leave_trails);
        let (who, far, _) = leaps(app.world_mut(), MovementSpeed::DEFAULT, skill, 1000);
        let start = app.world().get::<Transform>(who).unwrap().translation;
        let stand = |app: &mut App, gone: f32| {
            let mut body = app.world_mut().entity_mut(who);
            body.get_mut::<Transform>().unwrap().translation = start.lerp(far, gone);
            if gone < 1.0 {
                body.get_mut::<Thrown>().unwrap().left = 0.2 * (1.0 - gone);
            } else {
                body.remove::<Thrown>();
            }
            app.update();
            let mut all = app.world_mut().query::<(&Name, &Transform)>();
            let mut ways = Vec::new();
            for (name, place) in all.iter(app.world()) {
                assert_eq!(name.as_str(), trail);
                ways.push(place.translation.distance(start).round() as i32);
            }
            ways.sort();
            ways
        };
        assert!(stand(&mut app, 0.1).is_empty());
        assert_eq!(stand(&mut app, 0.5), [20, 40]);
        assert_eq!(stand(&mut app, 1.0), [20, 40, 60, 80]);
        assert!(!app.world().entity(who).contains::<Trail>());
    }
}
