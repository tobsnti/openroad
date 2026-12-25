//! Letters: a character writes to another by its name (0x7309), and the letter
//! waits for one that is not in the game. The client asks for the list (0x730B),
//! which is without the texts, and for the text of each letter that is opened
//! (0x7308). Of new and unread letters it hears by 0x3B07
//! ([`FriendUpdate`](super::friend::FriendUpdate)).
//!
//! The original client's 0x730B and one 0x7309 are captured `[V capture,
//! original client]`. No answer is, and all else here is
//! `[F OpenVSRO, e404152d5]`.
//!
//! A letter goes by its place in the server's list, from 0. The newest is the
//! last, and the ones behind a deleted one move up.

use crate::agent::guild::GUILD_MAX_MEMBERS;
use crate::agent::ingame::ServerTime;
use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// How many letters a character can have.
pub const MOST_LETTERS: usize = 20;

/// How many bytes the text of a letter can have.
pub const LONGEST_LETTER: usize = 1000;

/// Whom a letter to many can go to (`kind` of a [`LetterGroupRequest`]).
pub mod letter_group {
    /// The members of the sender's guild, from level 3 on.
    pub const GUILD: u8 = 1;
    /// The masters of the guilds in its union, from level 4 on.
    pub const UNION: u8 = 2;
}

/// 0x730B — client → server: all letters. The original client asks when it first
/// shows its page of letters, and not again.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct LetterListRequest;

/// 0xB30B — server → client: the answer to a [`LetterListRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum LetterListResponse {
    #[sro_packet(value = 1)]
    Letters {
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        letters: Vec<LetterEntry>,
    },
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct LetterEntry {
    pub sender: String,
    /// The sender's row in the reference data.
    pub char_model: u32,
    pub sent: ServerTime,
    pub is_read: bool,
}

/// 0x7308 — client → server: the text of a letter. It counts as read from then
/// on.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct LetterReadRequest {
    pub index: u8,
}

/// 0xB308 — server → client: the answer to a [`LetterReadRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum LetterReadResponse {
    #[sro_packet(value = 1)]
    Text { index: u8, text: String },
    /// 0x6411 for a place past [`MOST_LETTERS`], 0x6412 for one without a letter.
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// 0x730A — client → server: delete a letter.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct LetterDeleteRequest {
    pub index: u8,
}

/// 0xB30A — server → client: the answer to a [`LetterDeleteRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum LetterDeleteResponse {
    #[sro_packet(value = 1)]
    Deleted { index: u8 },
    /// As in [`LetterReadResponse::Refused`].
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// 0x7309 — client → server: send a letter to the character `receiver`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct LetterSendRequest {
    pub receiver: String,
    pub text: String,
}

/// 0xB309 — server → client: the answer to a [`LetterSendRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum LetterSendResponse {
    #[sro_packet(value = 1)]
    Sent,
    /// 3 without a receiver, 0x6410 without a text or for one past
    /// [`LONGEST_LETTER`], 0x640D for a receiver there is not, 0x6414 for one
    /// who has [`MOST_LETTERS`].
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// 0x730C — client → server: send one letter to each of the `receivers`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct LetterGroupRequest {
    /// One of [`letter_group`].
    pub kind: u8,
    #[sro_packet(max = GUILD_MAX_MEMBERS)]
    pub receivers: Vec<String>,
    pub text: String,
}

/// 0xB30C — server → client: the answer to a [`LetterGroupRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum LetterGroupResponse {
    /// All got it but the ones named here.
    #[sro_packet(value = 1)]
    Sent {
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        failed: Vec<LetterFailure>,
    },
    /// 0x6416 without a guild, 0x6415 for one below the level, 5 for another
    /// kind. 3 and 0x6410 as in [`LetterSendResponse::Refused`].
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// Why a receiver does not get the letter: 0x640D or 0x6414, as in
/// [`LetterSendResponse::Refused`].
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct LetterFailure {
    pub receiver: String,
    pub code: u16,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::both_ways;

    #[test]
    fn the_list() {
        both_ways(LetterListRequest, &[]);
        let letter = |sender: &str, char_model, packed, is_read| LetterEntry {
            sender: sender.into(),
            char_model,
            sent: ServerTime { packed },
            is_read,
        };
        let letters = vec![letter("ab", 7, 5, true), letter("xyz", 8, 6, false)];
        both_ways(
            LetterListResponse::Letters { letters },
            &[
                1, 2, //
                2, 0, b'a', b'b', 7, 0, 0, 0, 5, 0, 0, 0, 1, //
                3, 0, b'x', b'y', b'z', 8, 0, 0, 0, 6, 0, 0, 0, 0,
            ],
        );
    }

    #[test]
    fn a_letter_goes_by_its_place() {
        both_ways(LetterReadRequest { index: 3 }, &[3]);
        let text = "hi".into();
        both_ways(
            LetterReadResponse::Text { index: 3, text },
            &[1, 3, 2, 0, b'h', b'i'],
        );
        both_ways(
            LetterReadResponse::Refused { code: 0x6412 },
            &[2, 0x12, 0x64],
        );
        both_ways(LetterDeleteRequest { index: 3 }, &[3]);
        both_ways(LetterDeleteResponse::Deleted { index: 3 }, &[1, 3]);
        both_ways(
            LetterDeleteResponse::Refused { code: 0x6411 },
            &[2, 0x11, 0x64],
        );
    }

    /// As the original client sent it on 2026-09-29. The answers are made up.
    #[test]
    fn a_letter_is_sent() {
        let letter = LetterSendRequest {
            receiver: "Testmate".into(),
            text: "hello from the measurement lane".into(),
        };
        both_ways(
            letter,
            b"\x08\0Testmate\x1F\0hello from the measurement lane",
        );
        both_ways(LetterSendResponse::Sent, &[1]);
        both_ways(
            LetterSendResponse::Refused { code: 0x640D },
            &[2, 0x0D, 0x64],
        );
    }

    #[test]
    fn a_letter_goes_to_many() {
        let letter = LetterGroupRequest {
            kind: letter_group::GUILD,
            receivers: vec!["ab".into(), "xyz".into()],
            text: "hi".into(),
        };
        both_ways(letter, b"\x01\x02\x02\0ab\x03\0xyz\x02\0hi");
        both_ways(LetterGroupResponse::Sent { failed: vec![] }, &[1, 0]);
        let failure = LetterFailure {
            receiver: "ab".into(),
            code: 0x6414,
        };
        let failed = vec![failure];
        both_ways(
            LetterGroupResponse::Sent { failed },
            &[1, 1, 2, 0, b'a', b'b', 0x14, 0x64],
        );
        both_ways(
            LetterGroupResponse::Refused { code: 0x6416 },
            &[2, 0x16, 0x64],
        );
    }
}
