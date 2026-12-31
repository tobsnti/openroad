//! Who strikes at somebody above or below him bends his upper body that way: an archer aims up
//! at who stands on a hill [F OpenVSRO, e404152d5: CIDecoSkill, CCompoundObj::SetNodeRotation].

use bevy::ecs::change_detection::Tick;
use bevy::ecs::entity::EntityHashMap;
use bevy::prelude::*;

use super::cast::SkillSwingStarted;
use super::flight::Place;
use super::show::Bodies;
use crate::assets::textdata::skilleffect::SkillEntry;
use crate::commands::{Bone, SkeletonBinding};
use crate::plugins::player::OneShotAttack;
use crate::plugins::textdata::Tables;

/// No clip moves this bone.
const SPINE: &str = "Spine_Base";
/// Up and down, in radians.
const FURTHEST: f32 = 30f32.to_radians();
/// In radians a second.
const SPEED: f32 = 100f32.to_radians();
/// Nobody bends at who is this near.
const NEAR: f32 = 15.0;

/// A body that bends, or straightens up again.
pub(super) struct Bent {
    spine: Entity,
    /// How its spine is turned while it stands straight.
    straight: Quat,
    /// How far it is bent about each axis of its spine, and is to be, in radians.
    now: Vec3,
    to: Vec3,
    aim: Option<Aim>,
}

struct Aim {
    caster: Entity,
    target: Entity,
    /// About this axis of his spine the caster bends up.
    up: Vec3,
    /// How much higher over the feet the target is hit than what flies at it begins.
    higher: f32,
    /// When the clip of the skill began: the next one is another.
    clip: Tick,
    /// Until the last blow of the skill.
    left: Timer,
}

impl Aim {
    fn new(
        cast: &SkillSwingStarted,
        skill: &SkillEntry,
        clip: Tick,
        bodies: &Bodies,
        places: &Query<&GlobalTransform>,
    ) -> Option<Self> {
        let caster = cast.owner;
        let target = cast.target.filter(|&target| target != caster)?;
        let over_feet = |who: Entity, place: Place| {
            Some(place.now(places)?.y - places.get(who).ok()?.translation().y)
        };
        let mut rows = skill.emissions.iter();
        let flies = rows.rfind(|row| row.act_type.starts_with("AT_MOV"));
        let higher = flies.and_then(|row| {
            let from = bodies.place(caster, &row.start_bone, row.start_offset);
            Some(over_feet(target, bodies.aim(target, row))? - over_feet(caster, from)?)
        });
        let last = cast.charge_secs + cast.hit_times.last()?;
        Some(Self {
            caster,
            target,
            up: skill.aniset.bends?,
            higher: higher.unwrap_or(0.0),
            clip,
            left: Timer::from_seconds(last, TimerMode::Once),
        })
    }
}

/// How far up one bends at what is so far off.
fn bend(off: Vec3) -> f32 {
    let far = off.xz().length();
    if far <= NEAR {
        return 0.0;
    }
    (off.y / far).atan().clamp(-FURTHEST, FURTHEST)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn bend_at_targets(
    time: Res<Time>,
    mut casts: MessageReader<SkillSwingStarted>,
    mut bent: Local<EntityHashMap<Bent>>,
    tables: Res<Tables>,
    bodies: Bodies,
    skeletons: Query<&SkeletonBinding>,
    clips: Query<Ref<OneShotAttack>>,
    places: Query<&GlobalTransform>,
    mut bones: Query<&mut Transform, With<Bone>>,
) {
    for cast in casts.read() {
        let aim = || {
            let skill = tables.skill_effects.get(&cast.codename)?;
            let clip = clips.get(cast.wrapper).ok()?.last_changed();
            Aim::new(cast, skill, clip, &bodies, &places)
        };
        let straight = || {
            let &spine = skeletons.get(cast.wrapper).ok()?.bones.get(SPINE)?;
            Some(Bent {
                spine,
                straight: bones.get(spine).ok()?.rotation,
                now: Vec3::ZERO,
                to: Vec3::ZERO,
                aim: None,
            })
        };
        if let (Some(aim), Some(straight)) = (aim(), straight()) {
            bent.entry(cast.wrapper).or_insert(straight).aim = Some(aim);
        }
    }

    let step = Vec3::splat(SPEED * time.delta_secs());
    bent.retain(|&body, bent| {
        let Ok(mut spine) = bones.get_mut(bent.spine) else {
            return false;
        };
        bent.aim.take_if(|aim| {
            let clip = clips.get(body);
            let goes_on = clip.is_ok_and(|clip| clip.last_changed() == aim.clip);
            !goes_on || aim.left.tick(time.delta()).is_finished()
        });
        match &bent.aim {
            None => bent.to = Vec3::ZERO,
            Some(aim) => {
                if let Ok([caster, target]) = places.get_many([aim.caster, aim.target]) {
                    let off = target.translation() - caster.translation();
                    bent.to = aim.up * bend(off + Vec3::Y * aim.higher);
                }
            }
        }
        bent.now += (bent.to - bent.now).clamp(-step, step);
        let turned = Quat::from_scaled_axis(bent.now) * bent.straight;
        if spine.rotation != turned {
            spine.rotation = turned;
        }
        bent.aim.is_some() || bent.now != Vec3::ZERO
    });
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::plugins::player::ClipPriority;
    use crate::plugins::textdata::ClientSkillEffects;

    const SHOT: &str = "SKILL_CH_BOW_BASE";

    /// An archer with his hand 5 over his feet, who hits his target 10 over its feet.
    struct Range {
        app: App,
        archer: Entity,
        body: Entity,
        spine: Entity,
        straight: Quat,
        target: Entity,
    }

    impl Range {
        fn new(turns: &str, target: Vec3) -> Self {
            let mut set = [""; 27];
            (set[0], set[2], set[24]) = ("1", SHOT, turns);
            let mut arrow = [""; 28];
            (arrow[1], arrow[2], arrow[3]) = (SHOT, "SHOT", "1");
            (arrow[13], arrow[18]) = ("AT_MOV_1TAR", "arrow.bsr");
            (arrow[19], arrow[22]) = ("Hand", "0,10,0");
            let sheet = [
                "#section\tskillaniset2",
                &set.join("\t"),
                "#section\tskilleffectset",
                &arrow.join("\t"),
            ];
            let sheet = sheet.join("\n");
            let effects = parse_skilleffect(&sheet).expect("two sections of a sheet");
            let mut app = App::new();
            app.init_resource::<Time>()
                .add_message::<SkillSwingStarted>()
                .insert_resource(Tables {
                    skill_effects: ClientSkillEffects::from_table(effects),
                    ..default()
                })
                .add_systems(Update, bend_at_targets);

            let world = app.world_mut();
            let straight = Quat::from_rotation_x(0.5);
            let spine = Transform::from_rotation(straight);
            let spine = world.spawn((Bone, spine)).id();
            let hand = world.spawn(GlobalTransform::from_xyz(0.0, 5.0, 0.0)).id();
            let skeleton = SkeletonBinding {
                bones: [(SPINE.to_string(), spine), ("Hand".to_string(), hand)]
                    .into_iter()
                    .collect(),
                bind_poses: default(),
            };
            let archer = world.spawn(GlobalTransform::default()).id();
            let body = (skeleton, GlobalTransform::default(), ChildOf(archer));
            let body = world.spawn(body).id();
            let target = world.spawn(GlobalTransform::from_translation(target)).id();
            Self {
                app,
                archer,
                body,
                spine,
                straight,
                target,
            }
        }

        /// His arrow goes off 0.45 seconds later.
        fn shoot(&mut self) {
            let world = self.app.world_mut();
            let clip = OneShotAttack(ClipPriority::Action);
            world.entity_mut(self.body).insert(clip);
            world.write_message(SkillSwingStarted {
                owner: self.archer,
                wrapper: self.body,
                skill_id: None,
                codename: SHOT.into(),
                anim_type: None,
                charge_secs: 0.25,
                hit_times: vec![0.2],
                duration_secs: 1.0,
                waits: false,
                target: Some(self.target),
                flying_speed: None,
                instance: None,
                flight_secs: 0.0,
            });
        }

        /// Whether he is bent about `up` as far as `degrees` say, each after a tenth of a second.
        fn assert_bends(&mut self, up: Vec3, degrees: &[f32]) {
            for (tenth, &degrees) in degrees.iter().enumerate() {
                let mut time = self.app.world_mut().resource_mut::<Time>();
                time.advance_by(Duration::from_millis(100));
                self.app.update();
                let spine = self.app.world().get::<Transform>(self.spine).unwrap();
                let turn = spine.rotation * self.straight.inverse();
                let bent = turn.to_scaled_axis() / 1f32.to_radians();
                let wanted = up * degrees;
                assert!(bent.distance(wanted) < 0.01, "{tenth}: {bent} {wanted}");
            }
        }
    }

    const ON_A_HILL: Vec3 = Vec3::new(100.0, 95.0, 0.0);

    #[test]
    fn an_archer_bends_at_his_target_until_his_arrow_is_off() {
        let in_a_hole = Vec3::new(100.0, -105.0, 0.0);
        let on_level_ground = Vec3::new(0.0, 0.0, 20.0);
        let on_a_wall_beside_him = Vec3::new(15.0, 95.0, 0.0);
        let up = [10.0, 20.0, 30.0, 30.0, 20.0, 10.0, 0.0];
        let level = [10.0, 14.04, 14.04, 14.04, 4.04, 0.0, 0.0];
        for (turns, target, axis, degrees) in [
            ("Roll", ON_A_HILL, Vec3::NEG_Z, up),
            ("RollR", in_a_hole, Vec3::NEG_Z, up),
            ("Yaw", on_level_ground, Vec3::Y, level),
            ("Yaw", on_a_wall_beside_him, Vec3::Y, [0.0; 7]),
        ] {
            let mut range = Range::new(turns, target);
            range.shoot();
            range.assert_bends(axis, &degrees);
        }
    }

    #[test]
    fn who_is_struck_down_straightens_up_and_his_next_shot_bends_him_on_from_there() {
        let mut range = Range::new("Roll", ON_A_HILL);
        range.shoot();
        range.assert_bends(Vec3::NEG_Z, &[10.0, 20.0]);
        let mut body = range.app.world_mut().entity_mut(range.body);
        body.remove::<OneShotAttack>();
        range.assert_bends(Vec3::NEG_Z, &[10.0]);
        range.shoot();
        let degrees = [20.0, 30.0, 30.0, 30.0, 20.0, 10.0, 0.0];
        range.assert_bends(Vec3::NEG_Z, &degrees);
    }
}
