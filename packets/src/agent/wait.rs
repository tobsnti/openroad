//! How long a character may not do something yet (`0x320C`).

use std::io::{ErrorKind, Read};

use crate::Message;
use byteorder::{LittleEndian, ReadBytesExt};
use bytes::{BufMut, BytesMut};

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// 0x320C — server → client: how many seconds the character has to wait. It comes when the wait
/// begins, and again when the character comes into the game before it is over
/// [F OpenVSRO, e404152d5].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum WaitUpdate {
    /// Before it does something again that it did: [`WaitUpdate::FORTRESS`], or 3, 4 or 11.
    #[sro_packet(value = 2)]
    Again { what: u8, seconds: u32 },
    /// Before it speaks.
    #[sro_packet(value = 7)]
    Chat { seconds: u32 },
    /// Before it enters the group of worlds once more.
    #[sro_packet(value = 12)]
    World { group: u32, seconds: u32 },
}

impl WaitUpdate {
    /// The way back to the fortress of its guild (`0x705D`).
    pub const FORTRESS: u8 = 5;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::decode_exact_as;

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_wait_names_what_for_and_its_seconds() {
        let fortress = WaitUpdate::Again {
            what: WaitUpdate::FORTRESS,
            seconds: 600,
        };
        assert_eq!(decode_exact_as(&[2, 5, 0x58, 2, 0, 0]), Ok(fortress));
        let chat = WaitUpdate::Chat { seconds: 60 };
        assert_eq!(decode_exact_as(&[7, 60, 0, 0, 0]), Ok(chat));
        let world = WaitUpdate::World {
            group: 3,
            seconds: 1,
        };
        assert_eq!(decode_exact_as(&[12, 3, 0, 0, 0, 1, 0, 0, 0]), Ok(world));
    }
}
