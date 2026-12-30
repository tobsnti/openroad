//! Fireworks over the town around New Year's midnight (`graphics.fireworks`).
//!
//! **Ours**, a wanted deviation (ADR-0009) the user asked for on 2026-12-28: in
//! the original, fireworks are only the items a player fires
//! (`ITEM_ETC_FIREWORK_*` in `itemdata_5000.txt`). `off` gives that back.
//!
//! Idea: a rocket is one of those items' own rows in `skilleffect.txt`, played
//! the way a used item's are (`skills::item_use`). The effect carries the climb
//! (its `pokjuk01*.ban` lifts it 30 to 40 m in 1.3 s) and the burst, the rows
//! give the sounds their times, so a show only decides when and where one
//! starts: at the player's height around the player, while the player is in a
//! town by `regioninfo.txt` ([`PlayerPlace::in_a_town`]) and the server's clock
//! ([`ServerClock`]) says it is New Year. The server's clock and not the
//! computer's, so that all players of a world see the show at the same time: no
//! packet announces New Year, as 0x34BA does the winter event.

use std::f32::consts::TAU;
use std::ops::Range;

use bevy::prelude::*;
use packets::date::unix_seconds;
use rand::Rng;

use crate::commands::SkeletonBinding;
use crate::plugins::animation_sounds::SoundDistanceFactor;
use crate::plugins::config::graphics::Fireworks;
use crate::plugins::config::ClientConfig;
use crate::plugins::net::server_clock::ServerClock;
use crate::plugins::player::Player;
use crate::plugins::player_place::PlayerPlace;
use crate::plugins::skills::status::spawn_buff_auras;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;
use crate::util::date::civil;

/// The firework items that burst high, by their rows in `skilleffect.txt`
/// (`BOOMB` as the data spells it): the four coloured bombs, the cross star and
/// the star shower. The tadpole and the chain bomb climb only 10 to 15 m and
/// would burst between the houses.
const ROCKETS: [&str; 6] = [
    "ITEM_ETC_FIREWORK_BOOMB_R",
    "ITEM_ETC_FIREWORK_BOOMB_G",
    "ITEM_ETC_FIREWORK_BOOMB_B",
    "ITEM_ETC_FIREWORK_BOOMB_V",
    "ITEM_ETC_FIREWORK_CROSS_STAR",
    "ITEM_ETC_FIREWORK_STAR_SHOWER",
];

/// The show runs from five minutes before to half an hour after midnight, in
/// seconds. **Ours**: the last minutes of the old year and the first half hour
/// of the new one.
const BEFORE: i64 = 5 * 60;
const AFTER: i64 = 30 * 60;

/// Seconds between two rockets. **Ours**: about one a second reads as a show
/// and leaves the town visible between the bursts.
const INTERVAL: Range<f32> = 0.5..1.5;

/// How far from the player a rocket starts, in world units (ten to the metre).
/// **Ours**: near enough that a burst 30 to 40 m up is in the usual camera's
/// picture, far enough that it does not burst on the player's head. Its sounds
/// carry that far by [`ROCKET_SOUND_FACTOR`].
const DISTANCE: Range<f32> = 200.0..600.0;

/// How many times a rocket's distance from the ear counts for its sounds
/// ([`SoundDistanceFactor`]). **Ours**, as the show is: at 1.0 no rocket beyond
/// 300 units would be heard. At 0.39 the nearest (200 units) counts as 78 and
/// plays at full level, the farthest (600) counts as 234 and plays at -20 dB,
/// still 10 dB above the curve's floor (`animation_sounds::SOUND_FLOOR_DB`).
const ROCKET_SOUND_FACTOR: f32 = 0.39;

pub struct FireworksPlugin;

impl Plugin for FireworksPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                launch.run_if(in_state(SceneState::GameWorld).and_then(show_is_on)),
                clear_rockets,
            ),
        );
    }
}

fn show_is_on(config: Res<ClientConfig>, clock: Res<ServerClock>, place: PlayerPlace) -> bool {
    scheduled(config.graphics.fireworks, clock.now()) && place.in_a_town()
}

/// Whether the switch has the show on at `now`, the server's seconds since 1970.
fn scheduled(mode: Fireworks, now: u64) -> bool {
    match mode {
        Fireworks::NewYear => around_midnight(now),
        Fireworks::Always => true,
        Fireworks::Off => false,
    }
}

/// Whether `now` lies in the show around a New Year's midnight. A clock still in
/// 1970 has not heard from the server, whose years start at 2000
/// (`ServerTime::year`).
fn around_midnight(now: u64) -> bool {
    // Only the midnight that begins the year `BEFORE` from now can be near enough.
    let [year, ..] = civil((now + BEFORE as u64) / 86_400);
    let midnight = unix_seconds([year as i64, 1, 1, 0, 0, 0]);
    year >= 2000 && (midnight - BEFORE..midnight + AFTER).contains(&(now as i64))
}

/// What a rocket's rows hang on, where it starts. It stays while it carries
/// anything: the effect, a sound still waiting or playing.
#[derive(Component)]
struct Rocket;

/// Starts a rocket whenever `wait`, the seconds until the next one, runs out.
fn launch(
    time: Res<Time>,
    players: Query<&Transform, With<Player>>,
    tables: Res<Tables>,
    skeletons: Query<&SkeletonBinding>,
    asset_server: Res<AssetServer>,
    mut wait: Local<f32>,
    mut commands: Commands,
) {
    *wait -= time.delta_secs();
    let Ok(player) = players.single() else {
        return;
    };
    if *wait > 0.0 {
        return;
    }
    let mut rng = rand::rng();
    let rocket = ROCKETS[rng.random_range(0..ROCKETS.len())];
    let Some(rows) = tables.skill_effects.get(rocket) else {
        return;
    };
    *wait = rng.random_range(INTERVAL);
    let offset = Vec2::from_angle(rng.random_range(0.0..TAU)) * rng.random_range(DISTANCE);
    let spot = player.translation + Vec3::new(offset.x, 0.0, offset.y);
    let carrier = (
        Rocket,
        SoundDistanceFactor(ROCKET_SOUND_FACTOR),
        Transform::from_translation(spot),
        Visibility::default(),
        DespawnOnExit(SceneState::GameWorld),
    );
    let carrier = commands.spawn(carrier).id();
    spawn_buff_auras(rows, carrier, &skeletons, &asset_server, &mut commands);
}

fn clear_rockets(
    rockets: Query<(Entity, Option<&Children>), With<Rocket>>,
    mut commands: Commands,
) {
    for (rocket, carried) in &rockets {
        if carried.is_none_or(|carried| carried.is_empty()) {
            commands.entity(rocket).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::TaskPoolPlugin;
    use bevy::asset::AssetPlugin;

    use super::*;
    use crate::assets::efp::JMXVEFF;
    use crate::plugins::textdata::ClientSkillEffects;

    fn at(date: [i64; 6]) -> u64 {
        unix_seconds(date) as u64
    }

    #[test]
    fn the_show_runs_from_five_to_midnight_to_half_past() {
        let outside = [
            [2026, 12, 31, 23, 54, 59],
            [2027, 1, 1, 0, 30, 0],
            [2027, 7, 1, 0, 0, 0],
            [2027, 12, 31, 0, 0, 0],
        ];
        for date in outside {
            assert!(!around_midnight(at(date)), "{date:?}");
        }
        let inside = [
            [2026, 12, 31, 23, 55, 0],
            [2027, 1, 1, 0, 0, 0],
            [2027, 1, 1, 0, 29, 59],
            [2100, 1, 1, 0, 10, 0],
        ];
        for date in inside {
            assert!(around_midnight(at(date)), "{date:?}");
        }
    }

    #[test]
    fn a_clock_that_never_heard_from_the_server_starts_no_show() {
        assert!(!around_midnight(0));
        assert!(!around_midnight(10 * 60));
    }

    #[test]
    fn the_switch_decides_before_the_clock() {
        let midnight = at([2027, 1, 1, 0, 0, 0]);
        let summer = at([2027, 7, 1, 12, 0, 0]);
        assert!(scheduled(Fireworks::NewYear, midnight));
        assert!(!scheduled(Fireworks::NewYear, summer));
        assert!(scheduled(Fireworks::Always, summer));
        assert!(!scheduled(Fireworks::Off, midnight));
    }

    #[test]
    fn the_rockets_are_heard_from_full_level_down_to_minus_20_db() {
        use crate::plugins::animation_sounds::rolloff;
        let db = |distance: f32| 20.0 * rolloff(distance * ROCKET_SOUND_FACTOR).log10();
        assert_eq!(db(DISTANCE.start), 0.0);
        let farthest = db(DISTANCE.end);
        assert!((farthest + 20.0).abs() < 0.5, "{farthest}");
    }

    #[test]
    fn a_rocket_hangs_its_rows_on_a_carrier_that_goes_with_them() {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<JMXVEFF>()
            .init_resource::<Time>()
            .insert_resource(Tables {
                skill_effects: ClientSkillEffects::from_emissions(
                    &ROCKETS.map(|rocket| [rocket, "ACT_S", "rocket.efp", "none"]),
                ),
                ..default()
            })
            .add_systems(Update, (launch, clear_rockets).chain());
        app.world_mut().spawn((Player, Transform::default()));
        app.update();

        let world = app.world_mut();
        let mut rockets = world.query_filtered::<&Children, With<Rocket>>();
        let carried = rockets.single(world).unwrap();
        assert_eq!(carried.len(), 1, "the effect of its one row");
        let effect = carried[0];
        world.despawn(effect);
        app.update();
        let world = app.world_mut();
        let mut rockets = world.query_filtered::<(), With<Rocket>>();
        assert_eq!(rockets.iter(world).count(), 0);
    }
}
