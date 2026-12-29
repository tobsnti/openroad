//! Chat packets (0x7025 request / 0xB025 response / 0x3026 update / 0x302D
//! restriction), and whose whispers a character does not hear (0x730D request /
//! 0xB30D response).
//!
//! Layouts follow the SilkroadDoc AGENT_CHAT pages, with encodings matched to
//! the go-sro server this client plays against
//! (github.com/ferdoran/go-sro, agent-server/handler/chat): **every string is
//! a u16 byte-count prefix + UTF-8 bytes** — go-sro's packet framework has no
//! UTF-16 writer, so the "chat text is unicode" note from the vSRO docs does
//! not apply here. Other quirks:
//!   * `ChatRequest` carries a receiver name only for whispers — a
//!     `when`-conditional field with no presence flag;
//!   * `ChatUpdate`'s sender is a u32 unique id for proximity channels
//!     (All/AllGM/NPC), a name string for the rest, and absent for notices —
//!     modeled as a discriminated enum on the leading chat-type byte. A chat
//!     type without a variant of its own reads as `ChatUpdate::Other`.

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// Chat channel ids on the wire (`chat_type` bytes).
pub mod chat_type {
    pub const ALL: u8 = 1;
    pub const PM: u8 = 2;
    pub const ALL_GM: u8 = 3;
    pub const PARTY: u8 = 4;
    pub const GUILD: u8 = 5;
    pub const GLOBAL: u8 = 6;
    pub const NOTICE: u8 = 7;
    pub const STALL: u8 = 9;
    pub const UNION: u8 = 11;
    pub const NPC: u8 = 13;
    pub const ACADEMY: u8 = 16;
}

/// 0x7025 — client → server chat send. `chat_index` is a client-side rolling
/// counter echoed back in [`ChatResponse`] to correlate results.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ChatRequest {
    pub chat_type: u8,
    pub chat_index: u8,
    #[sro_packet(when = "chat_type == 2")]
    pub receiver: Option<String>,
    pub message: String,
}

/// 0xB025 — server → client result for a [`ChatRequest`]. `result == 1` is
/// success; `result == 2` carries an error code.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ChatResponse {
    pub result: u8,
    #[sro_packet(when = "result == 2")]
    pub error: Option<u16>,
    pub chat_type: u8,
    pub chat_index: u8,
}

/// 0x3026 — server → client incoming chat line, discriminated on the leading
/// chat-type byte (values match [`chat_type`]).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ChatUpdate {
    #[sro_packet(value = 1)]
    All { sender_id: u32, message: String },
    #[sro_packet(value = 2)]
    Pm { sender: String, message: String },
    #[sro_packet(value = 3)]
    AllGm { sender_id: u32, message: String },
    #[sro_packet(value = 4)]
    Party { sender: String, message: String },
    #[sro_packet(value = 5)]
    Guild { sender: String, message: String },
    #[sro_packet(value = 6)]
    Global { sender: String, message: String },
    /// Chat type 7, the server's global notice: **one** string and no sender.
    ///
    /// Measured on a real vSRO server (`packet_dump/gf_guild/0x3026.log`): the
    /// frame is 95 bytes, `07` + `u16 92` + 92 characters, and the body is
    /// consumed **exactly** — a second string would have left bytes over. It
    /// is also the only senderless kind in this enum, which is what
    /// `ChatLine::display_with` renders as `(Notice):…`.
    ///
    /// Our own stub writes `07 u16+"Server" u16+<text>` instead (136 frames
    /// across two session dumps on 2026-10-23), so against the stub this reads
    /// the sender and drops the text. That is the stub deviating, not this
    /// type: reading two strings here would make a real notice fail to parse
    /// at all, because its single string eats the whole body.
    #[sro_packet(value = 7)]
    Notice { message: String },
    #[sro_packet(value = 9)]
    Stall { sender: String, message: String },
    #[sro_packet(value = 11)]
    Union { sender: String, message: String },
    /// `message` is the key of a text that the player's own files have
    /// [F OpenVSRO, e404152d5: CNetProcessIn::OnChatMessage].
    #[sro_packet(value = 13)]
    Npc { sender_id: u32, message: String },
    #[sro_packet(value = 16)]
    Academy { sender: String, message: String },
    /// Every other chat type (8 and 14 among them): the original reads two
    /// strings for every type but 1, 3, 7 and 13 `[V original handler]`, so
    /// these are read whole, named like the two-string channels above. Which
    /// channel such a type is, is [U].
    #[sro_packet(other)]
    Other {
        kind: u8,
        sender: String,
        message: String,
    },
}

/// 0x302D — server → client chat restriction (mute) for `seconds`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ChatRestriction {
    pub seconds: u8,
}

/// How many names a character can block the whispers of [F OpenVSRO, e404152d5].
pub const MOST_BLOCKED_WHISPERS: usize = 20;

/// 0x730D — client → server: whose whispers to hear no more, or to hear again.
/// The list of them comes with the character record
/// ([`PlayerExtras::blocked_whispers`](super::character_data::PlayerExtras)).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct WhisperBlockRequest {
    pub action: WhisperBlockAction,
    pub name: String,
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
#[repr(u8)]
pub enum WhisperBlockAction {
    #[sro_packet(value = 1)]
    Block,
    #[sro_packet(value = 2)]
    Unblock,
}

/// 0xB30D — server → client: the answer to a [`WhisperBlockRequest`]
/// `[F OpenVSRO, e404152d5]`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct WhisperBlockResponse {
    pub action: WhisperBlockAction,
    /// 0 when it is done, 1 for a name that is on the list, 2 for the
    /// character's own or, to unblock, one that is not on the list, 3 for a full
    /// list, 4 for anything else.
    pub result: u8,
    #[sro_packet(when = "result == 0")]
    pub name: Option<String>,
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;

    use super::*;

    #[test]
    fn chat_request_all_roundtrips() {
        let request = ChatRequest {
            chat_type: chat_type::ALL,
            chat_index: 7,
            receiver: None,
            message: "hi".to_string(),
        };
        assert_eq!(request.byte_size(), 6);
        let bytes: Bytes = request.clone().into();
        assert_eq!(bytes.as_ref(), &[0x01, 0x07, 0x02, 0x00, b'h', b'i']);
        assert_eq!(ChatRequest::try_from(bytes).unwrap(), request);
    }

    #[test]
    fn chat_request_pm_carries_receiver_without_flag_byte() {
        let request = ChatRequest {
            chat_type: chat_type::PM,
            chat_index: 3,
            receiver: Some("Foo".to_string()),
            message: "hi".to_string(),
        };
        assert_eq!(request.byte_size(), 11);
        let bytes: Bytes = request.clone().into();
        assert_eq!(
            bytes.as_ref(),
            &[
                0x02, 0x03, // type, index
                0x03, 0x00, b'F', b'o', b'o', // receiver
                0x02, 0x00, b'h', b'i', // message
            ]
        );
        assert_eq!(ChatRequest::try_from(bytes).unwrap(), request);
    }

    // go-sro's length prefix counts UTF-8 *bytes*, not characters.
    #[test]
    fn chat_request_utf8_len_counts_bytes() {
        let request = ChatRequest {
            chat_type: chat_type::ALL,
            chat_index: 0,
            receiver: None,
            message: "안녕".to_string(),
        };
        assert_eq!(request.byte_size(), 10);
        let bytes: Bytes = request.clone().into();
        assert_eq!(
            bytes.as_ref(),
            &[0x01, 0x00, 0x06, 0x00, 0xEC, 0x95, 0x88, 0xEB, 0x85, 0x95]
        );
        assert_eq!(ChatRequest::try_from(bytes).unwrap(), request);
    }

    #[test]
    fn chat_update_all_carries_unique_id() {
        let update = ChatUpdate::All {
            sender_id: 0x0403_0201,
            message: "hi".to_string(),
        };
        assert_eq!(update.byte_size(), 9);
        let bytes: Bytes = update.clone().into();
        assert_eq!(
            bytes.as_ref(),
            &[0x01, 0x01, 0x02, 0x03, 0x04, 0x02, 0x00, b'h', b'i']
        );
        assert_eq!(ChatUpdate::try_from(bytes).unwrap(), update);
    }

    #[test]
    fn chat_update_party_carries_name() {
        let update = ChatUpdate::Party {
            sender: "Foo".to_string(),
            message: "hi".to_string(),
        };
        assert_eq!(update.byte_size(), 10);
        let bytes: Bytes = update.clone().into();
        assert_eq!(
            bytes.as_ref(),
            &[0x04, 0x03, 0x00, b'F', b'o', b'o', 0x02, 0x00, b'h', b'i']
        );
        assert_eq!(ChatUpdate::try_from(bytes).unwrap(), update);
    }

    #[test]
    fn chat_update_notice_has_no_sender() {
        let update = ChatUpdate::Notice {
            message: "hi".to_string(),
        };
        assert_eq!(update.byte_size(), 5);
        let bytes: Bytes = update.clone().into();
        assert_eq!(bytes.as_ref(), &[0x07, 0x02, 0x00, b'h', b'i']);
        assert_eq!(ChatUpdate::try_from(bytes).unwrap(), update);
    }

    /// The real server's notice, byte for byte: `packet_dump/gf_guild/0x3026.log`
    /// (2026-09, 95 bytes). Pinned because the obvious "fix" for our stub's
    /// two-string notice — reading a sender first — would break exactly this
    /// frame: the sender read would swallow the message and the second read
    /// would run off the end.
    #[test]
    fn a_real_servers_notice_is_one_string_that_fills_the_body() {
        let text = "You're not allowed to use special characters in this \
                    textfield. We've replaced them for you.";
        let mut body = vec![0x07];
        body.extend_from_slice(&(text.len() as u16).to_le_bytes());
        body.extend_from_slice(text.as_bytes());
        assert_eq!(body.len(), 95, "the captured frame is 95 bytes");

        let update = ChatUpdate::try_from(Bytes::from(body.clone())).unwrap();
        assert_eq!(
            update,
            ChatUpdate::Notice {
                message: text.to_string()
            }
        );
        // round-trips to the same 95 bytes: nothing of the body is left over
        let back: Bytes = update.into();
        assert_eq!(back.as_ref(), body.as_slice());
    }

    /// Chat types 8 and 14 have no variant of their own; the frame the
    /// original reads for them, type + two strings, round-trips whole.
    #[test]
    fn chat_update_other_types_read_two_strings() {
        for kind in [8, 14] {
            let body = [kind, 0x03, 0x00, b'F', b'o', b'o', 0x02, 0x00, b'h', b'i'];
            let update = ChatUpdate::try_from(Bytes::copy_from_slice(&body)).unwrap();
            assert_eq!(
                update,
                ChatUpdate::Other {
                    kind,
                    sender: "Foo".to_string(),
                    message: "hi".to_string(),
                }
            );
            assert_eq!(update.byte_size(), body.len());
            let back: Bytes = update.into();
            assert_eq!(back.as_ref(), &body);
        }
    }

    #[test]
    fn chat_response_success_has_no_error() {
        let response = ChatResponse {
            result: 1,
            error: None,
            chat_type: chat_type::ALL,
            chat_index: 7,
        };
        assert_eq!(response.byte_size(), 3);
        let bytes: Bytes = response.clone().into();
        assert_eq!(bytes.as_ref(), &[0x01, 0x01, 0x07]);
        assert_eq!(ChatResponse::try_from(bytes).unwrap(), response);
    }

    #[test]
    fn chat_response_error_carries_code() {
        let response = ChatResponse {
            result: 2,
            error: Some(0x0003),
            chat_type: chat_type::PM,
            chat_index: 9,
        };
        assert_eq!(response.byte_size(), 5);
        let bytes: Bytes = response.clone().into();
        assert_eq!(bytes.as_ref(), &[0x02, 0x03, 0x00, 0x02, 0x09]);
        assert_eq!(ChatResponse::try_from(bytes).unwrap(), response);
    }

    #[test]
    fn chat_restriction_roundtrips() {
        let restriction = ChatRestriction { seconds: 30 };
        assert_eq!(restriction.byte_size(), 1);
        let bytes: Bytes = restriction.clone().into();
        assert_eq!(bytes.as_ref(), &[30]);
        assert_eq!(ChatRestriction::try_from(bytes).unwrap(), restriction);
    }

    /// The bytes are the original client's own.
    #[test]
    fn a_block_is_asked_for_by_name() {
        let body = Bytes::from_static(b"\x01\x08\0Testmate");
        let request = WhisperBlockRequest {
            action: WhisperBlockAction::Block,
            name: "Testmate".to_string(),
        };
        assert_eq!(
            WhisperBlockRequest::try_from(body.clone()).unwrap(),
            request
        );
        assert_eq!(Bytes::from(request), body);
    }

    #[test]
    fn a_block_is_answered_by_name_only_when_it_is_done() {
        let answers = [
            (0, Some("Foo".to_string()), &b"\x02\0\x03\0Foo"[..]),
            (2, None, b"\x02\x02"),
        ];
        for (result, name, body) in answers {
            let body = Bytes::from_static(body);
            let answer = WhisperBlockResponse {
                action: WhisperBlockAction::Unblock,
                result,
                name,
            };
            assert_eq!(
                WhisperBlockResponse::try_from(body.clone()).unwrap(),
                answer
            );
            assert_eq!(Bytes::from(answer), body);
        }
    }

    // Not a wire packet: pins the derive's UTF-16 (`size = 2`) support —
    // the length prefix must count UTF-16 code units, not Rust bytes —
    // for future vSRO-compatible packets, since no live packet uses it now.
    #[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
    struct WideString {
        #[sro_packet(size = 2)]
        text: String,
    }

    #[test]
    fn utf16_strings_count_code_units() {
        let wide = WideString {
            text: "안녕".to_string(),
        };
        assert_eq!(wide.byte_size(), 6);
        let bytes: Bytes = wide.clone().into();
        assert_eq!(bytes.as_ref(), &[0x02, 0x00, 0x48, 0xC5, 0x55, 0xB1]);
        assert_eq!(WideString::try_from(bytes).unwrap(), wide);
    }
}
