//! What the weather of a region is drawn from: `_RefClimate`, a table of the
//! vSRO server's shard database, which the client's `textdata` does not hold (as
//! those of [`crate::nest`]). The seventh column of `refregion.txt` says which
//! climate a region has. What the server does with each column is
//! [F OpenVSRO, e404152d5].

use crate::Row;

/// `_RefClimate`: one climate. A weather is 1 for a clear sky, 2 for rain and 3
/// for snow.
#[derive(Debug, Clone, Copy, PartialEq, Row)]
#[row(files = ["refclimate.tsv"], columns = 13)]
pub struct RefClimate {
    #[row(key)]
    pub id: u32,
    /// The usual weather and how much there is of it, 0 for any from 50 to 200.
    pub weather: u8,
    pub amount: u8,
    /// How often another weather is drawn in 3.5 hours.
    #[row(skip = 1)]
    pub draws: u8,
    /// How long a drawn weather lasts at least, and how much longer at most, in
    /// milliseconds.
    pub lasts: u32,
    pub lasts_more: u32,
    /// How much snow there is at least and how much more at most, and its chance
    /// in percent; then the same of rain.
    pub snow: u8,
    pub snow_more: u8,
    pub snow_percent: u8,
    pub rain: u8,
    pub rain_more: u8,
    pub rain_percent: u8,
}
