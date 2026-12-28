//! What the traders of the towns pay for the goods of other towns: the price of a
//! good times a rate, which falls as a trader gets more of the good and rises again
//! with time.
//!
//! The original server writes it so and the original client reads it so
//! `[F OpenVSRO, e404152d5]`. Captured is one 0x74D4 alone and its answer, an empty
//! 0xB4D4 (`packet_dump/admin6`).

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// 0x30E0 — server → client: what the trader the player is at pays now for one
/// piece of each of these goods. For a good it never names, the client shows the
/// SellPrice of its itemdata.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GoodsPricesUpdate {
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub prices: Vec<GoodsPrice>,
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct GoodsPrice {
    pub item: u32,
    pub price: u32,
}

/// 0x74D4 — client → server: what does this trader pay? The player need not be near:
/// `trader` is its row in the characterdata, no unique id.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GoodsRatesRequest {
    pub trader: u32,
}

/// 0xB4D4 — server → client.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GoodsRatesResponse {
    #[sro_packet(size = 2, max = none, reason = "s2c: only the server builds it")]
    pub rates: Vec<GoodsRate>,
}

/// The share of the good's own price that the trader pays.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct GoodsRate {
    pub item: u32,
    pub percent: u16,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::both_ways;

    /// The request for trader 0 and its answer, as they were captured
    /// (`packet_dump/admin6`).
    #[test]
    fn the_captured_rates_of_no_trader_are_read_and_written() {
        both_ways(GoodsRatesRequest { trader: 0 }, &[0; 4]);
        both_ways(GoodsRatesResponse { rates: vec![] }, &[0; 2]);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_trader_says_what_it_pays() {
        let price = GoodsPrice {
            item: 2151,
            price: 716,
        };
        let prices = GoodsPricesUpdate {
            prices: vec![price],
        };
        both_ways(prices, &[1, 0x67, 8, 0, 0, 0xCC, 2, 0, 0]);
        both_ways(GoodsRatesRequest { trader: 2010 }, &[0xDA, 7, 0, 0]);
        let rate = GoodsRate {
            item: 2151,
            percent: 187,
        };
        let rates = GoodsRatesResponse { rates: vec![rate] };
        both_ways(rates, &[1, 0, 0x67, 8, 0, 0, 187, 0]);
    }
}
