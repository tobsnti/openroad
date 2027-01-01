//! Zone ambience: the `effectenvsnd.txt` day/night ambient lists of the zone
//! the player is standing in, played on the **environment** channel (EP-22.2,
//! #772). Sibling of `zone_bgm` (#771), which plays the same table's BGM.
//!
//! Idea: a zone's ambience is two kinds of sound in one list, and the table
//! distinguishes them with the repeat range it writes after every file:
//!
//! ```text
//!     <2> 낮
//!             <3> "night_wind.wav"      0~0     <- the bed: loop it
//!             <3> "donhwang_wind04.wav" 15~40   <- a one-shot every 15-40 s
//! ```
//!
//! `0~0` is a continuous bed and everything else is a randomly repeating
//! one-shot. That reading is a **stated inference** (ADR-0009), not a
//! documented fact: in every block of the shipped table the `0~0` entries come
//! first and a bed is never ranged, and a "repeat every 0 to 0 seconds" is the
//! only alternative reading — which would be a machine gun, not weather.
//!
//! What is deliberately *not* invented here: the day/night switch reuses the
//! existing world clock (`environment::TimeOfDay`) through the same
//! `sun_direction` the sky uses, so there is exactly one time source in the
//! client; and the zone lookup reuses `Tables::zone_sounds` with the same region
//! gate as `zone_bgm`, so a sector crossing inside one zone does not restart
//! the ambience.
//!
//! One bed goes into the next over [`FADE_SECS`], where the original cuts
//! (`audio.ambience_fades`). It is not the fade of the music (`music_fade`), which
//! ends in silence before the next track starts: wind that stops and starts again
//! is what the cut sounds like already. Most zones share one of two winds, so a bed
//! that the new list has too simply plays on. The fade is a share of the bed's
//! gain, so the sound pane and the focus apply to it as to any loop.
//!
//! Deviation (ADR-0009): the ambience is **non-positional**. The table gives a
//! zone, not a source position, so there is nothing to pan against — the
//! positional pass (#774) is about entity-emitted sounds.

use std::f32::consts::FRAC_PI_2;

use bevy::prelude::*;
use rand::Rng;

use crate::assets::textdata::zonesound::{Ambient, TimeOfDay as AmbientPhase, ZoneSound};
use crate::plugins::audio_events::{spawn_sound, Channel, Looping, Sound};
use crate::plugins::config::ClientConfig;
use crate::plugins::environment::celestial::is_night;
use crate::plugins::environment::TimeOfDay;
use crate::plugins::music_fade::FADE_SECS;
use crate::plugins::player_place::PlayerPlace;
use crate::plugins::settings::options::GameOptions;
use crate::scenes::SceneState;

/// A looping ambience bed: of the current zone, or `leaving`, on its way out.
#[derive(Component)]
pub struct ZoneAmbienceBed {
    path: String,
    /// 0.0 silent, 1.0 all of it.
    level: f32,
    leaving: bool,
}

impl ZoneAmbienceBed {
    /// Its share of the gain. Two winds have nothing in common, so their power
    /// adds up, and sine and cosine keep the sum of it the same all the way.
    fn gain(&self) -> f32 {
        (self.level * FRAC_PI_2).sin()
    }
}

/// A ranged entry of the current zone's list, with the time its next play is
/// due (seconds on `Time::elapsed_secs`).
#[derive(Debug, Clone, PartialEq)]
pub struct ScheduledAmbient {
    pub path: String,
    pub min_secs: u32,
    pub max_secs: u32,
    pub next_at: f32,
}

/// What is currently sounding, and the schedule of the ranged entries.
#[derive(Resource, Default)]
pub struct ZoneAmbienceState {
    /// Change detector for the zone lookup, exactly as in `zone_bgm`.
    pub region: Option<u16>,
    pub zone: Option<String>,
    pub phase: Option<AmbientPhase>,
    pub scheduled: Vec<ScheduledAmbient>,
}

/// Day while the sun is above the horizon, night below — read off the same
/// `sun_direction` curve the sky and the celestial bodies use, so the ambience
/// can never disagree with what the player sees.
pub fn phase_at(t: f32) -> AmbientPhase {
    if is_night(t) {
        AmbientPhase::Night
    } else {
        AmbientPhase::Day
    }
}

/// When the ambience has to be rebuilt: a different zone, or the same zone
/// crossing into its other list. `None` for either side means "nothing is
/// playing"/"no zone here", both of which are changes only if the other side
/// says something else.
pub fn ambience_changed(
    playing: (Option<&str>, Option<AmbientPhase>),
    zone: Option<&ZoneSound>,
    phase: AmbientPhase,
) -> bool {
    playing.0 != zone.map(|z| z.name.as_str()) || playing.1 != Some(phase)
}

/// Next due time of a ranged entry: `now` plus a uniform draw from its own
/// `min..=max` window. `roll` returns a 0..=1 fraction, so the scheduler is
/// testable without a rng.
pub fn next_at(entry_min: u32, entry_max: u32, now: f32, roll: f32) -> f32 {
    let (min, max) = (
        entry_min.min(entry_max) as f32,
        entry_max.max(entry_min) as f32,
    );
    now + min + (max - min) * roll.clamp(0.0, 1.0)
}

/// The ranged entries of a list, scheduled from `now`. Continuous (`0~0`)
/// entries are **not** in here: they are beds, they loop, and a bed that ever
/// gets rescheduled would restart mid-note.
pub fn schedule(
    ambients: &[Ambient],
    now: f32,
    mut roll: impl FnMut() -> f32,
) -> Vec<ScheduledAmbient> {
    ambients
        .iter()
        .filter(|a| !a.is_continuous())
        .map(|a| ScheduledAmbient {
            path: a.asset_path(),
            min_secs: a.min_secs,
            max_secs: a.max_secs,
            next_at: next_at(a.min_secs, a.max_secs, now, roll()),
        })
        .collect()
}

/// Restarts the ambience when the player changes zone or the world clock
/// crosses dawn/dusk.
pub fn update_zone_ambience(
    place: PlayerPlace,
    options: Res<GameOptions>,
    time_of_day: Res<TimeOfDay>,
    time: Res<Time>,
    asset_server: Res<AssetServer>,
    mut playing: Query<&mut ZoneAmbienceBed>,
    mut state: ResMut<ZoneAmbienceState>,
    mut commands: Commands,
) {
    let phase = phase_at(time_of_day.t);
    let Some(at) = place.get() else {
        return;
    };
    // The cheap gate: same sector and same phase cannot change anything.
    if state.region == Some(at.region) && state.phase == Some(phase) {
        return;
    }
    state.region = Some(at.region);

    let zone = place.zone(at);
    if !ambience_changed((state.zone.as_deref(), state.phase), zone, phase) {
        return;
    }

    let ambients = zone.map_or(&[][..], |zone| zone.ambients(phase));
    let starting = hand_over(ambients, &mut playing);
    state.phase = Some(phase);
    state.zone = zone.map(|z| z.name.clone());

    let Some(zone) = zone else {
        state.scheduled.clear();
        return;
    };
    let now = time.elapsed_secs();
    let mut rng = rand::rng();
    state.scheduled = schedule(ambients, now, || rng.random::<f32>());

    let bed_count = starting.len();
    for path in starting {
        let sound = Sound {
            gain: 0.0,
            ..Sound::new(asset_server.load(path.clone()), Channel::AmbientBed)
        };
        if let Some(mut started) = spawn_sound(&mut commands, &options.audio, sound) {
            let bed = ZoneAmbienceBed {
                path,
                level: 0.0,
                leaving: false,
            };
            started.insert((bed, Name::from("Zone Ambience Bed")));
        }
    }
    info!(
        "zone {} ({:?}): {bed_count} new ambience bed(s), {} scheduled one-shot(s)",
        zone.name,
        phase,
        state.scheduled.len()
    );
}

/// Sends the beds out that `ambients` does not have, and keeps or takes back
/// those it has. Returns the paths of the beds that are still to start.
fn hand_over(ambients: &[Ambient], playing: &mut Query<&mut ZoneAmbienceBed>) -> Vec<String> {
    let beds = ambients.iter().filter(|a| a.is_continuous());
    let mut wanted: Vec<String> = beds.map(Ambient::asset_path).collect();
    for mut bed in playing {
        let place = wanted.iter().position(|path| *path == bed.path);
        bed.leaving = place.is_none();
        if let Some(place) = place {
            wanted.remove(place);
        }
    }
    wanted
}

/// Moves each bed towards all of it or towards silence, where it ends. Without
/// `audio.ambience_fades` it gets there at once.
fn fade_beds(
    time: Res<Time>,
    config: Res<ClientConfig>,
    mut beds: Query<(Entity, &mut ZoneAmbienceBed, &mut Looping, Has<AudioSink>)>,
    mut commands: Commands,
) {
    let step = if config.audio.ambience_fades {
        time.delta_secs() / FADE_SECS
    } else {
        1.0
    };
    for (entity, mut bed, mut looping, sounds) in &mut beds {
        if bed.leaving {
            bed.level -= step;
            // one whose file never loaded has nothing to fade
            if bed.level <= 0.0 || !sounds {
                commands.entity(entity).despawn();
                continue;
            }
        } else if sounds && bed.level < 1.0 {
            bed.level = (bed.level + step).min(1.0);
        } else {
            continue;
        }
        looping.gain = bed.gain();
    }
}

/// Fires the ranged entries whose window has elapsed and rolls their next one.
pub fn fire_scheduled_ambients(
    time: Res<Time>,
    options: Res<GameOptions>,
    asset_server: Res<AssetServer>,
    mut state: ResMut<ZoneAmbienceState>,
    mut commands: Commands,
) {
    if state.scheduled.is_empty() {
        return;
    }
    let now = time.elapsed_secs();
    // A muted channel still advances the schedule (same reasoning as the
    // animation-sound cursor): unmuting must not dump every missed one-shot.
    let mut rng = rand::rng();
    for entry in state.scheduled.iter_mut() {
        if now < entry.next_at {
            continue;
        }
        let sound = Sound::new(asset_server.load(entry.path.clone()), Channel::Ambient);
        if let Some(mut playing) = spawn_sound(&mut commands, &options.audio, sound) {
            playing.insert(Name::new(format!("zone ambience: {}", entry.path)));
        }
        entry.next_at = next_at(entry.min_secs, entry.max_secs, now, rng.random::<f32>());
    }
}

/// Leaving the world silences the ambience and forgets the zone.
fn cleanup_zone_ambience(
    beds: Query<Entity, With<ZoneAmbienceBed>>,
    mut state: ResMut<ZoneAmbienceState>,
    mut commands: Commands,
) {
    for entity in beds.iter() {
        commands.entity(entity).despawn();
    }
    *state = ZoneAmbienceState::default();
}

/// Self-registration (#558). Live game world only, like `zone_bgm`.
pub struct ZoneAmbiencePlugin;

impl Plugin for ZoneAmbiencePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ZoneAmbienceState>()
            .add_systems(OnExit(SceneState::GameWorld), cleanup_zone_ambience)
            .add_systems(
                Update,
                (update_zone_ambience, fade_beds, fire_scheduled_ambients)
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}

#[cfg(test)]
mod test {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::plugins::config::tests::example_config;

    /// A world in which `path` plays at `level`.
    fn playing(path: &str, level: f32) -> (World, Entity) {
        let mut world = World::new();
        world.insert_resource(example_config());
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_secs_f32(FADE_SECS / 4.0));
        world.insert_resource(time);
        let bed = spawn_bed(&mut world, path, level);
        (world, bed)
    }

    fn spawn_bed(world: &mut World, file: &str, level: f32) -> Entity {
        let bed = ZoneAmbienceBed {
            path: ambient(file, 0, 0).asset_path(),
            level,
            leaving: false,
        };
        let looping = Looping {
            channel: Channel::AmbientBed,
            gain: bed.gain(),
        };
        let sink = AudioSink::new(rodio::Player::new().0);
        world.spawn((bed, looping, sink)).id()
    }

    fn enter(world: &mut World, ambients: Vec<Ambient>) -> Vec<String> {
        let go = move |mut beds: Query<&mut ZoneAmbienceBed>| hand_over(&ambients, &mut beds);
        world.run_system_once(go).unwrap()
    }

    fn gain(world: &World, bed: Entity) -> Option<f32> {
        world.get::<Looping>(bed).map(|looping| looping.gain)
    }

    #[test]
    fn one_bed_goes_as_the_other_comes_and_the_power_stays() {
        let (mut world, old) = playing("day_wind.wav", 1.0);
        let new = ambient("night_wind.wav", 0, 0);
        assert_eq!(enter(&mut world, vec![new.clone()]), [new.asset_path()]);
        let new = spawn_bed(&mut world, "night_wind.wav", 0.0);
        for _ in 0..3 {
            world.run_system_once(fade_beds).unwrap();
            let [old, new] = [old, new].map(|bed| gain(&world, bed).unwrap());
            assert!((old * old + new * new - 1.0).abs() < 1e-5, "{old} {new}");
        }
        world.run_system_once(fade_beds).unwrap();
        assert_eq!(gain(&world, old), None);
        assert_eq!(gain(&world, new), Some(1.0));
    }

    /// Over a border and back again: the bed turns where it is, and is not
    /// started a second time.
    #[test]
    fn a_bed_that_is_wanted_again_comes_back_from_where_it_is() {
        let (mut world, bed) = playing("night_wind.wav", 1.0);
        assert!(enter(&mut world, day_list()).is_empty());
        world.run_system_once(fade_beds).unwrap();
        assert_eq!(gain(&world, bed), Some(1.0));

        enter(&mut world, vec![]);
        world.run_system_once(fade_beds).unwrap();
        world.run_system_once(fade_beds).unwrap();
        assert!(enter(&mut world, day_list()).is_empty());
        world.run_system_once(fade_beds).unwrap();
        let level = world.get::<ZoneAmbienceBed>(bed).unwrap().level;
        assert!((level - 0.75).abs() < 1e-5, "{level}");
    }

    #[test]
    fn without_fades_a_bed_is_there_or_gone_at_once() {
        let (mut world, old) = playing("day_wind.wav", 1.0);
        world.resource_mut::<ClientConfig>().audio.ambience_fades = false;
        enter(&mut world, vec![]);
        let new = spawn_bed(&mut world, "night_wind.wav", 0.0);
        world.run_system_once(fade_beds).unwrap();
        assert_eq!(gain(&world, old), None);
        assert_eq!(gain(&world, new), Some(1.0));
    }

    fn ambient(file: &str, min: u32, max: u32) -> Ambient {
        Ambient {
            file: file.to_string(),
            min_secs: min,
            max_secs: max,
        }
    }

    /// The 도적마을 day block of the user's `effectenvsnd.txt`, shape-for-shape:
    /// a `0~0` bed first, then two ranged entries.
    fn day_list() -> Vec<Ambient> {
        vec![
            ambient("night_wind.wav", 0, 0),
            ambient("donhwang_wind04.wav", 15, 40),
            ambient("night_bird01.wav", 30, 60),
        ]
    }

    #[test]
    fn continuous_beds_are_never_scheduled() {
        let scheduled = schedule(&day_list(), 100.0, || 0.5);
        assert_eq!(scheduled.len(), 2);
        assert!(scheduled.iter().all(|s| !s.path.contains("night_wind.wav")));
        assert_eq!(scheduled[0].path, "data://prim/snd/env/donhwang_wind04.wav");
    }

    #[test]
    fn a_ranged_entry_is_due_only_inside_its_own_window() {
        let now = 100.0;
        // the extremes of the draw are exactly the table's own bounds
        assert_eq!(next_at(15, 40, now, 0.0), 115.0);
        assert_eq!(next_at(15, 40, now, 1.0), 140.0);
        assert_eq!(next_at(15, 40, now, 0.5), 127.5);
        // and a garbage roll cannot escape the window
        assert_eq!(next_at(15, 40, now, -3.0), 115.0);
        assert_eq!(next_at(15, 40, now, 7.0), 140.0);

        for roll in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let due = schedule(&day_list(), now, || roll)[0].next_at;
            assert!(
                (now + 15.0..=now + 40.0).contains(&due),
                "{due} out of window"
            );
        }
    }

    #[test]
    fn a_zone_change_and_a_dawn_crossing_both_rebuild_but_a_step_does_not() {
        let zone = ZoneSound {
            name: "도적마을".to_string(),
            kind: crate::assets::textdata::zonesound::ZoneKind::Field,
            code: None,
            bgm: None,
            day: day_list(),
            night: vec![],
        };
        // same zone, same phase -> nothing to do
        assert!(!ambience_changed(
            (Some("도적마을"), Some(AmbientPhase::Day)),
            Some(&zone),
            AmbientPhase::Day
        ));
        // same zone, the sun went down -> rebuild
        assert!(ambience_changed(
            (Some("도적마을"), Some(AmbientPhase::Day)),
            Some(&zone),
            AmbientPhase::Night
        ));
        // another zone -> rebuild
        assert!(ambience_changed(
            (Some("장안"), Some(AmbientPhase::Day)),
            Some(&zone),
            AmbientPhase::Day
        ));
        // walked off the table -> rebuild (into silence)
        assert!(ambience_changed(
            (Some("도적마을"), Some(AmbientPhase::Day)),
            None,
            AmbientPhase::Day
        ));
        // and nothing playing in an off-table region is stable
        assert!(!ambience_changed(
            (None, Some(AmbientPhase::Day)),
            None,
            AmbientPhase::Day
        ));
    }

    /// Day/night follows the sun, not a clock constant: `t` is 0 at midnight
    /// and 0.5 at noon (`environment::TimeOfDay`).
    #[test]
    fn phase_follows_the_suns_own_curve() {
        assert_eq!(phase_at(0.5), AmbientPhase::Day);
        assert_eq!(phase_at(0.0), AmbientPhase::Night);
        assert_eq!(phase_at(0.9), AmbientPhase::Night);
        assert_eq!(phase_at(0.3), AmbientPhase::Day);
    }

    /// The environment channel is what this ticket makes real: muted must be a
    /// *paused* bed (so unmuting resumes it) but no one-shot at all.
    #[test]
    fn muted_environment_pauses_the_bed_and_drops_one_shots() {
        let mut audio = crate::plugins::settings::options::AudioOptions::default();
        assert!(!audio.env_playback_settings().paused);
        assert!(audio.env_oneshot().is_some());

        audio.env_enabled = false;
        assert!(audio.env_playback_settings().paused);
        assert!(audio.env_oneshot().is_none());

        audio.env_enabled = true;
        audio.env_volume = 50;
        assert_eq!(audio.env_gain().to_linear(), 0.5);
    }
}
