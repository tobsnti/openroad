//! Free battle: a character puts on one of five capes, and who wears one is an
//! enemy of who wears another.
//!
//! No frame of the four packets is captured. They are as the original client
//! reads and builds them and the original server writes them
//! `[F OpenVSRO, e404152d5]`.

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// The cape a character wears, by its byte on the wire. There, 0 is none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cape {
    Red = 1,
    Gray = 2,
    Blue = 3,
    White = 4,
    /// Whoever wears it is an enemy of all others with a cape, a yellow one too.
    Yellow = 5,
}

impl Cape {
    pub fn from_wire(byte: u8) -> Option<Self> {
        match byte {
            1 => Some(Self::Red),
            2 => Some(Self::Gray),
            3 => Some(Self::Blue),
            4 => Some(Self::White),
            5 => Some(Self::Yellow),
            _ => None,
        }
    }
}

/// 0x7516 — client → server: the player puts on `cape`, or takes off the one it
/// wears with 0. While a change runs, 0 calls that off.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct CapeRequest {
    pub cape: u8,
}

/// 0xB516 — server → client.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum CapeResponse {
    /// The change is over: the character `unique_id` wears `cape` now, 0 for
    /// none. For everyone who sees it.
    #[sro_packet(value = 1)]
    Worn { unique_id: u32, cape: u8 },
    /// The [`CapeRequest`] is refused ([`cape_error`]).
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// Why a [`CapeRequest`] is refused, named after the text the original client
/// shows. The original server gives `JOB_STATE` to who wears a job suit, and else
/// `ON`, `OFF` or `CHANGE_TEAM`, by what was asked for and not by what is in its
/// way.
pub mod cape_error {
    /// No cape can be put on now.
    pub const ON: u16 = 0x8006;
    /// No cape can be put on over a job suit.
    pub const JOB_STATE: u16 = 0x8007;
    /// The cape cannot be taken off now.
    pub const OFF: u16 = 0x8008;
    /// The cape is off.
    pub const OFF_CANCEL: u16 = 0x8009;
    /// The cape cannot be changed for another now.
    pub const CHANGE_TEAM: u16 = 0x800A;
    /// The change is called off.
    pub const CANCEL_CHANGE_TEAM: u16 = 0x800B;
}

/// The `kind` of a cape in [`OutfitChangeBegin`] and [`OutfitChangeCancel`].
pub const OUTFIT_KIND_CAPE: u8 = 2;
/// The [`OutfitChangeCancel::kind`] of a job suit.
pub const OUTFIT_KIND_SUIT: u8 = 0;
/// [`OutfitChangeBegin::outfit`] of a cape.
pub const OUTFIT_CAPE: u8 = 1;
/// [`OutfitChangeBegin::outfit`] of a job suit.
pub const OUTFIT_SUIT: u8 = 2;

/// 0x3041 — server → client: the character `unique_id` begins to change its cape
/// or its job suit, and is done in `seconds`. The original sends both with
/// `kind` 2, and its client stops reading at any other.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct OutfitChangeBegin {
    pub unique_id: u32,
    pub kind: u8,
    pub outfit: u8,
    pub seconds: u8,
}

/// 0x3042 — server → client: the character `unique_id` broke off its change.
/// `kind` is 2 for a cape and 0 for a job suit.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct OutfitChangeCancel {
    pub unique_id: u32,
    pub kind: u8,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::both_ways;

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_cape_is_asked_for_put_on_and_worn() {
        let (unique_id, cape, kind) = (5, Cape::Blue as u8, OUTFIT_KIND_CAPE);
        both_ways(CapeRequest { cape }, &[3]);
        let begins = OutfitChangeBegin {
            unique_id,
            kind,
            outfit: OUTFIT_CAPE,
            seconds: 10,
        };
        both_ways(begins, &[5, 0, 0, 0, 2, 1, 10]);
        both_ways(OutfitChangeCancel { unique_id, kind }, &[5, 0, 0, 0, 2]);
        both_ways(CapeResponse::Worn { unique_id, cape }, &[1, 5, 0, 0, 0, 3]);
        let code = cape_error::CHANGE_TEAM;
        both_ways(CapeResponse::Refused { code }, &[2, 0x0A, 0x80]);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_cape_has_its_byte() {
        let byte = |byte| Cape::from_wire(byte).map(|cape| cape as u8);
        assert!((1..=5).all(|cape| byte(cape) == Some(cape)));
        assert_eq!([0, 6, 0xFF].map(byte), [None; 3]);
    }
}
