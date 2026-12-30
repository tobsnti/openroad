//! A body comes into the world and leaves it softly: who comes into view is there after two
//! seconds, and who goes out of it, or has lain dead, is gone after one and a half
//! [F OpenVSRO, e404152d5].
//!
//! How much of a body is missing travels in the highest byte of the tag of its parts, and their
//! shaders leave out that share of the pixels. The parts keep the materials they share, so a crowd
//! that comes is drawn as fast as one that stands.

use bevy::mesh::MeshTag;
use bevy::prelude::*;

use crate::commands::SpawnedFromResource;
use crate::plugins::config::ClientConfig;
use crate::plugins::net::entities::RemoteEntity;
use crate::plugins::skills::status::{BodyPart, MISSING};

const COME_SECS: f32 = 2.0;
const LEAVE_SECS: f32 = 1.5;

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

    /// The share of the body that is missing, as the byte of a tag.
    fn missing(&self) -> u32 {
        let share = if self.leaves {
            self.timer.fraction()
        } else {
            self.timer.fraction_remaining()
        };
        u32::from((share * 255.0) as u8) << MISSING.trailing_zeros()
    }
}

/// The loader hangs a body on in `Update`: it is not there before the first picture of it.
pub(super) fn plugin(app: &mut App) {
    app.add_systems(PostUpdate, (begin_to_come, fade_bodies).chain());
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
    children: Query<&Children>,
    mut parts: Query<Option<&mut MeshTag>, BodyPart>,
    mut commands: Commands,
) {
    for (who, mut fade, below) in &mut fading {
        if !below.iter().any(|child| bodies.contains(child)) {
            continue;
        }
        let over = fade.timer.tick(time.delta()).just_finished();
        if over && fade.leaves {
            commands.entity(who).try_despawn();
            continue;
        }
        let missing = fade.missing();
        for part in children.iter_descendants(who) {
            match parts.get_mut(part) {
                Ok(Some(mut tag)) => {
                    let tint = tag.value & !MISSING;
                    tag.set_if_neq(MeshTag::new(tint | missing));
                }
                Ok(None) => {
                    commands.entity(part).try_insert(MeshTag::new(missing));
                }
                Err(_) => {}
            }
        }
        if over {
            commands.entity(who).try_remove::<Fade>();
        }
    }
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
