//! Animation-linked sound effects from the `.bsr` mod palette (Sound
//! ModData, `0x0005 0000`).
//!
//! Idea: the original binds SFX to *animation keytimes*, not to gameplay
//! events — a mob's death thud is "347 ms into the die clip of the default
//! group", a footstep is "N ms into the run clip" (`docs/re/formats/
//! moddata-unhandled.md` §3: 615 files, 45,086 tracks). The .bsr loader
//! keeps those tracks per (group, animation type) in
//! [`AnimationSounds`](crate::commands::AnimationSounds); this module is the
//! player.
//!
//! Rather than scheduling timers when an animation starts (what the particle
//! side does, [`sync_animation_effects`](crate::plugins::effects::spawn)),
//! this samples the [`AnimationPlayer`]'s own seek time each frame and fires
//! a track when the clip's playhead crosses its keytime. That is what makes
//! a **looping** clip work: run/walk animations repeat, so their footsteps
//! have to fire once per lap, and a one-shot timer at clip start would play
//! them exactly once.
//!
//! Playback is **positional** (#774): the sound entity is a child of the
//! emitter, so it inherits its `GlobalTransform`, and it plays through
//! rodio's spatial mixer against the one [`SpatialListener`]. That ear stands
//! where the character stands and turns with the camera ([`place_ear`]): the
//! camera is about 70 units behind him, and an ear there hears his own steps
//! as far away as everybody else's. The mixer only places a sound left or
//! right; how loud it is comes from the original's own curve, [`rolloff`]:
//! the original works the level out itself, not DirectSound
//! [F OpenVSRO, e404152d5]. An emitter without a `GlobalTransform` falls back
//! to the old non-positional spawn rather than warning once per sound.
//!
//! Two deviations (ADR-0009), both deliberate:
//!
//! * **Every animation sound is 3D, not just the flagged ones.** The original
//!   marks only 533 of its 22,051 sound buffers `0x90` (CTRL3D|CTRLVOLUME);
//!   the rest are `0xC0` (CTRLPAN|CTRLVOLUME, 2D). Those flags live in the
//!   Sound entry's 11-dword config header, which our track scanner
//!   (`assets::bsr::bsr::parse_sound_mods`) deliberately does not walk — it
//!   anchors on the innermost track. Playing a mob's footstep from the mob is
//!   what a player expects; honouring the per-entry flag needs the scanner to
//!   retain the header first and is a follow-up, not a reason to stay flat.
//! * **The volume is a share of the level, it does not squeeze the curve.** In
//!   the original the volume slider and a sound's own volume squeeze the range
//!   above −30 dB [F OpenVSRO, e404152d5]. Here they apply as to every sound
//!   of the client, in one place ([`audio_events::spawn_sound`]).

use bevy::animation::graph::AnimationNodeIndex;
use bevy::animation::{ActiveAnimation, AnimationPlayer};
use bevy::app::{App, Plugin, PostUpdate, Startup, Update};
use bevy::asset::AssetServer;
use bevy::audio::{AudioSinkPlayback, SpatialAudioSink, SpatialListener, SpatialScale, Volume};
use bevy::ecs::hierarchy::ChildOf;
use bevy::prelude::{
    Commands, Component, Entity, GlobalTransform, IntoScheduleConfigs, Message, MessageReader,
    Name, Or, Query, Res, Single, Transform, With, Without,
};
use bevy::transform::TransformSystems;

use crate::commands::{AnimationLibrary, AnimationSounds};
use crate::plugins::animation_culling::PausedAnimationGraph;
use crate::plugins::audio_events::{self, Channel};
use crate::plugins::camera::{main_world_camera, WorldCameras};
use crate::plugins::player::Player;
use crate::plugins::settings::options::GameOptions;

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

/// A sound spawned by [`play_animation_sounds`], to count it against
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
/// it is 1.0, which the original gives the sounds of the skills; it keeps such
/// a factor for each sound [F OpenVSRO, e404152d5].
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

/// The [`SoundDistanceFactor`] of `entity` or of the nearest of its parents
/// that has one, else 1.0.
fn distance_factor(
    mut entity: Entity,
    carriers: &Query<(Option<&SoundDistanceFactor>, Option<&ChildOf>)>,
) -> f32 {
    loop {
        match carriers.get(entity) {
            Ok((Some(factor), _)) => return factor.0,
            Ok((None, Some(parent))) => entity = parent.parent(),
            _ => return 1.0,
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
    ear: Single<&GlobalTransform, With<SpatialListener>>,
    mut voices: Query<(
        &GlobalTransform,
        &AnimationSoundVoice,
        &mut SpatialAudioSink,
    )>,
) {
    for (emitter, voice, mut sink) in &mut voices {
        let distance = emitter.translation().distance(ear.translation()) * voice.factor;
        sink.set_volume(voice.volume * Volume::Linear(rolloff(distance)));
    }
}

/// Playhead bookkeeping for [`AnimationSounds`]: which clip was playing last
/// frame and how far into it we already fired tracks.
#[derive(Component, Default)]
pub struct AnimationSoundCursor {
    node: Option<AnimationNodeIndex>,
    last_ms: u32,
}

/// Whether a track at `key_time_ms` becomes due this frame.
///
/// `previous_ms` is the playhead position the last frame fired up to, and
/// `now_ms` the current one. A clip that just started (or changed) has no
/// previous position and fires everything up to the current playhead, which
/// is the 0 ms tracks in practice. A wrapped playhead (`now < previous`)
/// means the clip looped, so the tail of the lap and the head of the new one
/// are both due.
pub fn sound_track_is_due(previous_ms: Option<u32>, now_ms: u32, key_time_ms: u32) -> bool {
    match previous_ms {
        None => key_time_ms <= now_ms,
        Some(previous_ms) if now_ms >= previous_ms => {
            key_time_ms > previous_ms && key_time_ms <= now_ms
        }
        Some(previous_ms) => key_time_ms > previous_ms || key_time_ms <= now_ms,
    }
}

/// A sound that something in the world makes now and that none of its
/// animations holds: that of a skill or of a blow. It wants a voice like the
/// others.
#[derive(Message, Clone)]
pub struct WorldSound {
    pub emitter: Entity,
    /// Path inside Data.pk2.
    pub path: String,
    /// 1.0 is as loud as the file.
    pub volume: f32,
}

/// A sound that wants one of the [`MAX_ANIMATION_SOUNDS`] voices.
enum Sound<'a> {
    Playing(Entity),
    Due(Due<'a>),
}

/// A sound that begins this frame.
struct Due<'a> {
    emitter: Entity,
    /// Whether the emitter has a place.
    spatial: bool,
    path: &'a str,
    volume: f32,
    /// Its emitter's [`SoundDistanceFactor`].
    factor: f32,
}

/// Fires the tracks of the playing animation whose keytime the playhead
/// crossed this frame. When there are more sounds than voices, the nearest are
/// heard, and so always his own: he is where the ear is. The others do not
/// start, or stop.
#[allow(clippy::too_many_arguments)]
pub fn play_animation_sounds(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    options: Res<GameOptions>,
    // `Without<PausedAnimationGraph>` is the same distance gate
    // `AnimationCullingPlugin` applies to the animation itself. That plugin
    // freezes a distant rig by removing its `AnimationGraphHandle`, but leaves
    // `AnimationPlayer` in place — so without this filter the loop below still
    // ran the `library.entries` scan, with an `is_playing_animation` lookup per
    // entry, for every animated prop out to the terrain *unload* boundary, and
    // found nothing every time. A culled rig is not animating, so it has no
    // keytimes to cross.
    mut wrappers: Query<
        (
            Entity,
            &AnimationPlayer,
            &AnimationLibrary,
            &AnimationSounds,
            &mut AnimationSoundCursor,
            Option<&GlobalTransform>,
        ),
        Without<PausedAnimationGraph>,
    >,
    mut made: MessageReader<WorldSound>,
    places: Query<&GlobalTransform>,
    carriers: Query<(Option<&SoundDistanceFactor>, Option<&ChildOf>)>,
    listeners: Query<&GlobalTransform, With<SpatialListener>>,
    // only voices actually playing: a sound whose file failed to load never
    // gets a sink, and must not hold a voice forever
    voices: Query<
        (Entity, &GlobalTransform, &AnimationSoundVoice),
        Or<(
            With<bevy::audio::AudioSink>,
            With<bevy::audio::SpatialAudioSink>,
        )>,
    >,
) {
    let playback = audio_events::playback(&options.audio, Channel::Effect, 1.0);
    let listener = listeners.iter().next().map(GlobalTransform::translation);
    let distance = |emitter: Option<&GlobalTransform>| match (listener, emitter) {
        (Some(listener), Some(emitter)) => emitter.translation().distance(listener),
        _ => 0.0,
    };
    let mut by_distance: Vec<(f32, Sound)> = voices
        .iter()
        .map(|(entity, emitter, voice)| {
            let distance = distance(Some(emitter)) * voice.factor;
            (distance, Sound::Playing(entity))
        })
        .collect();

    for (entity, player, library, sounds, mut cursor, emitter_transform) in &mut wrappers {
        let playing = library.showing(player);
        let Some(entry) = playing else {
            cursor.node = None;
            continue;
        };
        let Some(active) = player.animation(entry.node) else {
            cursor.node = None;
            continue;
        };

        let now_ms = seek_time_ms(active);
        let previous_ms = (cursor.node == Some(entry.node)).then_some(cursor.last_ms);
        cursor.node = Some(entry.node);
        cursor.last_ms = now_ms;

        // muted FX still advances the cursor, so unmuting does not replay
        // everything the clip passed while it was silent
        if playback.is_none() {
            continue;
        }
        let Some(tracks) = sounds.0.get(&(entry.group.clone(), entry.anim_type)) else {
            continue;
        };
        let mut crossed = tracks
            .iter()
            .filter(|track| sound_track_is_due(previous_ms, now_ms, track.key_time_ms))
            .peekable();
        // the parents are looked up only for a track that is due
        if crossed.peek().is_none() {
            continue;
        }
        // too far to hear (the cursor above has still advanced)
        let factor = distance_factor(entity, &carriers);
        let distance = distance(emitter_transform) * factor;
        if distance >= SOUND_CULL_DISTANCE {
            continue;
        }
        for track in crossed {
            let due = Due {
                emitter: entity,
                spatial: emitter_transform.is_some(),
                path: &track.path,
                volume: 1.0,
                factor,
            };
            by_distance.push((distance, Sound::Due(due)));
        }
    }

    for sound in made.read() {
        // Who is gone makes no sound.
        let Ok(place) = places.get(sound.emitter) else {
            continue;
        };
        let factor = distance_factor(sound.emitter, &carriers);
        let distance = distance(Some(place)) * factor;
        if distance < SOUND_CULL_DISTANCE {
            let due = Due {
                emitter: sound.emitter,
                spatial: true,
                path: &sound.path,
                volume: sound.volume,
                factor,
            };
            by_distance.push((distance, Sound::Due(due)));
        }
    }

    let Some(playback) = playback else { return };
    by_distance.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    for (place, (distance, sound)) in by_distance.into_iter().enumerate() {
        let heard = place < MAX_ANIMATION_SOUNDS;
        match sound {
            Sound::Playing(voice) if !heard => commands.entity(voice).try_despawn(),
            Sound::Due(due) if heard => {
                let volume = playback.volume * Volume::Linear(due.volume);
                let path = due.path;
                // Positional only when the emitter has a transform to inherit; the
                // sound entity needs its own `Transform` for propagation to give it a
                // `GlobalTransform` at all, and rodio warns and plays from the origin
                // when a spatial source has none.
                let source = asset_server.load(format!("data://{path}"));
                let due_sound = audio_events::Sound {
                    gain: due.volume * rolloff(distance),
                    spatial: due
                        .spatial
                        .then_some(SpatialScale::new(SPATIAL_SCALE * due.factor)),
                    ..audio_events::Sound::new(source, Channel::Effect)
                };
                let started = audio_events::spawn_sound(&mut commands, &options.audio, due_sound);
                if let Some(mut voice) = started {
                    voice.insert((
                        Transform::default(),
                        Name::new(format!("anim sound: {path}")),
                        ChildOf(due.emitter),
                        AnimationSoundVoice {
                            volume,
                            factor: due.factor,
                        },
                    ));
                }
            }
            _ => {}
        }
    }
}

/// The active animation's playhead in milliseconds.
fn seek_time_ms(active: &ActiveAnimation) -> u32 {
    (active.seek_time().max(0.0) * 1000.0) as u32
}

pub struct AnimationSoundsPlugin;

impl Plugin for AnimationSoundsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<WorldSound>()
            .add_systems(Startup, spawn_ear)
            .add_systems(Update, (play_animation_sounds, follow_distance))
            // with the character where he is this frame, as the camera follows him
            .add_systems(PostUpdate, place_ear.before(TransformSystems::Propagate));
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::bsr::resource::SoundModEntry;
    use crate::commands::AnimationLibraryEntry;
    use bevy::audio::{AudioSink, AudioSource};
    use bevy::camera::{Camera, Camera3d, RenderTarget};
    use bevy::prelude::{AssetApp, AssetPlugin, MinimalPlugins, Vec3, World};
    use bevy::window::WindowRef;
    use rodio::buffer::SamplesBuffer;
    use rodio::source::Spatial;

    /// A clip that just started fires its 0 ms tracks and nothing later.
    #[test]
    fn sound_track_fires_on_animation_start() {
        assert!(sound_track_is_due(None, 0, 0));
        assert!(!sound_track_is_due(None, 0, 347));
        // a clip entered mid-way (blend/seek) does not replay its whole past
        // twice: everything up to the playhead fires exactly once
        assert!(sound_track_is_due(None, 400, 347));
        assert!(!sound_track_is_due(Some(400), 500, 347));
    }

    /// The tombstone's death thud (347 ms) fires exactly once per lap of a
    /// looping clip — the reason this is a playhead crossing and not a timer
    /// started at clip start.
    #[test]
    fn sound_track_is_due_once_per_loop() {
        assert!(!sound_track_is_due(Some(100), 300, 347));
        assert!(sound_track_is_due(Some(300), 400, 347));
        assert!(!sound_track_is_due(Some(400), 900, 347));
        // playhead wrapped (1000 ms clip): the new lap crosses 347 again
        assert!(sound_track_is_due(Some(900), 400, 347));
        // ... and a track before the wrap point is not fired twice
        assert!(!sound_track_is_due(Some(900), 100, 347));
        assert!(sound_track_is_due(Some(900), 100, 950));
    }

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

    /// Somebody whose clip starts this frame, with a sound at its start.
    fn step(world: &mut World, path: &str, at: Vec3) {
        let node = AnimationNodeIndex::new(1);
        let mut player = AnimationPlayer::default();
        player.play(node);
        let entry = AnimationLibraryEntry {
            group: String::new(),
            anim_type: 0,
            label: String::new(),
            node,
            events: Vec::new(),
        };
        let track = SoundModEntry {
            path: path.into(),
            key_time_ms: 0,
            group: String::new(),
            anim_type: 0,
        };
        let tracks = std::iter::once(((String::new(), 0), vec![track]));
        world.spawn((
            player,
            AnimationLibrary {
                entries: vec![entry],
            },
            AnimationSounds(tracks.collect()),
            AnimationSoundCursor::default(),
            GlobalTransform::from_translation(at),
        ));
    }

    /// An app with an ear in it.
    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<AudioSource>()
            .init_resource::<GameOptions>()
            .add_message::<WorldSound>()
            .add_systems(Update, play_animation_sounds);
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
            world.write_message(WorldSound {
                emitter,
                path: path.to_string(),
                volume: 1.0,
            });
        }
        app.update();
        assert_eq!(started(&mut app), ["anim sound: fire"]);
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
        step(world, "own", Vec3::ZERO);
        step(world, "far", Vec3::X * 90.0);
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
            world.write_message(WorldSound {
                emitter,
                path: path.to_string(),
                volume: 1.0,
            });
        }
        app.update();
        let mut started = started(&mut app);
        started.sort();
        assert_eq!(started, ["anim sound: carried", "anim sound: near"]);
    }
}
