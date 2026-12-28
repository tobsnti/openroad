//! What the special traders pay for the goods of other towns: `_ItemQuotation`, a
//! table of the vSRO server's shard database, which the client's `textdata` does
//! not hold (as those of [`crate::nest`]). What the server does with each column is
//! [F OpenVSRO, e404152d5].

use crate::Row;

/// `_ItemQuotation`: what one trader pays for one good, as a rate on the price of
/// the good. The rate falls with the stock the trader has of it, and the stock
/// shrinks with time.
#[derive(Debug, Clone, Copy, PartialEq, Row)]
#[row(files = ["itemquotation.tsv"], columns = 10)]
pub struct ItemQuotation {
    #[row(key)]
    pub id: u32,
    /// 0 for a row that is not in use.
    pub service: u8,
    /// The trader's row in `characterdata`, and the good's in `itemdata`.
    pub npc: u32,
    pub item: u32,
    /// The rate as long as the stock is `stock`, and what it stays between.
    pub rate: f32,
    pub lowest: f32,
    pub highest: f32,
    pub stock: u32,
    /// So many pieces more in stock take 0.01 off the rate, so many less add it.
    pub step: u32,
}
