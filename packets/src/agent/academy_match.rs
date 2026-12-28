//! The matching board of the academies: an academy says there whom it looks for (0x747A to
//! 0x747C), and who has none reads it (0x747D) and asks to join (0x747E, 0x347F).
//!
//! It works as the matching of parties does ([`crate::agent::party`]). A vSRO server lists an
//! empty board with `01 00 00 00` [V capture, peer vSRO]. The rest is the original's
//! [F OpenVSRO, e404152d5], as no capture has an entry.

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// The academy looks for apprentices ([`AcademyMatchForm::seeks`]).
pub const ACADEMY_SEEKS_APPRENTICES: u8 = 1;
/// The academy looks for guardians ([`AcademyMatchForm::seeks`]).
pub const ACADEMY_SEEKS_GUARDIANS: u8 = 2;

/// What the leader of an academy writes on the board.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyMatchForm {
    pub number: u32,
    pub academy_id: u32,
    pub seeks: u8,
    pub title: String,
}

/// 0x747A — client → server: write an entry.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyMatchCreationRequest {
    pub entry: AcademyMatchForm,
}

/// 0x747B — client → server: change the entry of this number.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyMatchEditedRequest {
    pub entry: AcademyMatchForm,
}

/// 0x747C — client → server: take the entry of this number off the board.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyMatchDeleteRequest {
    pub number: u32,
}

/// 0x747D — client → server: read a page of the board.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyMatchListRequest {
    pub page: u8,
}

/// 0x747E — client → server: ask to join the academy of this entry. Its leader gets an
/// [`AcademyMatchJoinNotify`] on the same opcode.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyMatchJoinRequest {
    pub number: u32,
}

/// 0x747E — server → client: somebody asks to join the player's academy.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyMatchJoinNotify {
    /// This and the next go back with the [`AcademyMatchJoinResponse`].
    pub request_id: u32,
    pub join_id: u32,
    pub number: u32,
    /// The account of who asks.
    pub applicant_id: u32,
    pub level: u8,
    pub highest_level: u8,
    pub ref_id: u32,
    pub name: String,
}

/// 0x347F — client → server: the answer to an [`AcademyMatchJoinNotify`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyMatchJoinResponse {
    pub request_id: u32,
    pub join_id: u32,
    /// 1 accept, 0 decline.
    pub accept: u8,
}

/// 0xB47A — server → client: the new entry, or why there is none.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyMatchCreationResponse {
    pub result: u8,
    #[sro_packet(when = "result == 1")]
    pub entry: Option<AcademyMatchForm>,
    /// How many have graduated from the academy.
    #[sro_packet(when = "result == 1")]
    pub graduates: Option<u32>,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

/// 0xB47B — server → client: the changed entry, or why it is not.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyMatchEditedResponse {
    pub result: u8,
    #[sro_packet(when = "result == 1")]
    pub entry: Option<AcademyMatchForm>,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

/// 0xB47C — server → client: the number of the entry that is gone, or why it is not.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyMatchDeleteResponse {
    pub result: u8,
    #[sro_packet(when = "result == 1")]
    pub number: Option<u32>,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

/// 0xB47D — server → client: a page of the board.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyMatchListResponse {
    pub result: u8,
    #[sro_packet(when = "result == 1")]
    pub page: Option<AcademyMatchListPage>,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

/// The client knows its own entry only by its place, which is the first.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyMatchListPage {
    pub page_count: u8,
    pub page_index: u8,
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub entries: Vec<AcademyMatchEntry>,
}

/// An entry and what the board tells of its academy.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyMatchEntry {
    pub entry: AcademyMatchForm,
    /// When the entry was written or last changed, in Unix time.
    pub registered_at: u32,
    pub level: u8,
    pub highest_level: u8,
    pub leader_ref_id: u32,
    pub leader: String,
    pub graduates: u32,
    pub honor_rank: u8,
    pub guardians: u32,
    pub apprentices: u32,
}

/// 0xB47E — server → client: what the leader said to who asked.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyMatchJoinAck {
    pub result: u8,
    /// 1 yes, 0 no, 2 nothing.
    #[sro_packet(when = "result == 1")]
    pub answer: Option<u8>,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::decode_exact_as;

    const FORM: &[u8] = b"\x04\0\0\0\x03\0\0\0\x02\x04\0Join";

    fn form() -> AcademyMatchForm {
        AcademyMatchForm {
            number: 4,
            academy_id: 3,
            seeks: ACADEMY_SEEKS_GUARDIANS,
            title: "Join".to_owned(),
        }
    }

    /// Witness: the original client, and for the answer a vSRO server, `0xb47d.log`.
    #[test]
    fn an_empty_board_has_no_page() {
        let first = AcademyMatchListRequest { page: 0 };
        assert_eq!(decode_exact_as(&[0]), Ok(first));

        let empty = AcademyMatchListResponse {
            result: 1,
            page: Some(AcademyMatchListPage {
                page_count: 0,
                page_index: 0,
                entries: vec![],
            }),
            error_code: None,
        };
        assert_eq!(decode_exact_as(&[1, 0, 0, 0]), Ok(empty));
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_page_tells_of_the_academy_of_an_entry() {
        let entry = AcademyMatchEntry {
            entry: form(),
            registered_at: 0x6950_D2F0,
            level: 61,
            highest_level: 62,
            leader_ref_id: 1907,
            leader: "Hero".to_owned(),
            graduates: 5,
            honor_rank: 2,
            guardians: 1,
            apprentices: 4,
        };
        let list = AcademyMatchListResponse {
            result: 1,
            page: Some(AcademyMatchListPage {
                page_count: 2,
                page_index: 1,
                entries: vec![entry],
            }),
            error_code: None,
        };
        let leader = b"\xF0\xD2\x50\x69\x3D\x3E\x73\x07\0\0\x04\0Hero";
        let counts = [5, 0, 0, 0, 2, 1, 0, 0, 0, 4, 0, 0, 0];
        let wire = [&[1, 2, 1, 1][..], FORM, leader, &counts].concat();
        assert_eq!(decode_exact_as(&wire), Ok(list));
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_new_entry_comes_back_with_the_graduates() {
        let request = AcademyMatchCreationRequest { entry: form() };
        assert_eq!(decode_exact_as(FORM), Ok(request));

        let written = AcademyMatchCreationResponse {
            result: 1,
            entry: Some(form()),
            graduates: Some(5),
            error_code: None,
        };
        let wire = [&[1][..], FORM, &[5, 0, 0, 0]].concat();
        assert_eq!(decode_exact_as(&wire), Ok(written));
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn the_leader_answers_who_asks_with_both_numbers() {
        let question = AcademyMatchJoinNotify {
            request_id: 7,
            join_id: 8,
            number: 4,
            applicant_id: 21,
            level: 19,
            highest_level: 20,
            ref_id: 1907,
            name: "Hero".to_owned(),
        };
        let numbers = [7, 0, 0, 0, 8, 0, 0, 0, 4, 0, 0, 0, 21, 0, 0, 0];
        let who = b"\x13\x14\x73\x07\0\0\x04\0Hero";
        let wire = [&numbers[..], who].concat();
        assert_eq!(decode_exact_as(&wire), Ok(question));

        let yes = AcademyMatchJoinResponse {
            request_id: 7,
            join_id: 8,
            accept: 1,
        };
        assert_eq!(decode_exact_as(&[7, 0, 0, 0, 8, 0, 0, 0, 1]), Ok(yes));
        let no_answer = AcademyMatchJoinAck {
            result: 1,
            answer: Some(2),
            error_code: None,
        };
        assert_eq!(decode_exact_as(&[1, 2]), Ok(no_answer));
    }
}
