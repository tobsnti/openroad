//! The shrines of Egypt, for which the job guilds are at war: the window that shows how both
//! sides stand, and the sign that opens it. The traders and the hunters are one side, the
//! thieves the other.
//!
//! No capture has one of these. What stands here is the original's `[F OpenVSRO, e404152d5]`.

use crate::agent::ingame::{empty_packet, ShrineTimes};
use crate::Message;
use bytes::Bytes;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// 0x74DF — client → server: how do both sides stand?
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ShrineWarRequest {
    /// Asked of an NPC of the job guilds.
    #[sro_packet(value = 0)]
    Npc { unique_id: u32 },
    /// Asked with the sign ([`ShrineSignUpdate`]), wherever one is.
    #[sro_packet(value = 1)]
    Sign,
}

/// Why [`ShrineWarResponse::Refused`]. The original client has a text for [`OTHER_SIDE`]
/// alone.
///
/// [`OTHER_SIDE`]: shrine_error::OTHER_SIDE
pub mod shrine_error {
    pub const FAILED: u8 = 0;
    /// The NPC is one of the other side.
    pub const OTHER_SIDE: u8 = 1;
    /// There is no such NPC, or it is none of the job guilds.
    pub const NO_NPC: u8 = 2;
    pub const NO_JOB: u8 = 3;
    pub const LEVEL_TOO_LOW: u8 = 4;
}

/// 0xB4DF — server → client: how both sides stand. It opens the window.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ShrineWarResponse {
    #[sro_packet(value = 0)]
    Stand {
        anubis: ShrineStand,
        haroeris: ShrineStand,
    },
    #[sro_packet(value = 1)]
    Refused { code: u8 },
}

/// How both sides stand for a shrine.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct ShrineStand {
    /// Whom it is open for: 0 nobody, 1 the traders and the hunters, 2 the thieves, 3 all.
    pub side: u8,
    pub times: ShrineTimes,
    pub points: ShrinePoints,
}

/// What the quests of the war earned both sides for a shrine since it opened last.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShrinePoints {
    pub traders_and_hunters: u32,
    pub thieves: u32,
}

/// 0x74E0 — client → server: the points as they are now. The window of the original asks for
/// them every ten seconds. Empty body.
#[derive(Message, Clone, Debug, Default, PartialEq)]
pub struct ShrinePointsRequest;

empty_packet!(ShrinePointsRequest);

/// 0xB4E0 — server → client: the points as they are now.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ShrinePointsResponse {
    pub anubis: ShrinePoints,
    pub haroeris: ShrinePoints,
}

/// 0x34E1 — server → client: whether the sign that opens the window is there. It is for those
/// who are in a shrine or have a quest of the war.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ShrineSignUpdate {
    pub shown: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::both_ways;

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn the_window_is_asked_for_at_an_npc_or_with_the_sign() {
        let unique_id = 0x157;
        both_ways(ShrineWarRequest::Npc { unique_id }, &[0, 0x57, 1, 0, 0]);
        both_ways(ShrineWarRequest::Sign, &[1]);
        let code = shrine_error::NO_JOB;
        both_ways(ShrineWarResponse::Refused { code }, &[1, 3]);
        both_ways(ShrineSignUpdate { shown: true }, &[1]);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn both_shrines_say_how_the_sides_stand() {
        let anubis = ShrineStand {
            side: 1,
            times: ShrineTimes {
                since: [12, 28, 0, 0],
                opens: [12, 31, 20, 30],
            },
            points: ShrinePoints {
                traders_and_hunters: 300,
                thieves: 2,
            },
        };
        let haroeris = ShrineStand {
            side: 0,
            points: ShrinePoints::default(),
            ..anubis
        };
        const WIRE: &[u8] = &[
            0, 1, 12, 28, 0, 0, 12, 31, 20, 30, 0x2C, 1, 0, 0, 2, 0, 0, 0, // Anubis
            0, 12, 28, 0, 0, 12, 31, 20, 30, 0, 0, 0, 0, 0, 0, 0, 0, // Haroeris
        ];
        both_ways(ShrineWarResponse::Stand { anubis, haroeris }, WIRE);
        let points = ShrinePointsResponse {
            anubis: anubis.points,
            haroeris: haroeris.points,
        };
        both_ways(points, &[0x2C, 1, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }
}
