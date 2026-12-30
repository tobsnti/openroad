//! How large an effect on a body is, by its row [F OpenVSRO, e404152d5].

use std::iter;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::assets::textdata::skilleffect::EffectSize;
use crate::plugins::net::entities::CharacterRef;
use crate::plugins::player::body_shape::Grown;
use crate::plugins::textdata::Tables;

impl EffectSize {
    /// What it comes to on a body of this `scale`, `height` times as tall as a man.
    pub fn on(self, scale: f32, height: f32) -> f32 {
        match self {
            EffectSize::Own => 1.0,
            EffectSize::Height => scale * height,
            EffectSize::Body(times) => scale * times,
        }
    }
}

/// How large the bodies are that effects go by.
#[derive(SystemParam)]
pub(super) struct Sizes<'w, 's> {
    parents: Query<'w, 's, &'static ChildOf>,
    bodies: Query<'w, 's, (&'static Transform, Option<&'static Grown>), Without<EffectSize>>,
    characters: Query<'w, 's, &'static CharacterRef>,
    tables: Res<'w, Tables>,
}

impl Sizes<'_, '_> {
    /// What `size` comes to for the body that `part` is of, and how much larger Bevy makes all
    /// that hangs on `part`.
    pub(super) fn on(&self, part: Entity, size: EffectSize) -> (f32, f32) {
        let chain = || iter::once(part).chain(self.parents.iter_ancestors(part));
        let (mut inherited, mut body) = (1.0, 1.0);
        for (on, grown) in self.bodies.iter_many(chain()).flatten() {
            let scale = on.scale.y.abs();
            inherited *= scale;
            // The height that a player chose does not count.
            body *= grown.map_or(scale, |grown| grown.times);
        }
        let mut character = self.characters.iter_many(chain()).flatten();
        let id = character.next().map(|character| character.0 as i32);
        let row = id.and_then(|id| self.tables.character_data.get(&id));
        let look = self.tables.skill_effects.character(row);
        let height = look.map_or(1.0, |look| look.height);
        (size.on(body, height), inherited)
    }
}

/// Leaves an effect on a body the size it is to have.
pub(super) fn size_effects(
    mut effects: Query<(&EffectSize, &ChildOf, &mut Transform), Added<EffectSize>>,
    sizes: Sizes,
) {
    for (&size, on, mut place) in &mut effects {
        let (size, inherited) = sizes.on(on.parent(), size);
        place.scale *= size / inherited;
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::assets::textdata::test_row;
    use crate::plugins::player::body_shape::BodyShape;
    use crate::plugins::textdata::{ClientCharacterData, ClientSkillEffects};

    /// On a snake four times as tall as a man, which is a champion, and on a short player.
    #[test]
    fn an_effect_is_as_large_as_its_row_says() {
        let mut snake = vec![String::from("0"); 105];
        snake[2] = "SNAKE".to_string();
        let sheet = "#section\tcharacterInfo\nSNAKE\tSNAKE\t8".to_string() + &"\tnone".repeat(13);
        let mut world = World::new();
        world.insert_resource(Tables {
            character_data: ClientCharacterData::from_table(CharacterData(
                [(4, test_row(snake))].into(),
            )),
            skill_effects: ClientSkillEffects::from_table(parse_skilleffect(&sheet).unwrap()),
            ..default()
        });
        let champion = Transform::from_scale(Vec3::new(-1.5, 1.5, 1.5));
        let champion = world.spawn((CharacterRef(4), champion)).id();
        let short = Transform::from_scale(Vec3::splat(0.5));
        let short = world.spawn((BodyShape(0x20), short)).id();
        let sizes = [EffectSize::Own, EffectSize::Height, EffectSize::Body(2.0)];
        let effects = [champion, short].map(|on| {
            let bone = world.spawn((Transform::default(), ChildOf(on))).id();
            sizes.map(|size| {
                world
                    .spawn((size, Transform::default(), ChildOf(bone)))
                    .id()
            })
        });

        world.run_system_once(size_effects).unwrap();
        let scales = |effects: [Entity; 3], on: f32| {
            effects.map(|effect| world.get::<Transform>(effect).unwrap().scale * on)
        };
        assert_eq!(scales(effects[0], 1.5), [1.0, 6.0, 3.0].map(Vec3::splat));
        assert_eq!(scales(effects[1], 0.5), [1.0, 1.0, 2.0].map(Vec3::splat));
    }
}
