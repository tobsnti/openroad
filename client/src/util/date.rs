use std::mem::MaybeUninit;

use packets::date::unix_seconds;

/// The year, the month and the day that lie so many days behind the start of 1970, by Howard
/// Hinnant's `civil_from_days` (public domain), so that nothing needs a date crate.
pub fn civil(days: u64) -> [u64; 3] {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    [year, month, day]
}

/// What the clocks at the player's place show at `utc`, both in seconds since 1970. In the tests of
/// this crate they are an hour ahead, so none of them hangs on where it runs.
pub fn local(utc: u64) -> u64 {
    let ahead = if cfg!(test) {
        Some(3600)
    } else {
        ahead_of_utc(utc as i64)
    };
    utc.saturating_add_signed(ahead.unwrap_or(0))
}

/// How many seconds the player's place is ahead of UTC at `utc`, if the system knows it.
fn ahead_of_utc(utc: i64) -> Option<i64> {
    let mut there = MaybeUninit::<libc::tm>::zeroed();
    // SAFETY: both pointers are good for the call, and a `tm` may be all zeros.
    let there = unsafe {
        #[cfg(unix)]
        let known = !libc::localtime_r(&utc, there.as_mut_ptr()).is_null();
        #[cfg(windows)]
        let known = libc::localtime_s(there.as_mut_ptr(), &utc) == 0;
        known.then_some(there.assume_init())?
    };
    let (year, month) = (there.tm_year + 1900, there.tm_mon + 1);
    let (hour, minute) = (there.tm_hour, there.tm_min);
    let shown = [year, month, there.tm_mday, hour, minute, there.tm_sec];
    Some(unix_seconds(shown.map(i64::from)) - utc)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No place on earth is 15 hours from UTC, and all are off by whole quarters.
    #[test]
    fn the_system_knows_how_far_the_place_is_ahead_of_utc() {
        let ahead = ahead_of_utc(1_798_754_100).expect("the system knows the place");
        assert!(ahead.abs() < 15 * 3600, "{ahead}");
        assert_eq!(ahead % 900, 0, "{ahead}");
    }
}
