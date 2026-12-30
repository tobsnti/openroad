//! For how long a devil's spirit is awake: an item that sleeps in the bag until its owner awakens
//! it, and then gives values and skills for some weeks.
//!
//! No capture has one of these. What stands here is the original's [F OpenVSRO, e404152d5].

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// 0x3078 — server → client: the time of the spirit in `slot` changed. Below 13 that is an avatar
/// slot, from there on one of the bag.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum DevilSpiritUpdate {
    /// It is awake for so many seconds from now on.
    #[sro_packet(value = 2)]
    Awake { slot: u8, seconds: i32 },
    /// Its time is over while it is worn.
    #[sro_packet(value = 3)]
    Over { slot: u8 },
}
