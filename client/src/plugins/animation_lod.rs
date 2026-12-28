//! Animation LOD (`graphics.animation_lod`): far rigs, and those at the back of
//! a crowd, re-pose every 2nd or 4th frame instead of every frame.
//!
//! Idea: Bevy's `animate_targets` samples every clip into every bone
//! `Transform` of every playing rig each frame, and a crowd of characters is
//! most of that work. Past the range where labels and hit numbers are read, a
//! character is a few dozen pixels tall and a pose a frame or three old is not
//! visible. Nor is it behind the hundred bodies that stand nearer. So such a
//! rig skips the *bone evaluation* on some frames, and nothing else:
//!
//! - its clock still runs every frame (`advance_animations`), so an attack or
//!   a death plays exactly on time and the next evaluated frame shows the pose
//!   for *now*, not a slowed-down one;
//! - every gameplay system sees the rig unchanged, because the skip lives
//!   only inside Bevy's own animation chain in `PostUpdate`: after the clock
//!   advanced, [`skip_far_poses`] leaves an empty `AnimationGraphHandle` on the
//!   rig (`animate_targets` gives up on a target without a graph), and right
//!   after `animate_targets` [`restore_skipped_poses`] puts the real one back.
//!   `Update` next frame finds every handle as it was. The handle is swapped in
//!   place: hundreds of rigs skip every frame, and taking the component off and
//!   on would move each of them between tables four times.
//!
//! The bones keep the pose they were last given, so a skipped frame draws
//! that pose. Rigs are staggered by entity index, so a crowd at one distance
//! spreads its evaluations over the frames rather than all landing on one.
//!
//! Near is what is near the camera or the local player. In a crowd the camera
//! has a hundred bodies closer to it than the player it looks at, and the mount
//! and wings of that one and whoever it fights are not to stutter.
//!
//! `AnimationCullExempt` is no reason not to skip a rig: it is about the handle
//! being there in `Update`, every character has it. A rig the
//! distance/off-screen gate has paused has no handle here to take.

use bevy::animation::graph::AnimationGraphHandle;
use bevy::animation::{advance_animations, animate_targets, AnimationPlayer};
use bevy::prelude::*;

use crate::commands::{AnimationLibrary, SkeletonBinding};
use crate::plugins::camera::{main_world_camera, WorldCameras};
use crate::plugins::player::Player;

/// How many bones are posed every frame, and how many at least every 2nd, the
/// nearest rigs first. A player has 43, so these are the nearest 46 players and
/// the 93 behind them. Starting values, not a measurement.
const FULL_RATE_BONES: usize = 2_000;
const HALF_RATE_BONES: usize = 6_000;

/// A rig's graph handle, held for the length of one skipped evaluation.
#[derive(Component, Default)]
pub struct SkippedPose(Option<AnimationGraphHandle>);

/// The rate tiers, read from `graphics.animation_lod` (see
/// [`crate::plugins::config::graphics::AnimationLodSettings`]).
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct AnimationLod {
    /// Every frame up to here. 0 turns the LOD off.
    pub full_rate_distance: f32,
    /// Every 2nd frame up to here, every 4th beyond.
    pub half_rate_distance: f32,
}

impl Default for AnimationLod {
    fn default() -> Self {
        let settings = crate::plugins::config::graphics::AnimationLodSettings::default();
        Self {
            full_rate_distance: settings.full_rate_distance,
            half_rate_distance: settings.half_rate_distance,
        }
    }
}

impl AnimationLod {
    /// Evaluate one frame in this many, at `distance` from the camera or the
    /// player, behind rigs with `nearer` bones between them.
    pub fn interval(&self, distance: f32, nearer: usize) -> u32 {
        let crowded = nearer >= HALF_RATE_BONES && !crate::plugins::camera::broken("tiers");
        if distance > self.half_rate_distance || crowded {
            4
        } else if distance > self.full_rate_distance || nearer >= FULL_RATE_BONES {
            2
        } else {
            1
        }
    }
}

/// Whether a rig with this stagger key evaluates on `frame`.
fn evaluates_on(frame: u32, key: u32, interval: u32) -> bool {
    frame.wrapping_add(key) % interval == 0
}

/// Takes the graph from every rig that is not due this frame, so
/// `animate_targets` leaves its bones alone. Runs after the clocks advanced.
#[allow(clippy::type_complexity)]
pub fn skip_far_poses(
    lod: Res<AnimationLod>,
    cameras: WorldCameras,
    mut roots: Query<
        (
            Entity,
            &GlobalTransform,
            Option<&SkeletonBinding>,
            &mut AnimationGraphHandle,
            &mut SkippedPose,
        ),
        With<AnimationPlayer>,
    >,
    players: Query<&GlobalTransform, With<Player>>,
    mut nearest: Local<Vec<(f32, Entity, usize)>>,
    mut frame: Local<u32>,
) {
    *frame = frame.wrapping_add(1);
    if lod.full_rate_distance <= 0.0 && !crate::plugins::camera::broken("off") {
        return;
    }
    let Some(camera) = main_world_camera(&cameras) else {
        return;
    };
    let eye = camera.translation();
    let player = players.iter().next().map_or(eye, |at| at.translation());
    nearest.clear();
    for (root, global, skeleton, ..) in &roots {
        let at = global.translation();
        let bones = skeleton.map_or(0, |skeleton| skeleton.bones.len());
        let near = if crate::plugins::camera::broken("player") {
            at.distance(eye)
        } else {
            at.distance(eye).min(at.distance(player))
        };
        nearest.push((near, root, bones));
    }
    nearest.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let mut nearer = 0;
    for &(distance, root, bones) in &*nearest {
        let interval = lod.interval(distance, nearer);
        nearer += bones;
        if evaluates_on(*frame, root.index_u32(), interval) {
            continue;
        }
        if let Ok((.., mut graph, mut skipped)) = roots.get_mut(root) {
            skipped.0 = Some(std::mem::take(graph.bypass_change_detection()));
        }
    }
}

/// Gives every rig skipped this frame its graph back.
pub fn restore_skipped_poses(mut rigs: Query<(&mut AnimationGraphHandle, &mut SkippedPose)>) {
    for (mut graph, mut skipped) in &mut rigs {
        if let Some(real) = skipped.bypass_change_detection().0.take() {
            *graph.bypass_change_detection() = real;
        }
    }
}

/// Mirrors `graphics.animation_lod` into [`AnimationLod`] (live).
fn apply_animation_lod(
    config: Option<Res<crate::plugins::config::ClientConfig>>,
    mut lod: ResMut<AnimationLod>,
) {
    let Some(config) = config.filter(|config| config.is_changed()) else {
        return;
    };
    let settings = &config.graphics.animation_lod;
    lod.set_if_neq(AnimationLod {
        full_rate_distance: settings.full_rate_distance,
        half_rate_distance: settings.half_rate_distance,
    });
}

pub struct AnimationLodPlugin;

impl Plugin for AnimationLodPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AnimationLod>()
            .register_required_components::<AnimationLibrary, SkippedPose>()
            .add_systems(Update, apply_animation_lod)
            .add_systems(
                PostUpdate,
                (
                    skip_far_poses
                        .after(advance_animations)
                        .before(animate_targets),
                    restore_skipped_poses.after(animate_targets),
                ),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::animation::animation_curves::AnimatableCurve;
    use bevy::animation::graph::AnimationGraph;
    use bevy::animation::{animated_field, AnimatedBy, AnimationClip, AnimationTargetId};
    use bevy::camera::RenderTarget;
    use bevy::curve::{FunctionCurve, Interval};
    use bevy::time::TimeUpdateStrategy;
    use bevy::window::WindowRef;
    use std::time::Duration;

    use crate::plugins::animation_culling::AnimationCullExempt;

    #[test]
    fn the_tiers_follow_the_distance_and_the_crowd() {
        let lod = AnimationLod {
            full_rate_distance: 600.0,
            half_rate_distance: 1200.0,
        };
        assert_eq!(lod.interval(0.0, 0), 1);
        assert_eq!(lod.interval(600.0, 0), 1);
        assert_eq!(lod.interval(600.1, 0), 2);
        assert_eq!(lod.interval(1200.0, 0), 2);
        assert_eq!(lod.interval(5000.0, 0), 4);

        assert_eq!(lod.interval(100.0, FULL_RATE_BONES - 1), 1);
        assert_eq!(lod.interval(100.0, FULL_RATE_BONES), 2);
        assert_eq!(lod.interval(100.0, HALF_RATE_BONES), 4);
        assert_eq!(lod.interval(5000.0, FULL_RATE_BONES), 4);
    }

    /// A rig evaluates exactly once per interval, and rigs with consecutive
    /// keys take turns instead of evaluating on the same frame.
    #[test]
    fn evaluations_are_spread_over_the_interval() {
        for interval in [1, 2, 4] {
            for key in 0..8 {
                let due = (0..interval * 3)
                    .filter(|&frame| evaluates_on(frame, key, interval))
                    .count();
                assert_eq!(due as u32, 3, "key {key}, interval {interval}");
            }
        }
        let due_on_frame_0 = (0..4).filter(|&key| evaluates_on(0, key, 4)).count();
        assert_eq!(due_on_frame_0, 1);
    }

    /// Bevy's own animation chain, a camera at the origin, and for each
    /// (distance, bones in its skeleton) a rig with one animated bone, which
    /// stands at the clip's time.
    fn stage(rigs: &[(f32, usize)]) -> (App, Vec<(Entity, Entity)>) {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::asset::AssetPlugin::default(),
            bevy::transform::TransformPlugin,
            bevy::animation::AnimationPlugin,
            AnimationLodPlugin,
        ))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            10,
        )));
        app.world_mut().spawn((
            Camera3d::default(),
            Camera::default(),
            RenderTarget::Window(WindowRef::Primary),
            Transform::default(),
        ));

        let bone_name = Name::new("bone");
        let target = AnimationTargetId::from_name(&bone_name);
        let mut clip = AnimationClip::default();
        clip.add_curve_to_target(
            target,
            AnimatableCurve::new(
                animated_field!(Transform::translation),
                FunctionCurve::new(Interval::new(0.0, 10.0).unwrap(), |t| Vec3::X * t),
            ),
        );
        let world = app.world_mut();
        let clip = world.resource_mut::<Assets<AnimationClip>>().add(clip);
        let (graph, node) = AnimationGraph::from_clip(clip);
        let graph = world.resource_mut::<Assets<AnimationGraph>>().add(graph);
        let rigs = rigs.iter().map(|&(distance, bones)| {
            let mut player = AnimationPlayer::default();
            player.play(node);
            let bones = (0..bones).map(|bone| (bone.to_string(), Entity::PLACEHOLDER));
            let rig = world
                .spawn((
                    player,
                    AnimationGraphHandle(graph.clone()),
                    AnimationLibrary {
                        entries: Vec::new(),
                    },
                    SkeletonBinding {
                        bones: bones.collect(),
                        bind_poses: Default::default(),
                    },
                    // as `drive_character_animation` leaves every character
                    AnimationCullExempt,
                    Transform::from_xyz(distance, 0.0, 0.0),
                ))
                .id();
            let bone = (
                bone_name.clone(),
                target,
                AnimatedBy(rig),
                Transform::default(),
                ChildOf(rig),
            );
            (rig, world.spawn(bone).id())
        });
        let rigs = rigs.collect();
        // let the graph thread and the first frames settle
        for _ in 0..4 {
            app.update();
        }
        (app, rigs)
    }

    /// How often each rig was posed in eight frames. Holds that a pose is one
    /// for now, and that the graph is back on the rig after every frame.
    fn poses(app: &mut App, rigs: &[(Entity, Entity)]) -> Vec<usize> {
        let at = |app: &App, bone| app.world().get::<Transform>(bone).unwrap().translation.x;
        let mut last: Vec<f32> = rigs.iter().map(|&(_, bone)| at(app, bone)).collect();
        let mut poses = vec![0; rigs.len()];
        for _ in 0..8 {
            app.update();
            for (i, &(rig, bone)) in rigs.iter().enumerate() {
                let graph = app.world().get::<AnimationGraphHandle>(rig).unwrap();
                assert_ne!(*graph, AnimationGraphHandle::default());
                let now = at(app, bone);
                if now != last[i] {
                    poses[i] += 1;
                    assert!((now - clock(app, rig)).abs() < 1e-4);
                }
                last[i] = now;
            }
        }
        poses
    }

    fn clock(app: &App, rig: Entity) -> f32 {
        let player = app.world().get::<AnimationPlayer>(rig).unwrap();
        let (_, animation) = player.playing_animations().next().unwrap();
        animation.seek_time()
    }

    /// A far rig's bone is re-posed on one frame in four, and its clock still
    /// advances every frame.
    #[test]
    fn a_far_rig_skips_poses_but_keeps_its_clock() {
        let (mut app, rigs) = stage(&[(5000.0, 1)]);
        let start = clock(&app, rigs[0].0);
        assert_eq!(poses(&mut app, &rigs), [2]);
        assert!((clock(&app, rigs[0].0) - start - 0.08).abs() < 1e-4);

        app.world_mut()
            .resource_mut::<AnimationLod>()
            .full_rate_distance = 0.0;
        assert_eq!(poses(&mut app, &rigs), [8], "0 turns it off");
    }

    /// In a crowd the nearest are posed every frame, those behind them every
    /// 2nd, and the rest every 4th.
    #[test]
    fn the_back_of_a_crowd_skips_poses() {
        let (mut app, rigs) = stage(&[
            (300.0, 43),
            (200.0, HALF_RATE_BONES - FULL_RATE_BONES),
            (100.0, FULL_RATE_BONES),
        ]);
        assert_eq!(poses(&mut app, &rigs), [2, 4, 8]);
    }

    /// The camera is in the crowd, the player on its mount behind it.
    #[test]
    fn what_is_by_the_player_is_posed_every_frame() {
        let (mut app, rigs) = stage(&[(300.0, 1), (100.0, FULL_RATE_BONES)]);
        assert_eq!(poses(&mut app, &rigs), [4, 8]);
        app.world_mut()
            .spawn((Player, Transform::from_xyz(300.0, 0.0, 0.0)));
        // its place in the world is known at the end of its first frame
        app.update();
        assert_eq!(poses(&mut app, &rigs), [8, 8]);
    }
}
