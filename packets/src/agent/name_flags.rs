//! The marks by the name of a character and over its head. Others see them too: they are in its
//! record ([`PlayerBytes::name_flags`](crate::agent::entity_spawn::PlayerBytes)).
//!
//! No frame of the two packets is captured. They are as the original client builds and
//! reads them `[F OpenVSRO, e404152d5]`.

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// The sprout of a beginner.
pub const NAME_FLAG_BEGINNER: u8 = 1;

/// The mark over the head of a character that wants to help others.
pub const NAME_FLAG_HELPER: u8 = 2;

/// The highest level a character may ever have had for the sprout `[F OpenVSRO, e404152d5]`.
pub const BEGINNER_MAX_LEVEL: u8 = 19;

/// 0x7402 — client → server: the marks the player wants by its name from now on.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct NameFlagsRequest {
    pub name_flags: u8,
}

/// 0xB402 — server → client: the character `unique_id` has these marks now. For everyone who
/// sees it.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct NameFlagsUpdate {
    pub unique_id: u32,
    pub name_flags: u8,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::both_ways;

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_mark_is_asked_for_and_told() {
        let name_flags = NAME_FLAG_BEGINNER;
        both_ways(NameFlagsRequest { name_flags }, &[1]);
        let unique_id = 5;
        let told = NameFlagsUpdate {
            unique_id,
            name_flags,
        };
        both_ways(told, &[5, 0, 0, 0, 1]);
    }
}
