//! Who is told what of the sky, in-process.

use packets::agent::ingame::{
    ServerEventUpdate, WeatherUpdate, SNOW_EVENT, WEATHER_CLEAR, WEATHER_RAIN,
};

use super::snow;
use crate::features::testing::{character, empty_shard, enter, frames, shard, steps, wire, REGION};
use crate::refdata::RefData;
use crate::tick::STEPS_PER_SECOND;

/// The regions of a dry climate and of a wet one, which is its neighbour.
const WET: u16 = REGION + 1;

/// A climate that is clear and one where it rains; both draw, at their first
/// chance after 3.5 minutes, what they are not.
fn refdata() -> RefData {
    let mut refdata = RefData::default();
    let region = |id: u16, climate: u32| format!("{id}\t0\t0\tx\tx\t1\t{climate}\t-1\n");
    refdata.add_regions(&(region(REGION, 1) + &region(WET, 2)));
    let rows = "1\t1\t180\t1\t60\t600000\t0\t0\t0\t0\t120\t0\t100\n\
                2\t2\t100\t1\t60\t600000\t0\t0\t0\t0\t0\t0\t0\n";
    refdata.add_climates(rows).unwrap();
    refdata
}

/// Who comes in later hears of it too.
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
    for falls in [true, true] {
        world.act(|world| snow(world, falls));
    }
    assert_eq!(news(&mut world, hero), [event(1)]);
    let (late, _) = enter(&mut world, "Late");
    assert_eq!(news(&mut world, late), [event(1)]);
    world.act(|world| snow(world, false));
    assert_eq!(news(&mut world, hero), [event(0)]);
}

#[test]
fn a_client_is_told_of_every_weather_it_comes_under() {
    let cast = ["Hero", "Bystander"].map(|name| character(name, 969.0, 1419.0));
    let (mut world, cast) = shard(refdata(), |_| {}, cast.to_vec());
    let sky = |weather_type, intensity| {
        wire(WeatherUpdate {
            weather_type,
            intensity,
        })
    };
    let told = |world: &mut _| {
        let mut told = frames(world, cast[0].0);
        told.retain(|(opcode, _)| *opcode == 0x3809);
        told
    };

    steps(&mut world, 3 * STEPS_PER_SECOND);
    assert_eq!(told(&mut world), [sky(WEATHER_CLEAR, 180)]);

    world.act(|world| {
        let hero = world.player_mut(cast[0].1).unwrap();
        hero.character.position.region = WET;
    });
    steps(&mut world, 3 * STEPS_PER_SECOND);
    assert_eq!(told(&mut world), [sky(WEATHER_RAIN, 100)]);
}
