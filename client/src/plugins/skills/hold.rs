//! What a character holds of a skill: where on its body, by the `StartBone`, and for how long
//! [F OpenVSRO, e404152d5].

use std::f32::consts::PI;

use bevy::prelude::*;

use super::cast::AimedBoneEffect;
use super::flight::Ends;
use crate::assets::textdata::skilleffect::{Hold, SkillEmission};
use crate::plugins::effects::components::OneShotEffect;
use crate::plugins::hud::head::Head;
use crate::plugins::net::entities::RemoteEntity;
use crate::plugins::player::Player;

/// An effect this far over the top of the character that it is on.
#[derive(Component)]
pub struct OverHead(f32);

/// Keeps `effect`, which is on a bone, the body or the character, where its row says.
pub fn hold(effect: &mut EntityCommands, emission: &SkillEmission) {
    match emission.hold {
        Hold::Along => {}
        Hold::Level => {
            // The mirror of the body comes on top: upright, and the other way round in x alone.
            let rotation = Quat::from_rotation_z(PI);
            effect.insert(AimedBoneEffect { rotation });
        }
        Hold::OverHead => {
            effect.insert(OverHead(emission.start_offset.y));
        }
    }
}

/// An effect that its character lets go of after a while: it plays out then.
#[derive(Component)]
pub struct HeldFor {
    time: Timer,
    /// The seconds in which it goes out of sight, if it does so.
    fade: f32,
}

impl HeldFor {
    pub fn new(seconds: f32, fade: f32) -> Self {
        Self {
            time: Timer::from_seconds(seconds, TimerMode::Once),
            fade,
        }
    }

    /// Its character lets go of it now.
    pub fn end(&mut self) {
        self.time.finish();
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
        commands.entity(effect).remove::<HeldFor>();
        if !plays_once {
            ends.play_out(effect, &mut commands);
        }
        if held.fade > 0.0 {
            ends.fade(effect, held.fade, &mut commands);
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
}
