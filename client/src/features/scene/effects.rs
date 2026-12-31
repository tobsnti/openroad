//! The effects of a scene: in the world, on the bones of a figure, and those of a skill that one
//! figure casts on another [F OpenVSRO, e404152d5: CGScript].

use bevy::prelude::*;
use sro_formats::scene_script::Step;

use super::cast::{Figures, Performs};
use super::{file_path, here, Cue, OfScene, Playing};
use crate::assets::efp::JMXVEFF;
use crate::commands::SkeletonBinding;
use crate::plugins::effects::components::OneShotEffect;
use crate::plugins::effects::spawn::{DelayedEffect, EffectCommandsExt};
use crate::plugins::skills::cast::SkillSwingStarted;
use crate::plugins::world_origin::WorldOrigin;
use crate::scenes::game_scene::facing;
use crate::util::mesh::mirrored;

pub(super) fn plugin(app: &mut App) {
    let systems = (show, light).chain().after(Performs);
    app.add_systems(Update, systems.run_if(resource_exists::<Playing>));
}

/// An effect on a bone of a figure, until the scene says otherwise. It waits until the figure
/// has a body.
#[derive(Component)]
struct Glow {
    figure: Entity,
    bone: String,
    effect: Handle<JMXVEFF>,
}

type Bodies<'w, 's> = Query<'w, 's, (Entity, &'static ChildOf, &'static SkeletonBinding)>;

/// The body of a figure. What it holds has bones too, but hangs on those of the body.
fn body_of<'a>(figure: Entity, bodies: &'a Bodies) -> Option<(Entity, &'a SkeletonBinding)> {
    let (body, _, skeleton) = bodies.iter().find(|(_, of, _)| of.parent() == figure)?;
    Some((body, skeleton))
}

#[allow(clippy::too_many_arguments)]
fn show(
    mut cues: MessageReader<Cue>,
    figures: Res<Figures>,
    origin: Res<WorldOrigin>,
    asset_server: Res<AssetServer>,
    glows: Query<(Entity, &Glow)>,
    bodies: Bodies,
    mut casts: MessageWriter<SkillSwingStarted>,
    mut commands: Commands,
) {
    let load = |file: &str| asset_server.load(format!("particles://{}", file_path(file)));
    let figure = |name: &String| figures.named.get(name).copied();
    for Cue(step) in cues.read() {
        match step {
            Step::Effect {
                effect,
                at,
                heading,
                size,
                again,
            } => {
                let place = Transform {
                    translation: here(*at, &origin),
                    rotation: facing(*heading),
                    scale: Vec3::splat(*size),
                };
                let effect = commands.spawn_effect(load(effect), mirrored(place), None);
                let mut effect = commands.entity(effect);
                effect.insert(OfScene);
                if !again {
                    effect.insert(OneShotEffect);
                }
            }
            Step::Glow {
                name,
                effect,
                bone,
                off,
                size,
            } => {
                if let Some(figure) = figure(name) {
                    let glow = Glow {
                        figure,
                        bone: bone.clone(),
                        effect: load(effect),
                    };
                    let place = Transform::from_translation(*off).with_scale(Vec3::splat(*size));
                    commands.spawn((glow, OfScene, place, Visibility::Inherited));
                }
            }
            Step::GlowGone(name) => {
                let gone = figure(name);
                for (glow, _) in glows.iter().filter(|(_, glow)| Some(glow.figure) == gone) {
                    commands.entity(glow).despawn();
                }
            }
            Step::Cast { from, to, skill } => {
                let Some(owner) = figure(from) else {
                    continue;
                };
                if let Some((wrapper, _)) = body_of(owner, &bodies) {
                    casts.write(SkillSwingStarted {
                        owner,
                        wrapper,
                        skill_id: None,
                        codename: skill.clone(),
                        anim_type: None,
                        charge_secs: 0.0,
                        hit_times: Vec::new(),
                        duration_secs: 0.0,
                        waits: false,
                        target: figure(to),
                        flying_speed: None,
                        instance: None,
                        flight_secs: 0.0,
                    });
                }
            }
            _ => {}
        }
    }
}

fn light(
    waiting: Query<(Entity, &Glow), Without<ChildOf>>,
    bodies: Bodies,
    mut commands: Commands,
) {
    for (entity, glow) in &waiting {
        let Some((body, skeleton)) = body_of(glow.figure, &bodies) else {
            continue;
        };
        // The scenes write "BIP01" where the skeletons have "Bip01".
        let mut bones = skeleton.bones.iter();
        let bone = bones.find(|(name, _)| name.eq_ignore_ascii_case(&glow.bone));
        let effect = DelayedEffect {
            handle: glow.effect.clone(),
            timer: Timer::from_seconds(0.0, TimerMode::Once),
        };
        let on = ChildOf(bone.map_or(body, |(_, bone)| *bone));
        commands.entity(entity).insert((on, effect));
    }
}
