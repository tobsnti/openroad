//! Murder: what everybody sees of a character that struck or killed one who was no
//! enemy of its, and what its own client is told of it.
//!
//! No frame of the three packets is captured. They are as the original client reads
//! and the original server writes them `[F OpenVSRO, e404152d5]`.

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// What a character bears by its byte on the wire: in its records (0x3013, 0x3015), in
/// that of its companion, and as the value of
/// [`STATE_KIND_MURDER`](crate::agent::ingame::STATE_KIND_MURDER).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    #[default]
    None = 0,
    /// It struck one who was no enemy of its a moment ago.
    Assaulter = 1,
    /// It has penalty points.
    Murderer = 2,
}

impl Mark {
    /// Any other byte is none.
    pub fn from_wire(byte: u8) -> Self {
        match byte {
            1 => Self::Assaulter,
            2 => Self::Murderer,
            _ => Self::None,
        }
    }
}

/// 0x30CD — server → client: how many penalty points the player's character has, up to
/// [`Self::MOST`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct PenaltyPointsUpdate {
    pub points: u32,
}

impl PenaltyPointsUpdate {
    pub const MOST: u32 = 200_000;
}

/// 0x30CE — server → client: how many it murdered today, up to [`Self::MOST`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct MurdersTodayUpdate {
    pub murders: u8,
}

impl MurdersTodayUpdate {
    pub const MOST: u8 = 15;
}

/// 0x30D3 — server → client: how many of its murders are not forgiven yet, up to 15.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct MurdersUpdate {
    pub murders: u16,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::both_ways;

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_murderer_is_told_what_it_did() {
        both_ways(PenaltyPointsUpdate { points: 1200 }, &[0xB0, 4, 0, 0]);
        both_ways(MurdersTodayUpdate { murders: 3 }, &[3]);
        both_ways(MurdersUpdate { murders: 2 }, &[2, 0]);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_mark_has_its_byte() {
        assert_eq!([0, 1, 2, 3].map(|b| Mark::from_wire(b) as u8), [0, 1, 2, 0]);
    }
}
