//! Who is told what of the sky, in-process.

use packets::agent::ingame::{
    ServerEventUpdate, WeatherUpdate, SNOW_EVENT, WEATHER_CLEAR, WEATHER_RAIN, WEATHER_SNOW,
};

use crate::features::festival::api::{hold, Held};
use crate::features::testing::{
    character, empty_shard, enter, frames, loading, own_record, shard, steps, wire, REGION,
};
use crate::refdata::RefData;
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

/// The regions of a dry climate, of a wet one, which is its neighbour, and of the one around
/// Alexandria, wet too.
const WET: u16 = REGION + 1;
const DELTA: u16 = REGION + 2;

/// A climate that is clear and two where it rains; all draw, at their first
/// chance after 3.5 minutes, what they are not.
fn refdata() -> RefData {
    let mut refdata = RefData::default();
    let region = |id: u16, climate: u32| format!("{id}\t0\t0\tx\tx\t1\t{climate}\t-1\n");
    refdata
        .add_regions(&(region(REGION, 1) + &region(WET, 2) + &region(DELTA, 4001)))
        .unwrap();
    let rows = "1\t1\t180\t1\t60\t600000\t0\t0\t0\t0\t120\t0\t100\n\
                2\t2\t100\t1\t60\t600000\t0\t0\t0\t0\t0\t0\t0\n\
                4001\t2\t100\t1\t60\t600000\t0\t0\t0\t0\t0\t0\t0\n";
    refdata.add_climates(rows).unwrap();
    refdata
}

fn sky(weather_type: u8, intensity: u8) -> (u16, Vec<u8>) {
    wire(WeatherUpdate {
        weather_type,
        intensity,
    })
}

/// What the client is told of the weather within three seconds.
fn told(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    steps(world, 3 * STEPS_PER_SECOND);
    let mut told = frames(world, session);
    told.retain(|(opcode, _)| *opcode == 0x3809);
    told
}

fn goes_to(world: &mut World, uid: u32, region: u16) {
    world.act(|world| {
        let player = world.player_mut(uid).unwrap();
        player.character.position.region = region;
    });
}

/// Who comes in later reads of it in the own record.
#[test]
fn the_operator_lets_it_snow() {
    let cast = ["Hero", "Late"].map(|name| character(name, 969.0, 1419.0));
    let mut world = empty_shard(refdata(), |_| {}, cast.to_vec());
    let (hero, _) = enter(&mut world, "Hero");
    let news = |world: &mut _, session| {
        let mut seen = frames(world, session);
        seen.retain(|(opcode, _)| *opcode == 0x34BA);
        seen
    };
    let event = |state| {
        wire(ServerEventUpdate {
            event: SNOW_EVENT,
            state,
        })
    };
    news(&mut world, hero);
    world.act(|world| assert!(hold(world, "snow", Held::Now)));
    assert_eq!(news(&mut world, hero), [event(1)]);
    let late = loading(&mut world, "Late");
    let sent = frames(&mut world, late);
    let running = own_record(&world, &sent).extras.unwrap().events;
    assert_eq!(running, [SNOW_EVENT]);
    world.act(|world| assert!(hold(world, "snow", Held::Never)));
    assert_eq!(news(&mut world, hero), [event(0)]);
}

#[test]
fn a_client_is_told_of_every_weather_it_comes_under() {
    let cast = ["Hero", "Bystander"].map(|name| character(name, 969.0, 1419.0));
    let (mut world, cast) = shard(refdata(), |_| {}, cast.to_vec());
    let (session, uid) = cast[0];
    assert_eq!(told(&mut world, session), [sky(WEATHER_CLEAR, 180)]);
    goes_to(&mut world, uid, WET);
    assert_eq!(told(&mut world, session), [sky(WEATHER_RAIN, 100)]);
}

#[test]
fn in_winter_rain_falls_as_snow_but_not_in_egypt() {
    let cast = ["Hero", "Egyptian"].map(|name| character(name, 969.0, 1419.0));
    let (mut world, cast) = shard(refdata(), |_| {}, cast.to_vec());
    let [(hero, hero_uid), (egyptian, egyptian_uid)] = cast[..] else {
        panic!("two came into the game");
    };
    goes_to(&mut world, hero_uid, WET);
    goes_to(&mut world, egyptian_uid, DELTA);
    let rain = [sky(WEATHER_RAIN, 100)];
    assert_eq!(told(&mut world, hero), rain);
    assert_eq!(told(&mut world, egyptian), rain);

    world.act(|world| assert!(hold(world, "winter", Held::Now)));
    assert_eq!(told(&mut world, hero), [sky(WEATHER_SNOW, 10)]);
    assert!(told(&mut world, egyptian).is_empty());

    world.act(|world| assert!(hold(world, "winter", Held::Never)));
    assert_eq!(told(&mut world, hero), rain);
}
