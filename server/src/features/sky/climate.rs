//! One climate: the weather its regions have now, and what becomes of it
//! [F OpenVSRO, e404152d5].
//!
//! Idea: every now and then it draws a weather, how much of it and for how long.
//! It turns into that in steps, where the old weather fades out before the new
//! one comes up, and back into its usual one when the time is over.

use std::ops::RangeInclusive;

use packets::agent::ingame::{WeatherUpdate, WEATHER_CLEAR, WEATHER_RAIN, WEATHER_SNOW};
use sro_textdata::climate::RefClimate;

use crate::tick::steps;

/// How much there is of a usual weather whose row does not say, and of a clear
/// sky that was drawn.
const USUAL: RangeInclusive<u8> = 50..=200;
const CLEAR: RangeInclusive<u8> = 150..=200;

/// The time a row divides by how often it draws, in milliseconds.
const DRAWS_IN: u32 = 12_600_000;

/// The original keeps what a row says of the time a weather lasts in here.
const LASTS: RangeInclusive<u32> = 30_000..=1_800_000;

pub(super) struct Climate {
    row: RefClimate,
    now: WeatherUpdate,
    /// What it turns into, by `step` of the amount at a time.
    next: WeatherUpdate,
    step: u8,
    /// When it draws again.
    draws: u64,
    /// When what it drew is over, while that lasts.
    over: Option<u64>,
}

impl Climate {
    pub fn new(row: RefClimate, now: u64, chance: &mut fastrand::Rng) -> Self {
        let intensity = match row.amount {
            0 => chance.u8(USUAL),
            amount => amount,
        };
        let usual = WeatherUpdate {
            weather_type: row.weather,
            intensity,
        };
        Self {
            now: usual,
            next: usual,
            step: 0,
            draws: now + every(&row),
            over: None,
            row,
        }
    }

    pub fn weather(&self) -> WeatherUpdate {
        self.now
    }

    /// The next of its steps, at `now`.
    pub fn pass(&mut self, now: u64, chance: &mut fastrand::Rng) {
        if now > self.draws {
            self.draws = now + every(&self.row);
            if self.over.is_none_or(|over| now >= over) {
                self.draw(now, chance);
            }
        }
        if self.now == self.next && self.over.is_some_and(|over| now > over) {
            self.over = None;
            self.turn(WeatherUpdate {
                weather_type: self.row.weather,
                intensity: self.row.amount,
            });
        }
        self.fade();
    }

    fn draw(&mut self, now: u64, chance: &mut fastrand::Rng) {
        let row = &self.row;
        let mut amount = |least: u8, more: u8| least.saturating_add(chance.u8(0..=more));
        let (snow, rain) = (
            amount(row.snow, row.snow_more),
            amount(row.rain, row.rain_more),
        );
        let lot = chance.u8(1..=100);
        let (weather_type, intensity) = if lot <= row.snow_percent {
            (WEATHER_SNOW, snow)
        } else if lot <= row.snow_percent.saturating_add(row.rain_percent) {
            (WEATHER_RAIN, rain)
        } else {
            (WEATHER_CLEAR, chance.u8(CLEAR))
        };
        let lasts = row.lasts.clamp(*LASTS.start(), *LASTS.end());
        let lasts = lasts.saturating_add(chance.u32(0..=row.lasts_more));
        self.over = Some(now + steps(lasts));
        self.turn(WeatherUpdate {
            weather_type,
            intensity,
        });
    }

    /// It turns into `next` in about ten steps, by way of 0 into another weather.
    fn turn(&mut self, next: WeatherUpdate) {
        let (from, to) = (self.now.intensity, next.intensity);
        let way = if self.now.weather_type == next.weather_type {
            u16::from(from.abs_diff(to))
        } else {
            u16::from(from) + u16::from(to)
        };
        self.step = (way / 10).max(1) as u8;
        self.next = next;
    }

    fn fade(&mut self) {
        let Self {
            now, next, step, ..
        } = self;
        if now.weather_type != next.weather_type {
            now.intensity = now.intensity.saturating_sub(*step);
            if now.intensity == 0 {
                now.weather_type = next.weather_type;
            }
        } else if now.intensity < next.intensity {
            now.intensity = now.intensity.saturating_add(*step).min(next.intensity);
        } else {
            now.intensity = now.intensity.saturating_sub(*step).max(next.intensity);
        }
    }
}

/// The steps between two draws. The original takes a number out of 1 to 60 for
/// the nearest of them.
fn every(row: &RefClimate) -> u64 {
    steps(DRAWS_IN / u32::from(row.draws.clamp(1, 60)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tick::STEPS_PER_SECOND;

    const PASS: u64 = 10 * STEPS_PER_SECOND;

    /// Clear at 180, draws every 7 minutes; what it draws lasts 2 minutes.
    fn row(snow_percent: u8, rain_percent: u8) -> RefClimate {
        RefClimate {
            id: 1005,
            weather: WEATHER_CLEAR,
            amount: 180,
            draws: 30,
            lasts: 120_000,
            lasts_more: 0,
            snow: 90,
            snow_more: 10,
            snow_percent,
            rain: 120,
            rain_more: 0,
            rain_percent,
        }
    }

    /// The first change of a captured client, 180 of a clear sky into 120 of
    /// rain, went by 30 every 10 s and turned at 0 [V capture, peer vSRO]. After
    /// its time the sky is clear again.
    #[test]
    fn the_old_weather_fades_out_before_the_new_one_comes_up() {
        let mut chance = fastrand::Rng::with_seed(1);
        let mut climate = Climate::new(row(0, 100), 0, &mut chance);
        let seen = (1..=80).map(|pass| {
            climate.pass(pass * PASS, &mut chance);
            let now = climate.weather();
            (now.weather_type, now.intensity)
        });
        let mut seen: Vec<(u8, u8)> = seen.collect();
        seen.dedup();
        let turn = |from, to| {
            let fades = [180, 150, 120, 90, 60, 30].map(|amount| (from, amount));
            let comes = [0, 30, 60, 90, 120].map(|amount| (to, amount));
            [&fades[..], &comes[..]].concat()
        };
        let mut expected = turn(WEATHER_CLEAR, WEATHER_RAIN);
        let clears = [90, 60, 30].map(|amount| (WEATHER_RAIN, amount));
        let clear = [0, 30, 60, 90, 120, 150, 180].map(|amount| (WEATHER_CLEAR, amount));
        expected.extend(clears.into_iter().chain(clear));
        assert_eq!(seen, expected);
    }

    #[test]
    fn it_draws_each_weather_as_often_as_its_row_says() {
        let mut chance = fastrand::Rng::with_seed(2);
        let mut climate = Climate::new(row(20, 30), 0, &mut chance);
        let mut drawn = [0; 4];
        for _ in 0..2_000 {
            climate.draw(0, &mut chance);
            let WeatherUpdate {
                weather_type,
                intensity,
            } = climate.next;
            let amounts = [CLEAR, 120..=120, 90..=100];
            assert!(amounts[usize::from(weather_type) - 1].contains(&intensity));
            drawn[usize::from(weather_type)] += 1;
        }
        let [_, clear, rain, snow] = drawn.map(|times| times / 20);
        assert!(
            (45..=55).contains(&clear) && (25..=35).contains(&rain),
            "{drawn:?}"
        );
        assert!((15..=25).contains(&snow), "{drawn:?}");
    }
}
