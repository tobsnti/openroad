//! For how long a character still has to wait for something: until a penalty is over, for the
//! next special trade, or for the next visit to a world into which it may go only every few
//! hours.
//!
//! No capture has one of these. What stands here is the original's [F OpenVSRO, e404152d5].

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// 0x320C — server → client: so many seconds are left.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum WaitUpdate {
    /// `penalty` is its number in the original's table, as [`WaitUpdate::FORTRESS`].
    #[sro_packet(value = 2)]
    Penalty { penalty: u8, seconds: i32 },
    /// Until the character may buy special goods again. The client shows it among the buffs.
    #[sro_packet(value = 7)]
    SpecialTrade { seconds: i32 },
    /// Until the character may go into another copy of the worlds of `group`. The client shows
    /// the picture and the text that `groupworld_config_forclient.txt` has for them.
    #[sro_packet(value = 12)]
    Worlds { group: u32, seconds: i32 },
}

impl WaitUpdate {
    /// The penalty of who has called its guild together with a scroll.
    pub const RECALL: u8 = 3;
    /// The penalty of who has called the mercenaries of its guild.
    pub const MERCENARIES: u8 = 4;
    /// The penalty of who has gone back to the fortress of its guild (`0x705D`).
    pub const FORTRESS: u8 = 5;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::decode_exact_as;

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn each_kind_ends_with_its_seconds() {
        let penalty = WaitUpdate::Penalty {
            penalty: 4,
            seconds: 60,
        };
        assert_eq!(decode_exact_as(&[2, 4, 60, 0, 0, 0]), Ok(penalty));
        let trade = WaitUpdate::SpecialTrade { seconds: 60 };
        assert_eq!(decode_exact_as(&[7, 60, 0, 0, 0]), Ok(trade));
        let worlds = WaitUpdate::Worlds {
            group: 1,
            seconds: 18_000,
        };
        let wire = [12, 1, 0, 0, 0, 0x50, 0x46, 0, 0];
        assert_eq!(decode_exact_as(&wire), Ok(worlds));
    }
}
