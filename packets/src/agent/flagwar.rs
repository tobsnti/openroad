//! Capture the Flag: what the server tells everybody of the matches and a player of its own part
//! in them (0x34B1), and what a player asks for (0x74B2).
//!
//! There is no capture of one. All is as the original client reads and the original server
//! writes it [F OpenVSRO, e404152d5].

use crate::Message;
use bytes::{Buf, BufMut, Bytes, BytesMut};

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

use crate::agent::barena::ArenaSide;

/// What an NPC has of Capture the Flag for who clicks on it: a byte right behind its options in
/// 0xB045, 0 for nothing [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlagWarOffer {
    Register = 1,
    /// The player is registered and can take that back.
    Withdraw = 2,
}

impl FlagWarOffer {
    pub fn byte(offer: Option<Self>) -> u8 {
        offer.map_or(0, |offer| offer as u8)
    }

    pub fn from_byte(byte: u8) -> Option<Self> {
        let mut offers = [Self::Register, Self::Withdraw].into_iter();
        offers.find(|offer| *offer as u8 == byte)
    }
}

/// 0x74B2 — client → server. The player registers itself, or takes that back if it is
/// registered.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq)]
pub struct FlagWarRequest;

/// 0x34B1 — server → client. Everybody in the game is told all but [`Self::AtFlagpole`], which is
/// for those in the match, and [`Self::Notice`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum FlagWarUpdate {
    /// Players may register from now on.
    #[sro_packet(value = 2)]
    Opens,
    /// Nobody may register any more. The original client shows nothing for it.
    #[sro_packet(value = 3)]
    Shuts,
    /// The teams come in.
    #[sro_packet(value = 4)]
    Gathers,
    /// It is all over, and who is there yet goes back.
    #[sro_packet(value = 5)]
    Ends,
    /// They fight from now on, for twenty minutes, in the `world` with that number.
    #[sro_packet(value = 8)]
    Fights { world: u16 },
    /// The fight is over.
    #[sro_packet(value = 9)]
    Over,
    /// A player begins to take or to place a flag, which holds it for five seconds.
    #[sro_packet(value = 10)]
    AtFlagpole { unique_id: u32 },
    #[sro_packet(value = 13)]
    InFiveMinutes,
    #[sro_packet(value = 14)]
    InOneMinute,
    #[sro_packet(value = 0xFF)]
    Notice { notice: FlagWarNotice },
}

/// What a player is told of its own part.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum FlagWarNotice {
    /// It is registered now, or no more: which of both only who asked knows.
    #[sro_packet(value = 0)]
    Done,
    /// Nobody may register now.
    #[sro_packet(value = 4)]
    Shut,
    #[sro_packet(value = 5)]
    LevelTooLow,
    /// There were too few for a match, or it was the odd one.
    #[sro_packet(value = 6)]
    TooFew,
    /// The gate opens only when its team has its key.
    #[sro_packet(value = 8)]
    GateShut,
    /// One of the player's own team has got the flag.
    #[sro_packet(value = 9)]
    FlagTaken { by: String },
    #[sro_packet(value = 0x0A)]
    FoeTookFlag,
    /// The key for the gate of the team `side` is found. The gate is a `zone` of
    /// `eventzonedata.txt`.
    #[sro_packet(value = 0x0B)]
    KeyFound {
        zone: u32,
        side: ArenaSide,
        by: String,
    },
    /// The player gets up where its team came in, in a while. The original client shows nothing
    /// for it.
    #[sro_packet(value = 0x0D)]
    BackToCamp,
    /// How long they have been fighting.
    #[sro_packet(value = 0x0E)]
    Clock { elapsed_ms: u32 },
    #[sro_packet(value = 0x0F)]
    FlagDropped,
    #[sro_packet(value = 0x10)]
    FlagPlaced { side: ArenaSide, by: String },
    /// The player's team has won. The reward is in its bag.
    #[sro_packet(value = 0x11)]
    Won,
    /// Another player is taking that flag already.
    #[sro_packet(value = 0x12)]
    FlagIsTaken,
    /// Another player is placing the flag there already.
    #[sro_packet(value = 0x13)]
    FlagIsPlaced,
    /// The player was at something else, or not in a town, as the teams came in.
    #[sro_packet(value = 0x14)]
    CannotCome,
    /// The same, as it asked to register.
    #[sro_packet(value = 0x15)]
    CannotRegister,
    #[sro_packet(value = 0x16)]
    Lost,
    #[sro_packet(value = 0x17)]
    Drawn,
    /// Something is between the player and the flag on the ground. The original client shows
    /// nothing for it.
    #[sro_packet(value = 0x18)]
    FlagOutOfReach,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::both_ways;

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn everybody_hears_of_a_match_from_its_start_to_its_end() {
        both_ways(FlagWarRequest, &[]);
        both_ways(FlagWarUpdate::Opens, &[2]);
        both_ways(FlagWarUpdate::Shuts, &[3]);
        both_ways(FlagWarUpdate::InFiveMinutes, &[13]);
        both_ways(FlagWarUpdate::InOneMinute, &[14]);
        both_ways(FlagWarUpdate::Gathers, &[4]);
        both_ways(FlagWarUpdate::Fights { world: 29 }, &[8, 29, 0]);
        let unique_id = 0x01020304;
        both_ways(FlagWarUpdate::AtFlagpole { unique_id }, &[10, 4, 3, 2, 1]);
        both_ways(FlagWarUpdate::Over, &[9]);
        both_ways(FlagWarUpdate::Ends, &[5]);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_player_is_told_of_its_own_part() {
        fn told(notice: FlagWarNotice, body: &'static [u8]) {
            both_ways(FlagWarUpdate::Notice { notice }, body);
        }
        let (side, by) = (ArenaSide::B, String::from("Ann"));
        told(FlagWarNotice::Done, &[0xFF, 0]);
        told(
            FlagWarNotice::KeyFound {
                zone: 232,
                side,
                by: by.clone(),
            },
            &[0xFF, 0x0B, 232, 0, 0, 0, 1, 3, 0, b'A', b'n', b'n'],
        );
        let elapsed_ms = 10_000;
        told(
            FlagWarNotice::Clock { elapsed_ms },
            &[0xFF, 0x0E, 0x10, 0x27, 0, 0],
        );
        told(
            FlagWarNotice::FlagTaken { by: by.clone() },
            &[0xFF, 9, 3, 0, b'A', b'n', b'n'],
        );
        told(
            FlagWarNotice::FlagPlaced { side, by },
            &[0xFF, 0x10, 1, 3, 0, b'A', b'n', b'n'],
        );
        told(FlagWarNotice::Drawn, &[0xFF, 0x17]);
    }
}
