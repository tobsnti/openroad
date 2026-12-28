//! The silk that pays for what the item mall sells. How much an account has
//! ([`SilkUpdate`](crate::agent::ingame::SilkUpdate), 0x3153) was captured. What
//! stands here is as the original's client and server build and read it
//! `[F OpenVSRO, e404152d5]`.

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// The three kinds of silk an account has, by their byte in [`SilkNotice`]. In
/// 0x3153 they stand in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SilkKind {
    Own = 0,
    Gift = 1,
    Point = 2,
}

/// 0x3154 — the silk of the account changed by `amount`. The new balance comes
/// behind it (0x3153).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct SilkNotice {
    /// What the original client says it was: 0 silk that the player bought, 1
    /// activity points, 2 a gift that came ([`Self::GIFT`]), 3 one that went, 4
    /// points that came ([`Self::POINTS`]), 5 points that were used.
    pub reason: u8,
    /// Which silk ([`SilkKind`]).
    pub kind: u8,
    pub amount: u32,
}

impl SilkNotice {
    pub const GIFT: u8 = 2;
    pub const POINTS: u8 = 4;
}
