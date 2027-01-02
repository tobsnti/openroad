//! A body comes into the world and leaves it softly: who comes into view is there after two
//! seconds, and who goes out of it, or has lain dead, is gone after one and a half
//! [F OpenVSRO, e404152d5].
//!
//! How much of a body is missing travels in the highest byte of the tag of its parts, and their
//! shaders leave out that share of the pixels. The parts keep the materials they share, so a crowd
//! that comes is drawn as fast as one that stands.

use bevy::ecs::system::SystemParam;
use bevy::mesh::MeshTag;
use bevy::prelude::*;

use crate::commands::SpawnedFromResource;
use crate::plugins::camera::{CameraRig, PlayerCamera};
use crate::plugins::config::ClientConfig;
use crate::plugins::net::entities::RemoteEntity;
use crate::plugins::player::Player;
use crate::plugins::skills::body::{BodyPart, MISSING};
use crate::scenes::in_playable_world;

const COME_SECS: f32 = 2.0;
const LEAVE_SECS: f32 = 1.5;
const THROUGH_SECS: f32 = 0.5;
/// Ours: how near the camera is to the middle of the own body when that begins to go, and when it
/// is gone. Between them and the nearest the wheel brings the camera is some room.
const TOO_NEAR: f32 = 8.0;
const INSIDE: f32 = 5.0;
/// From the feet to the eyes of a body of scale 1.
const EYES: f32 = 16.2;
/// How long [`SeeThrough`] takes from one share to another
/// [F OpenVSRO, e404152d5].
const THIN_SECS: f32 = 1.0;

/// The share of this one's body that is missing for as long as it is so, from 0
/// to 1.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct SeeThrough {
    goal: f32,
    now: f32,
    /// How much `now` changes in a second.
    pace: f32,
}

impl SeeThrough {
    /// That much is missing from the start.
    pub fn at(share: f32) -> Self {
        Self {
            goal: share,
            now: share,
            pace: 0.0,
        }
    }

    /// That much is missing after [`THIN_SECS`].
    pub fn go(&mut self, share: f32) {
        self.goal = share;
        self.pace = (share - self.now).abs() / THIN_SECS;
    }
}

/// The body of this one comes or goes.
#[derive(Component)]
struct Fade {
    timer: Timer,
    leaves: bool,
}

impl Fade {
    fn new(secs: f32, leaves: bool) -> Self {
        let timer = Timer::from_seconds(secs, TimerMode::Once);
        Self { timer, leaves }
    }

    /// The share of the body that is missing.
    fn missing(&self) -> f32 {
        if self.leaves {
            self.timer.fraction()
        } else {
            self.timer.fraction_remaining()
        }
    }
}

/// The parts of the bodies, whose tags say how much of them is missing.
#[derive(SystemParam)]
struct Parts<'w, 's> {
    children: Query<'w, 's, &'static Children>,
    tags: Query<'w, 's, Option<&'static mut MeshTag>, BodyPart>,
    commands: Commands<'w, 's>,
}

impl Parts<'_, '_> {
    fn leave_out(&mut self, who: Entity, share: f32) {
        let missing = u32::from((share * 255.0) as u8) << MISSING.trailing_zeros();
        for part in self.children.iter_descendants(who) {
            match self.tags.get_mut(part) {
                Ok(Some(mut tag)) => {
                    let tint = tag.value & !MISSING;
                    tag.set_if_neq(MeshTag::new(tint | missing));
                }
                Ok(None) => {
                    let tag = MeshTag::new(missing);
                    self.commands.entity(part).try_insert(tag);
                }
                Err(_) => {}
            }
        }
    }
}

/// The loader hangs a body on in `Update`: it is not there before the first picture of it.
pub(super) fn plugin(app: &mut App) {
    app.add_systems(PostUpdate, (begin_to_come, fade_bodies).chain());
    app.add_systems(
        PostUpdate,
        look_through_oneself
            // the camera has its place for this picture
            .after(TransformSystems::Propagate)
            .run_if(in_playable_world),
    );
    app.add_systems(PostUpdate, thin_bodies);
}

/// A depth prepass draws every pixel of a body, and where one is left out afterwards is a hole in
/// the world. With it bodies come and go at once.
fn can_fade(config: Option<Res<ClientConfig>>) -> bool {
    !config.is_some_and(|config| config.graphics.depth_prepass)
}

fn begin_to_come(
    came: Query<(Entity, &RemoteEntity), Added<RemoteEntity>>,
    config: Option<Res<ClientConfig>>,
    mut commands: Commands,
) {
    if !can_fade(config) {
        return;
    }
    for (who, _) in came.iter().filter(|(_, kind)| **kind != RemoteEntity::Item) {
        let fade = Fade::new(COME_SECS, false);
        commands.entity(who).try_insert(fade);
    }
}

/// Takes `who` out of the world as a despawn does, only that its body stays behind to fade away.
/// That is scenery: it has no id and no name, and no click meets it. What cannot fade is gone at
/// once.
#[allow(clippy::too_many_arguments)]
pub fn fade_away(
    In(who): In<Entity>,
    config: Option<Res<ClientConfig>>,
    leaving: Query<(&Transform, &Visibility, &Children)>,
    bodies: Query<(), With<SpawnedFromResource>>,
    children: Query<&Children>,
    parts: Query<(), BodyPart>,
    clickable: Query<(), With<Pickable>>,
    mut commands: Commands,
) {
    if let Ok((place, seen, below)) = leaving.get(who) {
        let bodies = below.iter().filter(|child| bodies.contains(*child));
        let bodies: Vec<Entity> = bodies.collect();
        let all = bodies.iter().flat_map(|it| children.iter_descendants(*it));
        let all: Vec<Entity> = all.collect();
        if can_fade(config) && all.iter().any(|part| parts.contains(*part)) {
            for part in all.iter().filter(|part| clickable.contains(**part)) {
                commands.entity(*part).remove::<Pickable>();
            }
            commands
                .spawn((Fade::new(LEAVE_SECS, true), *place, *seen))
                .add_children(&bodies);
        }
    }
    commands.entity(who).try_despawn();
}

/// Waits for a body that is still to come.
fn fade_bodies(
    time: Res<Time>,
    mut fading: Query<(Entity, &mut Fade, &Children)>,
    bodies: Query<(), With<SpawnedFromResource>>,
    mut parts: Parts,
) {
    for (who, mut fade, below) in &mut fading {
        if !below.iter().any(|child| bodies.contains(child)) {
            continue;
        }
        let over = fade.timer.tick(time.delta()).just_finished();
        if over && fade.leaves {
            parts.commands.entity(who).try_despawn();
            continue;
        }
        parts.leave_out(who, fade.missing());
        if over {
            parts.commands.entity(who).try_remove::<Fade>();
        }
    }
}

/// Every frame while something is missing, for parts load late.
fn thin_bodies(
    time: Res<Time>,
    config: Option<Res<ClientConfig>>,
    mut bodies: Query<(Entity, &mut SeeThrough)>,
    mut parts: Parts,
) {
    if bodies.is_empty() || !can_fade(config) {
        return;
    }
    for (who, mut body) in &mut bodies {
        if body.goal == 0.0 && body.now == 0.0 {
            continue;
        }
        let step = body.pace * time.delta_secs();
        body.now += (body.goal - body.now).clamp(-step, step);
        parts.leave_out(who, body.now);
    }
}

/// The camera that looks up from far below looks through the own character, but not through
/// what he rides [F OpenVSRO, e404152d5: CGInterface].
///
/// Ours: so does one that a wall pushes into the character, which would show him from inside.
/// That is at once, as the wall pushes at once.
fn look_through_oneself(
    time: Res<Time>,
    rig: Res<CameraRig>,
    config: Option<Res<ClientConfig>>,
    oneself: Query<(Entity, &GlobalTransform), With<Player>>,
    camera: Query<&GlobalTransform, With<PlayerCamera>>,
    mut parts: Parts,
    mut missing: Local<f32>,
    mut is_whole: Local<bool>,
) {
    let can_fade = can_fade(config);
    let through = rig.looks_through_oneself() && can_fade;
    let goal = if through { 1.0 } else { 0.0 };
    let step = time.delta_secs() / THROUGH_SECS;
    *missing += (goal - *missing).clamp(-step, step);
    let eye = camera.single().ok().filter(|_| can_fade);
    for (oneself, body) in &oneself {
        let near = eye.map_or(0.0, |eye| nearness(eye.translation(), body));
        let share = missing.max(near);
        // once more after the last of it, and then not in every frame
        if share > 0.0 || !*is_whole {
            parts.leave_out(oneself, share);
        }
        *is_whole = share == 0.0;
    }
}

/// From 0, where the whole `body` can be seen from `eye`, to 1, where that is inside it.
fn nearness(eye: Vec3, body: &GlobalTransform) -> f32 {
    let feet = body.translation();
    let height = EYES * body.scale().y;
    let middle = feet + Vec3::Y * (eye.y - feet.y).clamp(0.0, height);
    ((TOO_NEAR - eye.distance(middle)) / (TOO_NEAR - INSIDE)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::assets::bmt::rim::SroRimMaterial;

    const TINT: u32 = 0x0033_2211;

    /// Who has just come, and a part of its body.
    fn newcomer() -> (App, Entity, Entity) {
        let mut app = App::new();
        app.init_resource::<Time>()
            .add_systems(Update, (begin_to_come, fade_bodies).chain());
        let world = app.world_mut();
        let part = MeshMaterial3d::<SroRimMaterial>(Handle::default());
        let part = world.spawn((part, MeshTag::new(TINT))).id();
        let body = SpawnedFromResource(Handle::default());
        let body = world.spawn(body).add_child(part).id();
        let place = (Transform::from_xyz(1.0, 2.0, 3.0), Visibility::default());
        let who = world.spawn((RemoteEntity::Monster, place));
        let who = who.id();
        world.entity_mut(who).add_child(body);
        (app, who, part)
    }

    fn tag_after(app: &mut App, part: Entity, secs: f32) -> Option<u32> {
        let mut time = app.world_mut().resource_mut::<Time>();
        time.advance_by(Duration::from_secs_f32(secs));
        app.update();
        app.world().get::<MeshTag>(part).map(|tag| tag.value)
    }

    #[test]
    fn a_body_grows_see_through_in_a_second_and_whole_again() {
        let (mut app, who, part) = newcomer();
        app.world_mut().entity_mut(who).remove::<RemoteEntity>();
        app.world_mut().entity_mut(who).insert(SeeThrough::at(0.0));
        app.add_systems(Update, thin_bodies);
        assert_eq!(tag_after(&mut app, part, 0.5), Some(TINT));

        let mut go = |share: f32| {
            let mut body = app.world_mut().get_mut::<SeeThrough>(who).unwrap();
            body.go(share);
            [0.5, 0.75].map(|secs| tag_after(&mut app, part, secs).unwrap() >> 24)
        };
        assert_eq!(go(0.5), [63, 127]);
        assert_eq!(go(0.0), [63, 0]);
    }

    #[test]
    fn who_comes_is_there_after_two_seconds() {
        let (mut app, who, part) = newcomer();
        let tags = [0.5, 0.5, 1.0].map(|secs| tag_after(&mut app, part, secs));
        assert_eq!(tags, [0xBF33_2211, 0x7F33_2211, TINT].map(Some));
        assert!(!app.world().entity(who).contains::<Fade>());
    }

    #[test]
    fn who_leaves_is_gone_and_its_body_fades_where_it_was() {
        let (mut app, who, part) = newcomer();
        tag_after(&mut app, part, 2.0);
        let world = app.world_mut();
        world.run_system_cached_with(fade_away, who).unwrap();
        assert!(world.get_entity(who).is_err());
        let mut left = world.query_filtered::<&Transform, With<Fade>>();
        let place = left.single(world).unwrap().translation;
        assert_eq!(place, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(tag_after(&mut app, part, 0.75), Some(0x7F33_2211));
        assert_eq!(tag_after(&mut app, part, 0.75), None);
    }

    #[test]
    fn from_far_below_one_looks_through_oneself() {
        let (mut app, _, _) = newcomer();
        app.init_resource::<CameraRig>()
            .add_systems(Update, look_through_oneself);
        let world = app.world_mut();
        let part = MeshMaterial3d::<SroRimMaterial>(Handle::default());
        let part = world.spawn((part, MeshTag::new(TINT))).id();
        world
            .spawn((Player, GlobalTransform::default()))
            .add_child(part);
        let mut look = |pitch: f32| {
            app.world_mut().resource_mut::<CameraRig>().pitch = pitch;
            tag_after(&mut app, part, 0.25).unwrap()
        };
        assert_eq!(look(-0.8), TINT);
        assert_eq!([look(-1.0), look(-1.0)], [0x7F33_2211, 0xFF33_2211]);
        assert_eq!([look(-0.8), look(-0.8)], [0x7F33_2211, TINT]);
    }

    #[test]
    fn a_camera_inside_oneself_looks_through_oneself() {
        let (mut app, _, _) = newcomer();
        app.init_resource::<CameraRig>()
            .add_systems(Update, look_through_oneself);
        let world = app.world_mut();
        let part = MeshMaterial3d::<SroRimMaterial>(Handle::default());
        let part = world.spawn((part, MeshTag::new(TINT))).id();
        let feet = GlobalTransform::from_xyz(100.0, 0.0, 0.0);
        world.spawn((Player, feet)).add_child(part);
        let eye = world.spawn((PlayerCamera, feet)).id();
        // the wheel brings it as near as 10 to the eyes
        for (away, up, missing) in [
            (10.0, 16.2, 0x00),
            (6.5, 10.0, 0x7F),
            (2.0, 16.2, 0xFF),
            (0.0, 19.0, 0xFF),
            (6.5, 10.0, 0x7F),
            (40.0, 30.0, 0x00),
        ] {
            let at = GlobalTransform::from_xyz(100.0 + away, up, 0.0);
            app.world_mut().entity_mut(eye).insert(at);
            let tag = tag_after(&mut app, part, 0.01).unwrap();
            assert_eq!(tag, TINT | missing << 24, "{away} away, {up} up");
        }
    }

    #[test]
    fn who_has_no_body_yet_leaves_nothing_behind() {
        let (mut app, who, part) = newcomer();
        let world = app.world_mut();
        world.despawn(part);
        world.run_system_cached_with(fade_away, who).unwrap();
        assert!(world.get_entity(who).is_err());
        let mut left = world.query::<&Fade>();
        assert_eq!(left.iter(world).count(), 0);
    }
}
