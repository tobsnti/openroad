//! What an account may not do for a while, because the operator of the server took it away.

use crate::agent::ingame::ServerTime;
use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// 0x3405 — server → client, in place of the answer to a request that a penalty bars. The client
/// shows what for and until when `[F OpenVSRO, e404152d5: CGObjPC::NotifyIfBlocked]`. No capture
/// has it.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct PenaltyNotice {
    /// Of [`penalty_kind`].
    pub kind: u8,
    /// When it is over. The client shows no seconds.
    pub ends: ServerTime,
}

/// What a [`PenaltyNotice`] is about.
pub mod penalty_kind {
    /// The chat, letters and the notices of guilds and academies.
    pub const SPEECH: u8 = 0;
    /// Exchanges, stalls, the consignment and throwing items away.
    pub const TRADE: u8 = 1;
}
