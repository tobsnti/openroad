//! How fast a body moves and acts.
//!
//! Its ailments slow all that it does. The third speed of its record says besides how long its
//! blows and casts last, and 0x3200 changes it ([`MovementSpeed::action_lasts`]).
//!
//! **Stated deviation (ADR 0009):** in the original both slow the clip of a blow
//! [F OpenVSRO, e404152d5]. Under a frostbite it runs at a quarter of its tempo then, while the
//! server gives it twice its time, and the next blow cuts it in its middle. Here a cast holds back
//! what its caster does next until its clip is over, which would take twice as long as on the
//! server. So a blow and a cast last as long here as the server says, and no longer.

use bevy::prelude::*;

use packets::agent::ingame::{Ailment, BadStatus, EntityHwanSpeedUpdate};

use crate::commands::SpawnedFromResource;
use crate::plugins::combat::Dying;
use crate::plugins::net::character_info::MovementSpeed;
use crate::plugins::net::entities::{EntityAilments, NetworkEntities};
use crate::plugins::player::{ClipPriority, OneShotAttack};

/// The tempo that somebody goes at besides, for those whose legs keep up with their pace.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Stride(pub f32);

impl Default for Stride {
    fn default() -> Self {
        Self(1.0)
    }
}

/// On who is turned to stone by a buff: its body keeps its pose, as frozen
/// [F OpenVSRO, e404152d5].
#[derive(Component)]
pub struct TurnedToStone;

/// 0x3200.
pub fn on_action_speed(
    mut updates: MessageReader<EntityHwanSpeedUpdate>,
    entities: Res<NetworkEntities>,
    mut speeds: Query<&mut MovementSpeed>,
) {
    for update in updates.read() {
        let entity = entities.get(update.unique_id);
        if let Some(mut speed) = entity.and_then(|entity| speeds.get_mut(entity).ok()) {
            speed.apply_action_speed(update.hwan_speed);
        }
    }
}

/// The tempo of a body with `ailments`: frozen it keeps its pose, with a frostbite it moves at
/// half its tempo and slow at three quarters of it [F OpenVSRO, e404152d5].
fn body_tempo(ailments: BadStatus) -> f32 {
    let suffers = |ailment: Ailment| ailments.0 & ailment.bit() != 0;
    if suffers(Ailment::Freezing) {
        0.0
    } else if suffers(Ailment::Frostbite) {
        0.5
    } else if suffers(Ailment::Dull) {
        0.75
    } else {
        1.0
    }
}

/// This runs each frame, as every clip starts at full tempo. A corpse falls at full tempo. That a
/// frozen entity stands is told by the server (0xB023).
pub fn pace_bodies(
    owners: Query<
        (
            Option<&EntityAilments>,
            Option<&MovementSpeed>,
            Option<&Stride>,
            &Children,
            Has<TurnedToStone>,
            Has<Dying>,
        ),
        Or<(
            With<EntityAilments>,
            With<MovementSpeed>,
            With<TurnedToStone>,
        )>,
    >,
    mut bodies: Query<(&mut AnimationPlayer, Option<&OneShotAttack>), With<SpawnedFromResource>>,
) {
    for (ailments, speed, stride, children, stone, dying) in &owners {
        let Stride(stride) = stride.copied().unwrap_or_default();
        let ailments = ailments.copied().unwrap_or_default().0;
        let moves = if stone {
            0.0
        } else {
            stride * body_tempo(ailments)
        };
        let lasts = speed.map_or(1.0, MovementSpeed::action_lasts);
        for child in children.iter() {
            let Ok((mut body, running)) = bodies.get_mut(child) else {
                continue;
            };
            let tempo = match running {
                _ if dying => 1.0,
                Some(OneShotAttack(ClipPriority::Action | ClipPriority::Cast)) if moves > 0.0 => {
                    1.0 / lasts
                }
                _ => moves,
            };
            if body
                .playing_animations()
                .any(|(_, clip)| clip.speed() != tempo)
            {
                for (_, clip) in body.playing_animations_mut() {
                    clip.set_speed(tempo);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::net::entities::NetworkId;
    use bevy::ecs::system::RunSystemOnce;

    /// What a body does at rest, what it does as a blow and as a cast, and how it flinches.
    #[test]
    fn a_body_acts_as_long_as_the_server_says_and_moves_by_its_ailments() {
        let mut world = World::new();
        let clip = AnimationNodeIndex::new(0);
        let mut clips = AnimationPlayer::default();
        clips.play(clip);
        let body = world.spawn((clips, SpawnedFromResource(Handle::default())));
        let body = body.id();
        let root = world.spawn_empty().add_child(body).id();
        let tempos = |world: &mut World, ailments, hwan| {
            let speed = MovementSpeed {
                hwan,
                ..MovementSpeed::DEFAULT
            };
            let mut root = world.entity_mut(root);
            root.insert((EntityAilments(BadStatus(ailments)), speed));
            use ClipPriority::{Action, Cast, Reaction};
            [None, Some(Action), Some(Cast), Some(Reaction)].map(|running| {
                let mut wrapper = world.entity_mut(body);
                wrapper.remove::<OneShotAttack>();
                if let Some(running) = running {
                    wrapper.insert(OneShotAttack(running));
                }
                world.run_system_once(pace_bodies).unwrap();
                let clips = world.get::<AnimationPlayer>(body).unwrap();
                clips.animation(clip).unwrap().speed()
            })
        };
        let (frozen, frostbitten, slow) = (0x1, 0x2, 0x100);
        assert_eq!(tempos(&mut world, slow, 125.0), [0.75, 0.8, 0.8, 0.75]);
        assert_eq!(tempos(&mut world, frostbitten, 200.0), [0.5; 4]);
        assert_eq!(tempos(&mut world, slow | frostbitten, 200.0), [0.5; 4]);
        assert_eq!(tempos(&mut world, slow | frozen, 125.0), [0.0; 4]);
        assert_eq!(tempos(&mut world, 0, 100.0), [1.0; 4]);
        world.entity_mut(root).insert(Stride(1.5));
        assert_eq!(tempos(&mut world, slow, 100.0), [1.125, 1.0, 1.0, 1.125]);
        world.entity_mut(root).insert(TurnedToStone);
        assert_eq!(tempos(&mut world, 0, 100.0), [0.0; 4]);
        world.entity_mut(root).insert(Dying::lingering());
        assert_eq!(tempos(&mut world, frozen, 200.0), [1.0; 4]);
    }

    /// Nothing that lasts no time at all is taken from the server.
    #[test]
    fn the_server_says_how_long_an_action_lasts() {
        let mut world = World::new();
        world.init_resource::<Messages<EntityHwanSpeedUpdate>>();
        world.init_resource::<NetworkEntities>();
        let hero = world.spawn((NetworkId(7), MovementSpeed::DEFAULT)).id();
        for (hwan_speed, lasts) in [(200.0, 2.0), (0.0, 2.0), (125.0, 1.25)] {
            world.write_message(EntityHwanSpeedUpdate {
                unique_id: 7,
                hwan_speed,
            });
            world.run_system_once(on_action_speed).unwrap();
            let speed = world.get::<MovementSpeed>(hero).unwrap();
            assert_eq!(speed.action_lasts(), lasts);
        }
    }
}
