//! A parameter of a character that an item sets for a time, such as the scroll
//! that gives 100 % more EXP for an hour: the frame that starts it and the frame
//! that ends it.
//!
//! No frame of the two is captured. They are as the original server writes them
//! and its client reads them `[F OpenVSRO, e404152d5]`.

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// The parameters, by their code: four characters, read as one number.
pub mod param_code {
    /// `urep`: the percent more EXP that a kill gives.
    pub const EXP: u32 = u32::from_le_bytes(*b"urep");
    /// `ursp`: the percent more SP-EXP that a kill gives.
    pub const SKILL_EXP: u32 = u32::from_le_bytes(*b"ursp");
    /// `ures`: SP-EXP too. The original adds it to the same value as [`SKILL_EXP`]
    /// and asks for each code alone whether it runs, so one of each can run at once.
    pub const SKILL_EXP_EVENT: u32 = u32::from_le_bytes(*b"ures");
}

/// 0x325F — server → client: the parameter `code` of the character `unique_id`
/// is `value` for another `seconds`. It starts with the use of the item, and the
/// client is told again for the rest when the character comes back into the
/// game. `ref_id` is the item behind it, whose sign the client shows if the
/// item asks for one. The client reads the unique id and does nothing with it,
/// and shows nothing for `seconds` of 0 or less.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ItemParamStarted {
    pub unique_id: u32,
    pub ref_id: u32,
    pub code: u32,
    pub value: u32,
    pub seconds: i32,
}

/// 0x3261 — server → client: the parameter `code` that the item `ref_id` gave
/// the character `unique_id` is over.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ItemParamEnded {
    pub unique_id: u32,
    pub ref_id: u32,
    pub code: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::both_ways;

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn an_item_parameter_starts_and_ends() {
        let started = ItemParamStarted {
            unique_id: 5,
            ref_id: 24169,
            code: param_code::EXP,
            value: 100,
            seconds: 3600,
        };
        both_ways(
            started,
            &[
                5, 0, 0, 0, 0x69, 0x5E, 0, 0, b'u', b'r', b'e', b'p', 100, 0, 0, 0, 0x10, 0x0E, 0,
                0,
            ],
        );
        let ended = ItemParamEnded {
            unique_id: 5,
            ref_id: 24169,
            code: param_code::EXP,
        };
        both_ways(
            ended,
            &[5, 0, 0, 0, 0x69, 0x5E, 0, 0, b'u', b'r', b'e', b'p'],
        );
    }
}
