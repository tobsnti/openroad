//! What an apprentice of an academy puts by of the EXP it hunts, and what it and its leader
//! make of it. The client shows two icons for it: "Cumulated Buff" for the savings, and
//! "Accumulated Buff" for a gift.
//!
//! While both grow or shrink, the client reads their points from the end of 0x3056
//! ([`ReceiveExperience`](super::ingame::ReceiveExperience)).
//!
//! Every shape here is the original's [F OpenVSRO, e404152d5]. No capture shows one.

use crate::Message;
use bytes::Bytes;

use crate::agent::ingame::empty_packet;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// 0x7483 — client → server: an apprentice shares its savings with its leader. Empty body.
#[derive(Message, Clone, Debug, Default, PartialEq)]
pub struct AcademyPassRequest;

empty_packet!(AcademyPassRequest);

/// 0x3C82 — server → client: the savings of the player
/// [F OpenVSRO, e404152d5: CNetProcessThird::OnTrainingCampBuff].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum AcademySavings {
    /// The player saves from now on.
    #[sro_packet(value = 0)]
    Begun { minutes_left: u32, points: u32 },
    /// It does so already, as it comes into the game.
    #[sro_packet(value = 1)]
    Going { minutes_left: u32, points: u32 },
    /// The savings are there, but do not grow any more.
    #[sro_packet(value = 7)]
    TimeOver { minutes_left: u32, points: u32 },
    /// They went to the player and its leader ([`AcademyGifts::Given`]).
    #[sro_packet(value = 5)]
    Passed,
    /// The player has the level to graduate.
    #[sro_packet(value = 8)]
    Outgrown,
    /// The original's client takes it for an end as well.
    #[sro_packet(value = 9)]
    Gone,
    #[sro_packet(other)]
    Other { kind: u8 },
}

/// 0x3C86 — server → client: how long the savings of the player still grow.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademySavingsTime {
    pub minutes_left: u32,
}

/// 0xB483 — server → client: what others of the academy gave the player
/// [F OpenVSRO, e404152d5: CNetProcessThird::OnTrainingCampMemberBuffs].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum AcademyGifts {
    /// In the place of an older one from the same member.
    #[sro_packet(value = 0)]
    Given {
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        gifts: Vec<AcademyGift>,
    },
    /// Those the player has, as it comes into the game.
    #[sro_packet(value = 1)]
    Kept {
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        gifts: Vec<AcademyGift>,
    },
    /// The leader is not in the game, so an [`AcademyPassRequest`] changed nothing.
    #[sro_packet(value = 2)]
    LeaderAway,
    /// Used up, or out of time.
    #[sro_packet(value = 5)]
    Spent {
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        gifts: Vec<AcademyGift>,
    },
    /// The player, an apprentice, has the level to graduate.
    #[sro_packet(value = 8)]
    Outgrown {
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        gifts: Vec<AcademyGift>,
    },
    /// The original's client takes it for an end as well.
    #[sro_packet(value = 9)]
    Gone {
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        gifts: Vec<AcademyGift>,
    },
    #[sro_packet(other)]
    Other { kind: u8 },
}

/// Points that a member gave. One that has ended has no minutes and no points left.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct AcademyGift {
    pub minutes_left: u32,
    /// Who gave them.
    pub member_id: u32,
    pub points: u32,
}

/// 0x3C87 — server → client: how long a gift still lasts.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyGiftTime {
    pub minutes_left: u32,
    /// Who gave it.
    pub member_id: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::decode_exact_as;

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn savings_have_points_until_they_end() {
        let begun = AcademySavings::Begun {
            minutes_left: 1440,
            points: 0,
        };
        assert_eq!(decode_exact_as(b"\x00\xA0\x05\0\0\0\0\0\0"), Ok(begun));
        assert_eq!(decode_exact_as(&[5]), Ok(AcademySavings::Passed));
        let left = AcademySavingsTime { minutes_left: 10 };
        assert_eq!(decode_exact_as(&[10, 0, 0, 0]), Ok(left));
        assert_eq!(decode_exact_as(&[]), Ok(AcademyPassRequest));
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_gift_names_who_gave_it() {
        let gift = AcademyGift {
            minutes_left: 1440,
            member_id: 7,
            points: 80,
        };
        let given = AcademyGifts::Given { gifts: vec![gift] };
        let wire = b"\x00\x01\xA0\x05\0\0\x07\0\0\0\x50\0\0\0";
        assert_eq!(decode_exact_as(wire), Ok(given));
        assert_eq!(decode_exact_as(&[2]), Ok(AcademyGifts::LeaderAway));
        let left = AcademyGiftTime {
            minutes_left: 9,
            member_id: 7,
        };
        assert_eq!(decode_exact_as(&[9, 0, 0, 0, 7, 0, 0, 0]), Ok(left));
    }
}
