//! Who is told what of the sky, in-process.

use packets::agent::ingame::{WeatherUpdate, WEATHER_CLEAR, WEATHER_RAIN};

use crate::features::testing::{character, frames, shard, steps, wire, REGION};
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
