//! The sounds of a skill, from the rows of `skilleffect.txt`: one when what a row shows
//! begins, and one when what it sends flying arrives. All of them are heard at who uses
//! the skill [F OpenVSRO, e404152d5].
//!
//! Not heard yet: the end of a buff (`DEACT`) but for that of a berserk, and the way to a far
//! target (`WAIT`).

use bevy::prelude::*;

use crate::plugins::animation_sounds::WorldSound;

/// A sound that waits for its time.
#[derive(Component)]
pub struct DelayedSound {
    sound: WorldSound,
    timer: Timer,
}

impl DelayedSound {
    pub fn new(delay: f32, sound: WorldSound) -> Self {
        let timer = Timer::from_seconds(delay, TimerMode::Once);
        DelayedSound { sound, timer }
    }
}

/// Lets `who` make the sound `path` in `delay` seconds, unless it is interrupted.
pub(super) fn sound_in(delay: f32, who: Entity, path: &str, commands: &mut Commands) {
    let sound = WorldSound {
        emitter: who,
        path: path.to_string(),
        volume: 1.0,
        varied: false,
    };
    commands.spawn((DelayedSound::new(delay, sound), ChildOf(who)));
}

pub(super) fn play_delayed_sounds(
    time: Res<Time>,
    mut waiting: Query<(Entity, &mut DelayedSound)>,
    mut sounds: MessageWriter<WorldSound>,
    mut commands: Commands,
) {
    for (entity, mut waits) in &mut waiting {
        if waits.timer.tick(time.delta()).is_finished() {
            sounds.write(waits.sound.clone());
            commands.entity(entity).try_despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;

    use super::*;

    #[test]
    fn a_sound_waits_for_its_time_and_goes_with_who_makes_it() {
        let mut world = World::new();
        world.init_resource::<Time>();
        world.init_resource::<Messages<WorldSound>>();
        let [caster, gone] = [(); 2].map(|()| world.spawn_empty().id());
        let cast = move |mut commands: Commands| {
            sound_in(0.2, caster, "fire.wav", &mut commands);
            sound_in(0.2, gone, "ice.wav", &mut commands);
        };
        world.run_system_once(cast).unwrap();
        world.despawn(gone);

        let mut heard = || {
            let mut time = world.resource_mut::<Time>();
            time.advance_by(Duration::from_millis(150));
            world.run_system_once(play_delayed_sounds).unwrap();
            let mut sounds = world.resource_mut::<Messages<WorldSound>>();
            sounds.drain().map(|sound| sound.path).collect::<Vec<_>>()
        };
        let none: [&str; 0] = [];
        assert_eq!(heard(), none);
        assert_eq!(heard(), ["fire.wav"]);
        assert_eq!(heard(), none);
    }
}
