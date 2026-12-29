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
//! While the winter event runs (`0x34BA`, and in the own record `0x3013` for who comes in
//! later) it snows everywhere, and the player reads when it begins and ends
//! [F OpenVSRO, e404152d5].
//!
//! Not gated on `GameState::Game`: a packet that arrives on the same frame as the
//! change of state is kept. Leaving the world drops the weather.

use bevy::prelude::*;
use bevy_inspector_egui::prelude::ReflectInspectorOptions;
use bevy_inspector_egui::InspectorOptions;
use packets::agent::ingame::{
    ServerEventUpdate, WeatherUpdate, SNOW_EVENT, WEATHER_CLEAR, WEATHER_RAIN, WEATHER_SNOW,
};

use crate::plugins::error_text::Shown;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::news::{News, NewsTeller, Row};
use crate::plugins::player::Player;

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

/// Whether the winter event runs, and the weather that is there without it.
#[derive(Resource, Debug, Default)]
pub struct WinterEvent {
    runs: bool,
    zone: Weather,
}

/// The weather of the event [F OpenVSRO, e404152d5].
const EVENT_SNOW: Weather = Weather {
    kind: WEATHER_SNOW,
    intensity: 20,
};

const EVENT_BEGINS: Row = Row(Shown::Both, "UIIT_MSG_EVENT_START", "Event has started.");
const EVENT_ENDS: Row = Row(Shown::Both, "UIIT_MSG_EVENT_END", "Event has ended.");
/// For who comes in while it runs.
const EVENT_RUNS: Row = Row(Shown::Line, EVENT_BEGINS.1, EVENT_BEGINS.2);

/// Applies `0x3809`, `0x34BA` and the events of a fresh `0x3013` to [`Weather`]. It writes
/// only a change: a server may repeat the first every 10 s.
pub fn apply_weather_update(
    mut updates: MessageReader<WeatherUpdate>,
    mut events: MessageReader<ServerEventUpdate>,
    entries: Query<&CharacterInfo, (With<Player>, Added<CharacterInfo>)>,
    mut event: ResMut<WinterEvent>,
    mut weather: ResMut<Weather>,
    mut news: NewsTeller,
) {
    if updates.is_empty() && events.is_empty() && entries.is_empty() {
        return;
    }
    for update in updates.read() {
        let kind = match update.weather_type {
            kind @ (WEATHER_RAIN | WEATHER_SNOW) => kind,
            _ => WEATHER_CLEAR,
        };
        event.zone = Weather {
            kind,
            intensity: update.intensity,
        };
    }
    let mut entries = entries.iter().filter_map(|info| info.extras.as_ref());
    if entries.any(|extras| extras.events.contains(&SNOW_EVENT)) {
        event.runs = true;
        news.tell(News(EVENT_RUNS, Vec::new()));
    }
    for update in events.read().filter(|update| update.event == SNOW_EVENT) {
        let runs = update.state == 1;
        if event.runs != runs {
            event.runs = runs;
            let row = if runs { EVENT_BEGINS } else { EVENT_ENDS };
            news.tell(News(row, Vec::new()));
        }
    }
    let there = if event.runs { EVENT_SNOW } else { event.zone };
    weather.set_if_neq(there);
}

/// Leaving the world drops the weather (see the module doc).
pub fn reset_weather(mut weather: ResMut<Weather>, mut event: ResMut<WinterEvent>) {
    *weather = Weather::default();
    *event = WinterEvent::default();
}

#[cfg(test)]
mod tests {
    use packets::agent::character_data::PlayerExtras;

    use super::*;

    fn app() -> App {
        let mut app = App::new();
        app.init_resource::<Weather>()
            .init_resource::<WinterEvent>()
            // In the real app these come from the `packets!` registration,
            // which a bare test App does not run.
            .add_message::<WeatherUpdate>()
            .add_message::<ServerEventUpdate>()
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

    /// The zone's own weather goes on, and shows when the event is over.
    #[test]
    fn it_snows_everywhere_while_the_winter_event_runs() {
        let mut app = app();
        let event = |app: &mut App, state| {
            app.world_mut().write_message(ServerEventUpdate {
                event: SNOW_EVENT,
                state,
            });
            app.update();
            *app.world().resource::<Weather>()
        };
        send(&mut app, WEATHER_RAIN, 90);
        assert_eq!(event(&mut app, 1), EVENT_SNOW);
        assert_eq!(send(&mut app, WEATHER_CLEAR, 60), EVENT_SNOW);
        let clear = Weather {
            kind: WEATHER_CLEAR,
            intensity: 60,
        };
        assert_eq!(event(&mut app, 0), clear);
    }

    #[test]
    fn who_comes_in_later_finds_the_winter_event_in_the_own_record() {
        let mut app = app();
        send(&mut app, WEATHER_RAIN, 90);
        let extras = PlayerExtras {
            events: vec![SNOW_EVENT],
            ..default()
        };
        let info = CharacterInfo {
            extras: Some(extras),
            ..default()
        };
        app.world_mut().spawn((Player, info));
        app.update();
        assert_eq!(*app.world().resource::<Weather>(), EVENT_SNOW);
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
        .init_resource::<WinterEvent>()
        .add_systems(Update, reset_weather);
        app.update();
        assert_eq!(*app.world().resource::<Weather>(), Weather::default());
    }
}
