//! What a character holds of a skill: where on its body, by the `StartBone`, and for how long
//! [F OpenVSRO, e404152d5].

use std::f32::consts::PI;

use bevy::prelude::*;

use super::cast::{AimedBoneEffect, CancelSwing};
use super::flight::Ends;
use super::status::{Frozen, Stunned};
use crate::assets::textdata::skilleffect::{EffectSize, Hold, SkillEmission};
use crate::commands::SkeletonBinding;
use crate::plugins::effects::components::OneShotEffect;
use crate::plugins::hud::head::Head;
use crate::plugins::net::entities::RemoteEntity;
use crate::plugins::player::Player;

/// An effect this far over the top of the character that it is on.
#[derive(Component)]
pub struct OverHead(pub f32);

/// An effect this far off the bone that it is on, in the directions of the body.
#[derive(Component)]
pub struct OffBone(pub Vec3);

/// Keeps `effect`, which is on a bone, the body or the character, where its row says.
pub fn hold(effect: &mut EntityCommands, emission: &SkillEmission) {
    let off = emission.start_offset;
    if emission.start_bone.is_some() && emission.hold != Hold::Pinned && off != Vec3::ZERO {
        effect.insert(OffBone(off));
    }
    match emission.hold {
        Hold::Along => {}
        Hold::Level | Hold::Pinned => {
            // The mirror of the body comes on top: upright, and the other way round in x alone.
            let rotation = Quat::from_rotation_z(PI);
            effect.insert(AimedBoneEffect { rotation });
        }
        Hold::OverHead => {
            effect.insert(OverHead(emission.start_offset.y));
        }
    }
}

/// An object that a character gets after a while. It is with who casts until then.
#[derive(Component)]
pub struct HeldFrom {
    pub wait: Timer,
    /// The character, or the bone of it, that gets it.
    pub on: Entity,
    pub size: EffectSize,
}

pub(super) fn take(
    time: Res<Time>,
    mut objects: Query<(Entity, &mut HeldFrom)>,
    bones: Query<(), With<GlobalTransform>>,
    mut commands: Commands,
) {
    for (object, mut held) in &mut objects {
        if !held.wait.tick(time.delta()).is_finished() {
            continue;
        }
        let mut object = commands.entity(object);
        if bones.contains(held.on) {
            object.remove::<HeldFrom>();
            object.insert((ChildOf(held.on), held.size, Visibility::Inherited));
        } else {
            object.despawn();
        }
    }
}

/// An object that its character lets go of after a while: a model goes, an effect plays out.
#[derive(Component)]
pub struct HeldFor {
    time: Timer,
    /// The seconds in which an effect goes out of sight, 0 if it does not. A model has none.
    fade: Option<f32>,
}

impl HeldFor {
    pub fn new(seconds: f32, fade: Option<f32>) -> Self {
        Self {
            time: Timer::from_seconds(seconds, TimerMode::Once),
            fade,
        }
    }
}

/// Who is stopped in the middle of a skill lets go of all that it held.
pub(super) fn drop_held(
    stopped: Query<Entity, Or<(Added<Stunned>, Added<Frozen>)>>,
    mut refused: MessageReader<CancelSwing>,
    children: Query<&Children>,
    mut held: Query<&mut HeldFor>,
) {
    let refused = refused.read().map(|&CancelSwing(caster)| caster);
    for caster in stopped.iter().chain(refused) {
        for object in children.iter_descendants(caster) {
            if let Ok(mut held) = held.get_mut(object) {
                held.time.finish();
            }
        }
    }
}

pub(super) fn let_go(
    time: Res<Time>,
    mut effects: Query<(Entity, &mut HeldFor, Has<OneShotEffect>)>,
    ends: Ends,
    mut commands: Commands,
) {
    for (effect, mut held, plays_once) in &mut effects {
        if !held.time.tick(time.delta()).is_finished() {
            continue;
        }
        let Some(fade) = held.fade else {
            commands.entity(effect).despawn();
            continue;
        };
        commands.entity(effect).remove::<HeldFor>();
        if !plays_once {
            ends.play_out(effect, &mut commands);
        }
        if fade > 0.0 {
            ends.fade(effect, fade, &mut commands);
        }
    }
}

/// How tall the character is shows only once its model has loaded.
pub(super) fn hang_over_heads(
    mut effects: Query<(Entity, &OverHead, &mut Transform)>,
    parents: Query<&ChildOf>,
    characters: Query<Head, Or<(With<Player>, With<RemoteEntity>)>>,
) {
    for (effect, over, mut place) in &mut effects {
        let character = parents
            .iter_ancestors(effect)
            .find_map(|ancestor| characters.get(ancestor).ok());
        if let Some(character) = character {
            place.translation.y = character.top() + over.0;
        }
    }
}

/// A bone turns with every move, and what is over or beside it stays there.
pub(super) fn keep_off_bones(
    mut effects: Query<(Entity, &OffBone, &mut Transform)>,
    parents: Query<&ChildOf>,
    bodies: Query<&GlobalTransform, With<SkeletonBinding>>,
    bones: Query<&GlobalTransform>,
) {
    for (effect, &OffBone(off), mut place) in &mut effects {
        let mut on = parents.iter_ancestors(effect);
        let bone = on.next().and_then(|bone| bones.get(bone).ok());
        let body = on.find_map(|body| bodies.get(body).ok());
        if let Some((bone, body)) = bone.zip(body) {
            let off = body.affine().transform_vector3(off);
            place.translation = bone.affine().inverse().transform_vector3(off);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::plugins::hud::head::MAN;
    use crate::plugins::skills::cast::{orient_aimed_bone_effects, SRO_MIRROR};
    use crate::plugins::textdata::ClientSkillEffects;

    /// The effect of a dance, the fire on a finger of the Earth King, the glow of a hand, and
    /// the sign of a changing cape, which stands with the character.
    #[test]
    fn an_effect_is_where_the_sign_of_its_bone_says() {
        let sheet = ClientSkillEffects::from_emissions(&[
            ["DANCE", "ACT_L", "dance.efp", "*"],
            ["FIRE", "ACT_L", "fire.efp", "@Bip01 R Finger2"],
            ["GLOW", "ACT_L", "glow.efp", "Bip01 R Hand"],
            ["SIGN", "ACT_S", "sign.bsr", "*"],
        ]);
        let mut world = World::new();
        let character = (RemoteEntity::Monster, GlobalTransform::default());
        let character = world.spawn(character).id();
        let tilted = Transform::from_rotation(Quat::from_rotation_x(2.0));
        let body = GlobalTransform::from_scale(SRO_MIRROR) * tilted;
        let on_body = world.spawn((body, ChildOf(character))).id();
        let effects = [
            ("DANCE", on_body),
            ("FIRE", on_body),
            ("GLOW", on_body),
            ("SIGN", character),
        ];
        let effects = effects.map(|(skill, on)| {
            let effect = world.spawn((Transform::default(), ChildOf(on))).id();
            let emission = &sheet.get(skill).unwrap().emissions[0];
            hold(&mut world.commands().entity(effect), emission);
            effect
        });
        world.flush();

        world.run_system_once(hang_over_heads).unwrap();
        world.run_system_once(orient_aimed_bone_effects).unwrap();
        let places = effects.map(|effect| *world.get::<Transform>(effect).unwrap());
        let [dance, fire, glow, sign] = places;
        assert_eq!(
            [dance, sign].map(|over| over.translation),
            [Vec3::Y * MAN; 2]
        );
        let up = (body * fire).affine().transform_vector3(Vec3::Y);
        assert!(up.distance(Vec3::Y) < 1e-4, "the fire burns towards {up}");
        assert_eq!(glow, Transform::default());
    }

    /// A ring beside a hand, and the eyes in a hat.
    #[test]
    fn what_is_beside_a_bone_does_not_turn_with_it_unless_it_is_pinned() {
        let sheet = ClientSkillEffects::from_emissions(&[
            ["RING", "ACT_L", "ring.efp", "Bip01 R Hand"],
            ["EYES", "ACT_L", "eyes.efp", "#Bip01 Head"],
        ]);
        let off = Vec3::new(1.0, 5.0, 2.0);
        let turned = Transform::from_rotation(Quat::from_rotation_y(1.0));
        let body = GlobalTransform::from(turned.with_scale(SRO_MIRROR));
        let tilted = Quat::from_rotation_z(2.0);
        let bone = body * Transform::from_xyz(0.0, 10.0, 0.0).with_rotation(tilted);
        let skeleton = SkeletonBinding {
            bones: default(),
            bind_poses: default(),
        };
        let mut world = World::new();
        let on_body = world.spawn((body, skeleton)).id();
        let on_bone = world.spawn((bone, ChildOf(on_body))).id();
        let [ring, eyes] = ["RING", "EYES"].map(|skill| {
            let place = Transform::from_translation(off);
            let effect = world.spawn((place, ChildOf(on_bone))).id();
            let mut emission = sheet.get(skill).unwrap().emissions[0].clone();
            emission.start_offset = off;
            hold(&mut world.commands().entity(effect), &emission);
            effect
        });
        world.flush();

        world.run_system_once(keep_off_bones).unwrap();
        for (effect, directions) in [(ring, body), (eyes, bone)] {
            let place = bone * *world.get::<Transform>(effect).unwrap();
            let is = place.translation() - bone.translation();
            let expected = directions.affine().transform_vector3(off);
            assert!(is.distance(expected) < 1e-4, "{is} instead of {expected}");
        }
    }
}
