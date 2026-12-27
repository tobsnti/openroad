//! `0x3809`: the weather where the character is, as the server says it. The sky
//! ([`super::EnvSample::overcast`]) and what falls from it
//! ([`super::precipitation`]) follow it.
//!
//! * Any other kind than rain and snow is a clear sky, as the original has it
//!   [V original handler].
//! * The intensity is how much of the weather there is. As the weather changes,
//!   the old kind fades out in steps of about 30 every 10 s and the kind turns at
//!   0, in 264 of 264 captured changes [V capture, peer vSRO].
//!
//! Not gated on `GameState::Game`: a packet that arrives on the same frame as the
//! change of state is kept. Leaving the world drops the weather.

use bevy::prelude::*;
use bevy_inspector_egui::prelude::ReflectInspectorOptions;
use bevy_inspector_egui::InspectorOptions;
use packets::agent::ingame::{WeatherUpdate, WEATHER_CLEAR, WEATHER_RAIN, WEATHER_SNOW};

/// The weather over the character.
#[derive(Resource, Reflect, InspectorOptions, Debug, Clone, Copy, PartialEq, Eq)]
#[reflect(Resource, InspectorOptions)]
pub struct Weather {
    /// [`WEATHER_CLEAR`], [`WEATHER_RAIN`] or [`WEATHER_SNOW`].
    pub kind: u8,
    /// At most 200 in the captures.
    pub intensity: u8,
}

impl Default for Weather {
    /// The original's own defaults [V original handler].
    fn default() -> Self {
        Self {
            kind: WEATHER_CLEAR,
            intensity: 0,
        }
    }
}

impl Weather {
    /// Whether the sky is grey: it rains or snows, however little.
    pub fn is_overcast(&self) -> bool {
        self.kind != WEATHER_CLEAR
    }
}

/// Applies `0x3809` to [`Weather`]. It writes only a change: a server may repeat
/// the packet every 10 s.
pub fn apply_weather_update(
    mut reader: MessageReader<WeatherUpdate>,
    mut weather: ResMut<Weather>,
) {
    for update in reader.read() {
        let kind = match update.weather_type {
            kind @ (WEATHER_RAIN | WEATHER_SNOW) => kind,
            _ => WEATHER_CLEAR,
        };
        weather.set_if_neq(Weather {
            kind,
            intensity: update.intensity,
        });
    }
}

/// Leaving the world drops the zone's weather (see the module doc).
pub fn reset_weather(mut weather: ResMut<Weather>) {
    *weather = Weather::default();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let mut app = App::new();
        app.init_resource::<Weather>()
            // In the real app this comes from the `packets!` registration,
            // which a bare test App does not run.
            .add_message::<WeatherUpdate>()
            .add_systems(Update, apply_weather_update);
        app
    }

    fn send(app: &mut App, weather_type: u8, intensity: u8) -> Weather {
        app.world_mut().write_message(WeatherUpdate {
            weather_type,
            intensity,
        });
        app.update();
        *app.world().resource::<Weather>()
    }

    #[test]
    fn any_other_kind_than_rain_and_snow_is_a_clear_sky() {
        let mut app = app();
        for (sent, kind) in [(0, 1), (1, 1), (2, 2), (3, 3), (4, 1), (255, 1)] {
            let weather = send(&mut app, sent, 90);
            let expected = Weather {
                kind,
                intensity: 90,
            };
            assert_eq!(weather, expected, "{sent}");
            assert_eq!(weather.is_overcast(), kind != 1, "{sent}");
        }
    }

    #[test]
    fn a_repeated_packet_does_not_mark_the_resource_changed() {
        let mut app = app();
        send(&mut app, 1, 180);
        send(&mut app, 1, 180);
        assert!(!app.world().resource_ref::<Weather>().is_changed());
    }

    #[test]
    fn leaving_the_world_drops_the_zone_weather() {
        let mut app = App::new();
        app.insert_resource(Weather {
            kind: 2,
            intensity: 120,
        })
        .add_systems(Update, reset_weather);
        app.update();
        assert_eq!(*app.world().resource::<Weather>(), Weather::default());
    }
}
