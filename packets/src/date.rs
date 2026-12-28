//! Dates and the seconds since 1970, which the clocks and the tables of the game are compared by.

/// The seconds from 1970 to `[year, month, day, hour, minute, second]`, by Howard Hinnant's
/// `days_from_civil`.
pub fn unix_seconds([year, month, day, hour, minute, second]: [i64; 6]) -> i64 {
    let year = year - i64::from(month <= 2);
    let (era, of_era) = (year.div_euclid(400), year.rem_euclid(400));
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = of_era * 365 + of_era / 4 - of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    ((days * 24 + hour) * 60 + minute) * 60 + second
}
