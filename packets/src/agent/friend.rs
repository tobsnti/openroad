//! Friends: the question to become one (0x7302, both ways) and its answer
//! (0x3303), parting with one (0x7304), and what a character hears of its
//! friends: all of them when it enters the world (0x3305), then what changes
//! (0x3B07). The last one tells of letters too.
//!
//! 0x3305 is captured, 239 times, and every one was empty `[V capture, peer
//! vSRO]`. Its entries are as the original client's parser reads them
//! `[V original handler]`. The client's 0x7302 is captured twice `[V capture,
//! original client]`. What the fields mean, and all else here, is
//! `[F OpenVSRO, e404152d5]`.
//!
//! A character goes by its id in the server's database, not by its unique id:
//! a friend need not be in the game.

use crate::agent::ingame::ServerTime;
use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// How many friends a character can have.
pub const MOST_FRIENDS: usize = 20;

/// 0x3305 — server → client: all friends, by their ids. It comes at every entry
/// into the world, after a teleport too.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct FriendListInfo {
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub friends: Vec<FriendEntry>,
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct FriendEntry {
    pub char_id: u32,
    pub name: String,
    /// The character's row in the reference data, which says of which race it is.
    pub char_model: u32,
    pub is_offline: bool,
}

/// 0x7302 — client → server: ask the character `name` to become a friend.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct FriendAddRequest {
    pub name: String,
}

/// 0x7302 — server → client: the character `name` wants to become a friend. The
/// client asks its player, and answers with [`FriendAnswerRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct FriendQuestion {
    pub question: u32,
    /// The JID of who asks. The client only hands it back.
    pub asker: u32,
    pub name: String,
}

/// 0x3303 — client → server: the answer to a [`FriendQuestion`], whose two
/// numbers it repeats.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct FriendAnswerRequest {
    pub question: u32,
    pub asker: u32,
    /// [`FRIEND_ACCEPTED`] or [`FRIEND_REFUSED`].
    pub answer: u8,
}

pub const FRIEND_REFUSED: u8 = 0;
pub const FRIEND_ACCEPTED: u8 = 1;
/// No answer in time.
pub const FRIEND_EXPIRED: u8 = 2;

/// 0xB302 — server → client: nothing comes of a [`FriendAddRequest`], and why.
/// There is none for a yes: both hear [`FriendUpdate::Added`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct FriendAddResponse {
    /// 2, a refusal.
    pub result: u8,
    pub code: u16,
    /// How the question ended: [`FRIEND_REFUSED`] or [`FRIEND_EXPIRED`].
    #[sro_packet(when = "code == FRIEND_DECLINED")]
    pub answer: Option<u8>,
    /// Who was asked, and hears this too.
    #[sro_packet(when = "code == FRIEND_DECLINED")]
    pub asked: Option<String>,
}

/// [`FriendAddResponse::code`] of a question that ended without a yes.
pub const FRIEND_DECLINED: u16 = 0x640B;

/// 0x7304 — client → server: part with a friend.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct FriendRemoveRequest {
    pub char_id: u32,
}

/// 0xB304 — server → client: the answer to a [`FriendRemoveRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum FriendRemoveResponse {
    /// [`FriendUpdate::Removed`] has said it already.
    #[sro_packet(value = 1)]
    Removed { char_id: u32 },
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// 0x3B07 — server → client: something changed about the friends or the letters
/// ([`super::letter`]).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum FriendUpdate {
    /// One more. It is in the game.
    #[sro_packet(value = 2)]
    Added {
        char_id: u32,
        name: String,
        /// [`FriendEntry::char_model`].
        char_model: u32,
    },
    /// One less, whoever of the two parted.
    #[sro_packet(value = 3)]
    Removed { char_id: u32 },
    /// One came into the game or left it.
    #[sro_packet(value = 4)]
    Presence { char_id: u32, is_offline: bool },
    /// A letter has come. The client puts it behind the ones it knows of.
    #[sro_packet(value = 8)]
    Letter {
        sender: String,
        /// [`FriendEntry::char_model`].
        char_model: u32,
        sent: ServerTime,
    },
    /// So many letters are not read yet. It comes once at the login, and not
    /// without such a letter.
    #[sro_packet(value = 9)]
    UnreadLetters { count: u8 },
    /// The original's client takes any other kind for a mistake of the server's.
    #[sro_packet(other)]
    Other { kind: u8 },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::both_ways;

    /// The captured body, and two friends made up: with a field too many, only
    /// the second one shows it (#546).
    #[test]
    fn the_list() {
        both_ways(FriendListInfo { friends: vec![] }, &[0]);
        let friend = |char_id, name: &str, char_model, is_offline| FriendEntry {
            char_id,
            name: name.into(),
            char_model,
            is_offline,
        };
        let friends = vec![friend(0x101, "ab", 7, false), friend(0x202, "xyz", 8, true)];
        both_ways(
            FriendListInfo { friends },
            &[
                2, //
                1, 1, 0, 0, 2, 0, b'a', b'b', 7, 0, 0, 0, 0, //
                2, 2, 0, 0, 3, 0, b'x', b'y', b'z', 8, 0, 0, 0, 1,
            ],
        );
    }

    /// As the original client sent it on 2026-09-29.
    #[test]
    fn a_wish_for_a_friend() {
        let name = "Testmate".into();
        both_ways(FriendAddRequest { name }, b"\x08\0Testmate");
    }

    /// Only the end of a question names an answer and a character.
    #[test]
    fn a_refusal() {
        let full = FriendAddResponse {
            result: 2,
            code: 0x6408,
            answer: None,
            asked: None,
        };
        both_ways(full, &[2, 0x08, 0x64]);
        let declined = FriendAddResponse {
            result: 2,
            code: FRIEND_DECLINED,
            answer: Some(FRIEND_EXPIRED),
            asked: Some("ab".into()),
        };
        both_ways(declined, &[2, 0x0B, 0x64, 2, 2, 0, b'a', b'b']);
    }

    #[test]
    fn what_changes() {
        let added = FriendUpdate::Added {
            char_id: 5,
            name: "ab".into(),
            char_model: 7,
        };
        both_ways(added, &[2, 5, 0, 0, 0, 2, 0, b'a', b'b', 7, 0, 0, 0]);
        both_ways(FriendUpdate::Removed { char_id: 5 }, &[3, 5, 0, 0, 0]);
        let left = FriendUpdate::Presence {
            char_id: 5,
            is_offline: true,
        };
        both_ways(left, &[4, 5, 0, 0, 0, 1]);
        let letter = FriendUpdate::Letter {
            sender: "ab".into(),
            char_model: 7,
            sent: ServerTime { packed: 9 },
        };
        both_ways(letter, &[8, 2, 0, b'a', b'b', 7, 0, 0, 0, 9, 0, 0, 0]);
        both_ways(FriendUpdate::UnreadLetters { count: 3 }, &[9, 3]);
    }
}
