//! The two clocks a client is told about.
//!
//! The wall clock goes out packed as the original packs it ([`ServerTime`]),
//! in UTC. The in-game clock advances one game minute every 36 steps (1.2 s),
//! the rate of the captured vSRO server (117 consecutive 0x3027 pairs: 0.8334
//! game minutes per second [V capture, peer vSRO]), so a game day lasts
//! 28.8 minutes. It starts with the server, on day 0 at eight in the morning: the
//! original's epoch is unknown, and from midnight on a world would first be dark
//! for seven minutes.

use std::time::{SystemTime, UNIX_EPOCH};

use packets::agent::prelude::ServerTime;

/// Steps per game minute: 1.2 s of 1/30 s steps.
pub const GAME_MINUTE_STEPS: u64 = 36;

/// The seconds since 1970-01-01 UTC by the system's clock. In the tests of this crate it stands
/// still at a moment when nothing is open or on sale, so none of them hangs on the time of day.
pub fn unix_now() -> u64 {
    if cfg!(test) {
        return 1_794_474_000; // 2026-11-12 09:00 UTC, a Thursday
    }
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs())
}

/// The days since 1970-01-01, by UTC.
pub fn today() -> u32 {
    (unix_now() / 86_400) as u32
}

/// The game minutes of day 0 that are over at the server's start.
const START: u64 = 8 * 60;

/// Game day, hour and minute at `step`.
pub fn game_time(step: u64) -> (u16, u8, u8) {
    let minutes = START + step / GAME_MINUTE_STEPS;
    let day = u16::try_from(minutes / 1440).unwrap_or(u16::MAX);
    (day, (minutes / 60 % 24) as u8, (minutes % 60) as u8)
}

/// The year, month, day, hour, minute and second of `unix_seconds`.
pub fn civil_time(unix_seconds: u64) -> [u32; 6] {
    let (days, of_day) = (unix_seconds / 86_400, unix_seconds % 86_400);
    let (year, month, day) = civil_date(days as i64);
    [
        year as u32,
        month,
        day,
        (of_day / 3600) as u32,
        (of_day / 60 % 60) as u32,
        (of_day % 60) as u32,
    ]
}

/// `unix_seconds` in the original's packing: years since 2000 in six bits,
/// then month, day, hour, minute and second.
pub fn server_time(unix_seconds: u64) -> ServerTime {
    let mut fields = civil_time(unix_seconds);
    fields[0] = fields[0].wrapping_sub(2000);
    let packed = fields
        .iter()
        .zip([0, 6, 10, 15, 20, 26])
        .fold(0, |packed, (value, shift)| packed | value << shift);
    ServerTime { packed }
}

/// Year, month and day of the `days`-th day since 1970-01-01, by Howard
/// Hinnant's `civil_from_days`.
fn civil_date(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let (era, of_era) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let day_of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wall_clock_packs_as_the_client_unpacks_it() {
        // 2026-11-12 16:05:09 UTC
        let time = server_time(1_794_499_509);
        let read = (
            time.year(),
            time.month(),
            time.day(),
            time.hour(),
            time.minute(),
            time.second(),
        );
        assert_eq!(read, (2026, 11, 12, 16, 5, 9));
        assert_eq!(time.unix_seconds(), 1_794_499_509);
    }

    #[test]
    fn the_game_clock_starts_at_eight() {
        assert_eq!(game_time(0), (0, 8, 0));
        assert_eq!(game_time(GAME_MINUTE_STEPS * (1440 + 61)), (1, 9, 1));
    }
}
