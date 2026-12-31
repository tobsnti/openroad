//! What is heard from the characters and the creatures: the sounds of their
//! animations ([`tracks`]), of the skills and of the blows ([`WorldSound`]).
//!
//! Playback is **positional** (#774): the sound entity is a child of the
//! emitter, so it inherits its `GlobalTransform`, and it plays through
//! rodio's spatial mixer against the one [`SpatialListener`]. That ear stands
//! where the character stands and turns with the camera ([`place_ear`]): the
//! camera is about 70 units behind him, and an ear there hears his own steps
//! as far away as everybody else's. The mixer only places a sound left or
//! right; how loud it is comes from the original's own curve, [`rolloff`]:
//! the original works the level out itself, not DirectSound
//! [F OpenVSRO, e404152d5].
//!
//! One deviation (ADR-0009), and deliberate: **the volume is a share of the
//! level, it does not squeeze the curve.** In the original the volume slider
//! and a sound's own volume squeeze the range above −30 dB
//! [F OpenVSRO, e404152d5]. Here they apply as to every sound of the client,
//! in one place ([`audio_events::spawn_sound`]).

use bevy::app::{AnimationSystems, App, Plugin, PostUpdate, Startup, Update};
use bevy::asset::AssetServer;
use bevy::audio::{
    AudioSinkPlayback, GlobalVolume, SpatialAudioSink, SpatialListener, SpatialScale, Volume,
};
use bevy::ecs::hierarchy::ChildOf;
use bevy::ecs::system::SystemParam;
use bevy::prelude::{
    resource_exists, Commands, Component, Entity, GlobalTransform, IntoScheduleConfigs, Message,
    MessageReader, Name, Or, Query, Res, Single, Transform, With, Without,
};
use bevy::transform::TransformSystems;
use rand::Rng;

use crate::plugins::audio_events::{self, Channel};
use crate::plugins::camera::{main_world_camera, WorldCameras};
use crate::plugins::config::ClientConfig;
use crate::plugins::player::Player;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::Tables;

mod tracks;

pub use tracks::AnimationSoundCursor;

/// Up to this distance from the ear a sound plays at full level
/// [F OpenVSRO, e404152d5].
pub const SOUND_FULL_DISTANCE: f32 = 100.0;

/// From this distance on a sound does not start [F OpenVSRO, e404152d5].
pub const SOUND_CULL_DISTANCE: f32 = 300.0;

/// The level at [`SOUND_CULL_DISTANCE`], in decibels [F OpenVSRO, e404152d5].
pub const SOUND_FLOOR_DB: f32 = -30.0;

/// World units → mixer units. rodio plays a source at full level while its
/// scaled distance is <= 1 and by the inverse square beyond, which cannot be
/// configured. At this scale, times the sound's [`SoundDistanceFactor`], all
/// that starts is within 1, so the mixer takes no share of its own beside
/// [`rolloff`].
pub const SPATIAL_SCALE: f32 = 1.0 / SOUND_CULL_DISTANCE;

/// Most animation sounds alive at once. A crowded town crosses dozens of
/// footstep keytimes a frame, and each one is a rodio source the audio
/// thread mixes for its whole length. A 2-core CPU then shares a core with
/// that mixing. 32 is the hardware-voice count of the DirectSound-era cards
/// the original targeted, not a value from its data. The nearest sounds have
/// the voices. The others are stopped or dropped, not queued: a footstep heard
/// late is worse than one not heard.
pub const MAX_ANIMATION_SOUNDS: usize = 32;

/// A sound spawned by [`play_sounds`], to count it against
/// [`MAX_ANIMATION_SOUNDS`]. Holds its volume at the emitter, before the
/// distance takes its share, and its emitter's [`SoundDistanceFactor`].
#[derive(Component)]
pub struct AnimationSoundVoice {
    volume: Volume,
    factor: f32,
}

/// Lets the sounds of an entity and of all below it carry farther (below 1)
/// or less far: their distance from the ear counts this many times, for the
/// level, for [`SOUND_CULL_DISTANCE`] and for who has the voices. Without one
/// it is 1.0. The animations of a giant have one ([`tracks`]).
#[derive(Component)]
pub struct SoundDistanceFactor(pub f32);

/// Distance between the ears, in world units. SRO world units are decimetres
/// (`docs/formats/textdata-itemdata.md`: weapon range is in decimetres; a
/// character is ~18 units tall), so 2.0 units = 20 cm — human ear separation.
/// rodio divides by it when it places a sound left or right, so it says
/// nothing about how loud a sound is.
const EAR_GAP: f32 = 2.0;

/// How much of a sound arrives over `distance` units, its
/// [`SoundDistanceFactor`] already applied: full up to
/// [`SOUND_FULL_DISTANCE`], then linear in decibels down to [`SOUND_FLOOR_DB`]
/// at [`SOUND_CULL_DISTANCE`]. A playing sound that moves farther stays there.
pub fn rolloff(distance: f32) -> f32 {
    let span = SOUND_CULL_DISTANCE - SOUND_FULL_DISTANCE;
    let share = ((distance - SOUND_FULL_DISTANCE) / span).clamp(0.0, 1.0);
    Volume::Decibels(SOUND_FLOOR_DB * share).to_linear()
}

/// How far away the sounds are.
#[derive(SystemParam)]
struct Hearing<'w, 's> {
    ears: Query<'w, 's, &'static GlobalTransform, With<SpatialListener>>,
    emitters: Query<'w, 's, &'static GlobalTransform>,
    carriers: Query<
        'w,
        's,
        (
            Option<&'static SoundDistanceFactor>,
            Option<&'static ChildOf>,
        ),
    >,
}

impl Hearing<'_, '_> {
    /// How far from the ear the sounds of `emitter` are, with its
    /// [`SoundDistanceFactor`], and that factor. `None` for who is gone.
    fn of(&self, emitter: Entity) -> Option<(f32, f32)> {
        let place = self.emitters.get(emitter).ok()?.translation();
        let factor = self.factor(emitter);
        let ear = self.ears.iter().next();
        let distance = ear.map_or(0.0, |ear| ear.translation().distance(place));
        Some((distance * factor, factor))
    }

    /// The [`SoundDistanceFactor`] of `entity` or of the nearest of its parents
    /// that has one, else 1.0.
    fn factor(&self, mut entity: Entity) -> f32 {
        loop {
            match self.carriers.get(entity) {
                Ok((Some(factor), _)) => return factor.0,
                Ok((None, Some(parent))) => entity = parent.parent(),
                _ => return 1.0,
            }
        }
    }
}

fn spawn_ear(mut commands: Commands) {
    commands.spawn((Name::new("Ear"), ears()));
}

/// The two ears, swapped: rodio plays a sound louder on the ear that is
/// *farther* from it (`rodio-0.22.2/src/source/spatial.rs:set_positions`).
fn ears() -> SpatialListener {
    SpatialListener::new(-EAR_GAP)
}

/// Puts the ear where the character stands, so his own steps are at full level
/// and a monster is as loud as it is near to him, and turns it with the camera,
/// so what is on the right of the screen is heard on the right. Without a
/// character (login, character selection) it is at the camera.
fn place_ear(
    player: Query<&Transform, (With<Player>, Without<SpatialListener>)>,
    cameras: WorldCameras,
    mut ear: Single<&mut Transform, With<SpatialListener>>,
) {
    let Some(camera) = main_world_camera(&cameras) else {
        return;
    };
    ear.translation = player
        .single()
        .map_or(camera.translation(), |player| player.translation);
    ear.rotation = camera.rotation();
}

/// Keeps a playing sound as loud as its distance says. A quarter of the
/// palette's sounds last longer than two seconds, and in two seconds he runs
/// 100 units.
fn follow_distance(
    volume: Res<GlobalVolume>,
    ear: Single<&GlobalTransform, With<SpatialListener>>,
    mut voices: Query<(
        &GlobalTransform,
        &AnimationSoundVoice,
        &mut SpatialAudioSink,
    )>,
) {
    for (emitter, voice, mut sink) in &mut voices {
        let distance = emitter.translation().distance(ear.translation()) * voice.factor;
        sink.set_volume(voice.volume * Volume::Linear(rolloff(distance)) * volume.volume);
    }
}

/// A sound that something in the world makes now. It wants one of the
/// [`MAX_ANIMATION_SOUNDS`] voices.
#[derive(Message, Clone)]
pub struct WorldSound {
    pub emitter: Entity,
    /// Path inside Data.pk2.
    pub path: String,
    /// 1.0 is as loud as the file.
    pub volume: f32,
    /// It comes so often that its pitch strays a little each time
    /// (`audio.pitch_spread`): a step, a hit.
    pub varied: bool,
}

/// A foot of `who` comes down, as the clip of its `body` says.
#[derive(Message)]
pub struct Footfall {
    pub who: Entity,
    pub body: Entity,
    pub is_right: bool,
}

/// A sound that wants one of the [`MAX_ANIMATION_SOUNDS`] voices.
enum Sound<'a> {
    Playing(Entity),
    /// One that begins, and its emitter's [`SoundDistanceFactor`].
    Due(&'a WorldSound, f32),
}

/// Gives the sounds their voices. When there are more of them than voices, the
/// nearest are heard, and so always his own: he is where the ear is. The others
/// do not start, or stop.
fn play_sounds(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    options: Res<GameOptions>,
    config: Res<ClientConfig>,
    mut sounds: MessageReader<WorldSound>,
    hearing: Hearing,
    // only voices actually playing: a sound whose file failed to load never
    // gets a sink, and must not hold a voice forever
    voices: Query<
        Entity,
        (
            With<AnimationSoundVoice>,
            Or<(
                With<bevy::audio::AudioSink>,
                With<bevy::audio::SpatialAudioSink>,
            )>,
        ),
    >,
) {
    let Some(playback) = audio_events::playback(&options.audio, Channel::Effect, 1.0) else {
        return sounds.clear();
    };
    let playing = voices.iter().filter_map(|voice| {
        let (distance, _) = hearing.of(voice)?;
        Some((distance, Sound::Playing(voice)))
    });
    // Who is gone makes no sound.
    let due = sounds.read().filter_map(|sound| {
        let (distance, factor) = hearing.of(sound.emitter)?;
        (distance < SOUND_CULL_DISTANCE).then_some((distance, Sound::Due(sound, factor)))
    });
    let mut by_distance: Vec<(f32, Sound)> = playing.chain(due).collect();
    by_distance.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    for (place, (distance, sound)) in by_distance.into_iter().enumerate() {
        let heard = place < MAX_ANIMATION_SOUNDS;
        match sound {
            Sound::Playing(voice) if !heard => commands.entity(voice).try_despawn(),
            Sound::Due(sound, factor) if heard => {
                let path = &sound.path;
                let source = asset_server.load(format!("data://{path}"));
                let speed = if sound.varied {
                    config.audio.stray_speed(rand::rng().random())
                } else {
                    1.0
                };
                let spatial = audio_events::Sound {
                    gain: sound.volume * rolloff(distance),
                    spatial: Some(SpatialScale::new(SPATIAL_SCALE * factor)),
                    speed,
                    ..audio_events::Sound::new(source, Channel::Effect)
                };
                let started = audio_events::spawn_sound(&mut commands, &options.audio, spatial);
                if let Some(mut voice) = started {
                    // It needs its own `Transform` for the propagation to give it a
                    // `GlobalTransform` at all, without which rodio plays it from the origin.
                    voice.insert((
                        Transform::default(),
                        Name::new(format!("anim sound: {path}")),
                        ChildOf(sound.emitter),
                        AnimationSoundVoice {
                            volume: playback.volume * Volume::Linear(sound.volume),
                            factor,
                        },
                    ));
                }
            }
            _ => {}
        }
    }
}

pub struct AnimationSoundsPlugin;

impl Plugin for AnimationSoundsPlugin {
    fn build(&self, app: &mut App) {
        let sound_tracks = tracks::sound_tracks.run_if(resource_exists::<Tables>);
        // Once the body has the clip of this frame.
        let sounds = (tracks::giants_carry_farther, sound_tracks, play_sounds)
            .chain()
            .after(AnimationSystems)
            .before(TransformSystems::Propagate);
        app.add_message::<WorldSound>()
            .add_message::<Footfall>()
            .add_systems(Startup, spawn_ear)
            .add_systems(Update, follow_distance)
            .add_systems(PostUpdate, sounds)
            // with the character where he is this frame, as the camera follows him
            .add_systems(PostUpdate, place_ear.before(TransformSystems::Propagate));
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::config::tests::example_config;
    use bevy::audio::{AudioSink, AudioSource, PlaybackSettings};
    use bevy::camera::{Camera, Camera3d, RenderTarget};
    use bevy::prelude::{AssetApp, AssetPlugin, MinimalPlugins, Vec3, World};
    use bevy::window::WindowRef;
    use rodio::buffer::SamplesBuffer;
    use rodio::source::Spatial;

    fn decibels(gain: f32) -> f32 {
        Volume::Linear(gain).to_decibels()
    }

    /// The original's curve [F OpenVSRO, e404152d5].
    #[test]
    fn a_sound_is_full_up_to_100_units_and_30_db_down_at_300() {
        assert_eq!(rolloff(0.0), 1.0);
        assert_eq!(rolloff(100.0), 1.0);
        assert!((decibels(rolloff(200.0)) + 15.0).abs() < 0.01);
        assert!((decibels(rolloff(300.0)) + 30.0).abs() < 0.01);
        assert_eq!(rolloff(500.0), rolloff(300.0));
    }

    /// What rodio makes of a full sound at `emitter`: `[left, right]`.
    fn mixed(ear: Transform, emitter: Vec3) -> [f32; 2] {
        let ears = ears();
        let at = |place: Vec3| (place * SPATIAL_SCALE).to_array();
        let sound = SamplesBuffer::new(1.try_into().unwrap(), 44_100.try_into().unwrap(), [1.0]);
        let mut mixed = Spatial::new(
            sound,
            at(emitter),
            at(ear.transform_point(ears.left_ear_offset)),
            at(ear.transform_point(ears.right_ear_offset)),
        );
        [mixed.next().unwrap(), mixed.next().unwrap()]
    }

    /// Should rodio stop turning the sides round, this is what says so.
    #[test]
    fn what_is_on_the_right_is_heard_on_the_right() {
        let ear = Transform::from_xyz(3000.0, -40.0, -2000.0).looking_to(Vec3::X, Vec3::Y);
        for distance in [12.0, 30.0, 100.0, 190.0] {
            let [left, right] = mixed(ear, ear.translation + ear.right() * distance);
            assert!(right > 1.9 * left, "{distance}: {left} {right}");
            let [left, right] = mixed(ear, ear.translation + ear.left() * distance);
            assert!(left > 1.9 * right, "{distance}: {left} {right}");
        }
    }

    /// The mixer takes no share for the distance, or a sound would lose twice.
    #[test]
    fn the_mixer_leaves_the_loudness_to_the_rolloff() {
        let ear = Transform::from_xyz(3000.0, -40.0, -2000.0);
        let beside_him = mixed(ear, ear.translation);
        for distance in [30.0, 100.0, 290.0] {
            let ahead = mixed(ear, ear.translation + ear.forward() * distance);
            for (near, far) in beside_him.into_iter().zip(ahead) {
                assert!((near - far).abs() < 0.01, "{distance}: {near} {far}");
            }
        }
    }

    #[test]
    fn the_ear_is_at_the_character_and_looks_with_the_camera() {
        let mut world = World::new();
        world.run_system_cached(spawn_ear).unwrap();
        let view = Transform::from_xyz(0.0, 40.0, 70.0).looking_at(Vec3::ZERO, Vec3::Y);
        world.spawn((
            Camera3d::default(),
            Camera::default(),
            RenderTarget::Window(WindowRef::Primary),
            GlobalTransform::from(view),
        ));
        let ear = |world: &mut World| {
            world.run_system_cached(place_ear).unwrap();
            let mut ears = world.query_filtered::<&Transform, With<SpatialListener>>();
            *ears.single(world).unwrap()
        };

        assert!(ear(&mut world)
            .translation
            .abs_diff_eq(view.translation, 1e-3));

        let feet = Vec3::new(5.0, 0.0, -3.0);
        world.spawn((Player, Transform::from_translation(feet)));
        let ear = ear(&mut world);
        assert_eq!(ear.translation, feet);
        assert!(ear.rotation.abs_diff_eq(view.rotation, 1e-3));
    }

    fn sound(emitter: Entity, path: &str) -> WorldSound {
        WorldSound {
            emitter,
            path: path.to_string(),
            volume: 1.0,
            varied: false,
        }
    }

    /// An app with an ear in it.
    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<AudioSource>()
            .init_resource::<GameOptions>()
            .insert_resource(example_config())
            .add_message::<WorldSound>()
            .add_systems(Update, play_sounds);
        app.world_mut().spawn((ears(), GlobalTransform::default()));
        app
    }

    /// The sounds that began.
    fn started(app: &mut App) -> Vec<String> {
        let world = app.world_mut();
        let mut started = world.query_filtered::<&Name, With<AnimationSoundVoice>>();
        started.iter(world).map(Name::to_string).collect()
    }

    #[test]
    fn a_skill_has_a_voice_as_long_as_who_uses_it_is_there() {
        let mut app = app();
        let world = app.world_mut();
        let [here, gone] = [(); 2].map(|()| world.spawn(GlobalTransform::default()).id());
        world.despawn(gone);
        for (emitter, path) in [(here, "fire"), (gone, "ice")] {
            world.write_message(sound(emitter, path));
        }
        app.update();
        assert_eq!(started(&mut app), ["anim sound: fire"]);
    }

    /// Only what is asked to strays from the pitch of its file.
    #[test]
    fn a_step_strays_in_pitch_and_a_skill_does_not() {
        let mut app = app();
        let world = app.world_mut();
        // so wide that a draw of exactly the middle is the only way to miss it
        world.resource_mut::<ClientConfig>().audio.pitch_spread = 0.5;
        let here = world.spawn(GlobalTransform::default()).id();
        let step = WorldSound {
            varied: true,
            ..sound(here, "step")
        };
        world.write_message(step);
        world.write_message(sound(here, "fire"));
        app.update();

        let world = app.world_mut();
        let mut voices = world.query::<(&Name, &PlaybackSettings)>();
        for (name, settings) in voices.iter(world) {
            let strays = name.as_str() == "anim sound: step";
            assert_eq!(settings.speed != 1.0, strays, "{name}");
        }
        assert_eq!(voices.iter(world).count(), 2);
    }

    /// With every voice taken he still hears his own step, and the farthest
    /// sound stops for it. A step behind them all does not start.
    #[test]
    fn the_nearest_sounds_have_the_voices() {
        let mut app = app();
        let world = app.world_mut();
        let playing: Vec<Entity> = (0..MAX_ANIMATION_SOUNDS)
            .map(|i| {
                let at = GlobalTransform::from_translation(Vec3::X * (20 + i) as f32);
                let sink = AudioSink::new(rodio::Player::new().0);
                let voice = AnimationSoundVoice {
                    volume: Volume::Linear(1.0),
                    factor: 1.0,
                };
                world.spawn((voice, sink, at)).id()
            })
            .collect();
        for (path, at) in [("own", Vec3::ZERO), ("far", Vec3::X * 90.0)] {
            let emitter = world.spawn(GlobalTransform::from_translation(at)).id();
            world.write_message(sound(emitter, path));
        }
        app.update();

        assert_eq!(started(&mut app), ["anim sound: own"]);
        let stopped = playing
            .iter()
            .filter(|voice| app.world().get_entity(**voice).is_err());
        assert_eq!(stopped.collect::<Vec<_>>(), [playing.last().unwrap()]);
    }

    /// From 300 units on nothing starts; under a factor of 0.5 a sound at 590
    /// units is as near as one at 295.
    #[test]
    fn nothing_starts_from_300_units_on_but_what_carries_farther() {
        let mut app = app();
        let world = app.world_mut();
        let carrier = world.spawn(SoundDistanceFactor(0.5)).id();
        let at = |x: f32| GlobalTransform::from_translation(Vec3::X * x);
        let emitters = [
            ("near", world.spawn(at(299.0)).id()),
            ("far", world.spawn(at(300.0)).id()),
            ("carried", world.spawn((at(590.0), ChildOf(carrier))).id()),
        ];
        for (path, emitter) in emitters {
            world.write_message(sound(emitter, path));
        }
        app.update();
        let mut started = started(&mut app);
        started.sort();
        assert_eq!(started, ["anim sound: carried", "anim sound: near"]);
    }
}
