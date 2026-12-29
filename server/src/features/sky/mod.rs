//! What a client shows of the sky over its character: the weather (0x3809) and
//! the time of day (0x3027). Of the two clocks it is told about ([`crate::clock`]),
//! the other one goes out here as well (0x34BE).
//!
//! Idea: a climate has one weather, which changes by itself ([`climate`]), and a
//! client is told whenever the weather over its character is not what it was
//! told last. That is when the character comes into the game, when it walks into
//! another climate and when the weather changes. The original also repeats it in
//! every region a character walks into [F OpenVSRO, e404152d5]. Without the
//! user's `refclimate.tsv` there is no weather, and the clients' sky is clear.
//!
//! Two festivals change it: `snow` lets it snow everywhere, and in `winter` rain falls as snow.

mod climate;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use packets::agent::ingame::{
    CelestialUpdate, ServerEventUpdate, WeatherUpdate, SNOW_EVENT, WEATHER_RAIN, WEATHER_SNOW,
};
use packets::Packet;

use crate::clock::{game_time, server_time, unix_now};
use crate::registrar::{Festival, Registrar};
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::world::World;
use climate::Climate;

/// How often the climates change [F OpenVSRO, e404152d5], and how often the
/// characters are looked at.
const CHANGES: u64 = 10 * STEPS_PER_SECOND;
const LOOKS: u64 = STEPS_PER_SECOND;

/// How often a client is told the time, which it counts on by itself. A captured
/// one was told every 23:52 min [V capture, peer vSRO].
const TIMES: u64 = 24 * 60 * STEPS_PER_SECOND;

/// How often a client is told the server's time, after which it says when something
/// ends: six in a row came ten minutes apart [V capture, peer vSRO].
const CLOCKS: u64 = 10 * 60 * STEPS_PER_SECOND;

/// The climate around Alexandria, too warm for snow.
const NILE_DELTA: u32 = 4001;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Weather>();
    r.on_start(begin);
    r.timer(Stage::World, pass);
    r.on_enter(|world, uid| {
        let session = world.session_of(uid);
        if let (Some(session), true) = (session, world.state::<Weather>().snows) {
            world.send(session, snow_event(true));
        }
    });
    r.on_leave(|world, uid| {
        world.state_mut::<Weather>().told.remove(&uid);
    });
    r.festival(Festival {
        name: "snow",
        days: [(12, 24), (1, 1)],
        turn: snow,
    });
    r.festival(Festival {
        name: "winter",
        days: [(12, 1), (2, 29)],
        turn: |world, begins| world.state_mut::<Weather>().winter = begins,
    });
}

#[derive(Default)]
struct Weather {
    /// By the climates' ids.
    climates: BTreeMap<u32, Climate>,
    /// What the client of each character was told last, by its uid.
    told: BTreeMap<u32, WeatherUpdate>,
    /// Its own, so that no draw of the others changes with the weather.
    chance: fastrand::Rng,
    /// Whether it snows everywhere ([`snow`]).
    snows: bool,
    /// Whether rain falls as snow ([`in_winter`]).
    winter: bool,
}

fn begin(world: &mut World) {
    let mut chance = world.chance().clone();
    let now = world.steps();
    let rows = world.refdata().climates().iter();
    let climates = rows.map(|row| (row.id, Climate::new(*row, now, &mut chance)));
    let climates = climates.collect();
    let weather = world.state_mut::<Weather>();
    (weather.climates, weather.chance) = (climates, chance);
}

fn pass(world: &mut World) {
    let now = world.steps();
    if fires(now, CHANGES) {
        let Weather {
            climates, chance, ..
        } = world.state_mut();
        for climate in climates.values_mut() {
            climate.pass(now, chance);
        }
    }
    if fires(now, LOOKS) {
        tell(world);
    }
    if fires(now, TIMES) {
        let (day, hour, minute) = game_time(now);
        let time = CelestialUpdate { day, hour, minute };
        tell_everybody(world, Packet::CelestialUpdate(time));
    }
    if fires(now, CLOCKS) {
        tell_everybody(world, Packet::ServerTime(server_time(unix_now())));
    }
}

/// Lets it snow everywhere, whatever the climates are at, or ends that. The clients hear it
/// as an event (0x34BA), also who comes in later, whom the original leaves out
/// [F OpenVSRO, e404152d5].
fn snow(world: &mut World, falls: bool) {
    world.state_mut::<Weather>().snows = falls;
    tell_everybody(world, snow_event(falls));
}

fn snow_event(falls: bool) -> Packet {
    Packet::ServerEventUpdate(ServerEventUpdate {
        event: SNOW_EVENT,
        state: falls.into(),
    })
}

fn tell_everybody(world: &mut World, packet: Packet) {
    let everybody: Vec<_> = world.players().map(|(_, player)| player.session).collect();
    world.broadcast(&everybody, packet);
}

/// The weather `now` of the climate `id` as it is in winter. A little snow is much: the one
/// climate that has snow in the user's data goes up to 10, those that have rain up to 190.
fn in_winter(id: u32, now: WeatherUpdate) -> WeatherUpdate {
    if now.weather_type != WEATHER_RAIN || id == NILE_DELTA {
        return now;
    }
    WeatherUpdate {
        weather_type: WEATHER_SNOW,
        intensity: now.intensity.div_ceil(10),
    }
}

/// Whoever is under another weather than its client knows is told.
fn tell(world: &mut World) {
    let Weather {
        climates,
        told,
        winter,
        ..
    } = world.state();
    let news = world.players().filter_map(|(uid, player)| {
        let id = world
            .refdata()
            .climate_of(player.character.position.region)?;
        let mut over = climates.get(&id)?.weather();
        if *winter {
            over = in_winter(id, over);
        }
        (told.get(&uid) != Some(&over)).then_some((uid, player.session, over))
    });
    let news: Vec<_> = news.collect();
    for (uid, session, over) in news {
        world.send(session, Packet::WeatherUpdate(over));
        world.state_mut::<Weather>().told.insert(uid, over);
    }
}
