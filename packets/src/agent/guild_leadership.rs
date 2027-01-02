//! Guild leadership: master transfer (0x7103/0xB103), the nickname of a member
//! (0x7256/0xB256/0x3256), the election of a new master (0x7105/0x7106/0x7107,
//! their acks and 0x3908), and what the guild has spent its points on
//! (0x7501/0xB501).
//!
//! Idea: a guild whose master stays away elects another. The members on the list
//! of the election are its candidates and its voters alike, and each is known by
//! its place in that list. The original calls it a *master release*.
//!
//! Layouts: the original's builders and readers [V original client]. What the
//! fields mean is [F OpenVSRO, e404152d5] where nothing else stands.

use crate::Message;
use bytes::{BufMut, Bytes, BytesMut};

use crate::agent::guild::guild_op_ack;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// The one election error code recovered from the binary: the original answers
/// it with `UIIT_MSG_MRELEASEERR_NOTVOTETIME` instead of the generic error box
/// [V original handler]. "MRELEASE" is *master release* — the impeachment vote.
pub const GUILD_ELECTION_NOT_VOTE_TIME: u16 = 0x4C33;

// --- C->S -------------------------------------------------------------------

/// 0x7103 — hand the guild master role over, body `b4 b4` [V original builder].
/// What the two are is [F OpenVSRO, 3fd41c714].
///
/// Its ack shows the original's own name for this: the only `UIIT_*` strings in
/// its handler are `UIIT_MSG_MLEAVE_SUCCESS` (master *leave*) and the
/// message-box title.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildMasterTransferRequest {
    /// The NPC for guilds that stands near.
    pub npc_unique_id: u32,
    /// The new master, by [`GuildMember::member_id`](super::guild::GuildMember).
    pub member_id: u32,
}

/// 0x7256 — the master gives a member a nickname, body `b4 strA`
/// [V original builder]. An empty one takes it away.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildNicknameRequest {
    /// See [`GuildMember::member_id`](super::guild::GuildMember).
    pub member_id: u32,
    pub nickname: String,
}

/// 0x7105 — any member starts the election of a new master.
/// Body `b4` [V original builder].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildElectionStartRequest {
    /// The NPC for guilds the client talks to.
    pub npc_unique_id: u32,
}

/// 0x7106 — ask who can be elected, and how many votes each has.
/// Body `b4` [V original builder].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildElectionParticipateRequest {
    pub election_id: u32,
}

/// 0x7107 — cast one's vote, or move it. Body `b4 b4 b1` [V original builder].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildElectionVoteRequest {
    /// The NPC for guilds the client talks to.
    pub npc_unique_id: u32,
    pub election_id: u32,
    /// The place in [`GuildElectionRoster::entries`].
    pub choice: u8,
}

/// 0x7501 — ask what the guild has spent its points on.
/// Body `b4` [V original builder].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildGpHistoryRequest {
    /// The NPC for guilds the client talks to.
    pub npc_unique_id: u32,
}

// --- S->C -------------------------------------------------------------------

guild_op_ack! {
    /// 0xB103 — ack for [`GuildMasterTransferRequest`] [V original handler].
    ///
    /// The success arm carries **no** successor id: any roster change arrives
    /// through `0x38F5`/`0x3100`, so a consumer must not expect one here.
    GuildMasterTransferAck when "result == 2"
}

/// 0xB256 — ack for [`GuildNicknameRequest`] [V original handler].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildNicknameAck {
    pub result: u8,
    #[sro_packet(when = "result == 1")]
    pub given: Option<GuildNickname>,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

impl GuildNicknameAck {
    /// The answer that tells `outcome`: 1 and the nickname, or 2 and the code.
    pub fn of(outcome: Result<GuildNickname, u16>) -> Self {
        let (given, error_code) = match outcome {
            Ok(given) => (Some(given), None),
            Err(code) => (None, Some(code)),
        };
        Self {
            result: if given.is_some() { 1 } else { 2 },
            given,
            error_code,
        }
    }
}

/// The nickname a member has now [F OpenVSRO, e404152d5].
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildNickname {
    pub guild_id: u32,
    pub member_id: u32,
    pub nickname: String,
}

/// 0x3256 — a member of the guild has a nickname. The guild hears it, and who
/// sees the member [F OpenVSRO, e404152d5].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildNicknameUpdate {
    pub guild_id: u32,
    /// The member, by its name.
    pub member: String,
    pub nickname: String,
}

guild_op_ack! {
    /// 0xB105 — ack for [`GuildElectionStartRequest`] [V original handler].
    /// [`GUILD_ELECTION_NOT_VOTE_TIME`] is the one code it special-cases.
    GuildElectionStartAck when "result == 2"
}

guild_op_ack! {
    /// 0xB107 — ack for [`GuildElectionVoteRequest`] [V original handler]. Only a
    /// refusal is sent: a vote shows in 0x3908. Its codes are of another table
    /// than those of the other guild acks, the one of 0xB106.
    GuildElectionVoteAck when "result == 2"
}

/// One row of a [`GuildElectionRoster`].
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq, Eq)]
pub struct GuildElectionEntry {
    /// See [`GuildMember::member_id`](super::guild::GuildMember).
    pub member_id: u32,
    pub votes: u8,
}

/// 0xB106 — ack for [`GuildElectionParticipateRequest`] [V original handler]: who
/// can be elected, which are also those that may vote.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct GuildElectionRoster {
    pub result: u8,
    pub election_id: u32,
    /// How long the election still lasts, in milliseconds.
    pub left_ms: u32,
    pub entries: Vec<GuildElectionEntry>,
    pub error_code: Option<u16>,
}

impl GuildElectionRoster {
    /// The refusal with this code.
    pub fn refused(code: u16) -> Self {
        Self {
            result: 2,
            election_id: 0,
            left_ms: 0,
            entries: Vec::new(),
            error_code: Some(code),
        }
    }

    pub fn is_success(&self) -> bool {
        self.result == 1
    }
}

impl TryFrom<Bytes> for GuildElectionRoster {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        let mut c = Cursor::new(&value);
        let result = c.u8()?;
        if result != 1 {
            return Ok(GuildElectionRoster {
                result,
                election_id: 0,
                left_ms: 0,
                entries: Vec::new(),
                error_code: c.u16().ok(),
            });
        }
        let election_id = c.u32()?;
        let left_ms = c.u32()?;
        let count = c.u8()?;
        let mut entries = Vec::with_capacity(count as usize);
        for _ in 0..count {
            entries.push(GuildElectionEntry {
                member_id: c.u32()?,
                votes: c.u8()?,
            });
        }
        Ok(GuildElectionRoster {
            result,
            election_id,
            left_ms,
            entries,
            error_code: None,
        })
    }
}

impl From<GuildElectionRoster> for Bytes {
    fn from(p: GuildElectionRoster) -> Self {
        let mut buf = BytesMut::new();
        buf.put_u8(p.result);
        if p.result == 1 {
            buf.put_u32_le(p.election_id);
            buf.put_u32_le(p.left_ms);
            buf.put_u8(p.entries.len() as u8);
            for e in &p.entries {
                buf.put_u32_le(e.member_id);
                buf.put_u8(e.votes);
            }
        } else if let Some(code) = p.error_code {
            buf.put_u16_le(code);
        }
        buf.freeze()
    }
}

/// An election that runs. A member that enters the world has it behind the members
/// in the record of its guild (0x3101).
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildElection {
    pub election_id: u32,
    /// Always 0, the election of a master.
    pub kind: u8,
    /// How long it still lasts, in milliseconds.
    pub left_ms: u32,
}

/// 0x3908 — what happens in an election. All members in the game hear it.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum GuildElectionUpdate {
    #[sro_packet(value = 1)]
    Began { election: GuildElection },
    #[sro_packet(value = 3)]
    Over { election_id: u32, end: ElectionEnd },
    /// A vote went to the place `to` of the list, which has `votes` now. It came
    /// from the place `from`, [`NO_CHOICE`] for a first vote.
    #[sro_packet(value = 4)]
    Voted {
        election_id: u32,
        from: u8,
        to: u8,
        votes: u8,
    },
    #[sro_packet(value = 5)]
    Time { election_id: u32, left_ms: u32 },
}

/// See [`GuildElectionUpdate::Voted`].
pub const NO_CHOICE: u8 = 0xFF;

/// How an election ended.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ElectionEnd {
    /// This member is the master now.
    #[sro_packet(value = 1)]
    Elected { member_id: u32 },
    /// The time was up before enough had voted for one.
    #[sro_packet(value = 2)]
    Broken,
}

/// Points the guild has spent at once. The answer of a fortress to its points has the same
/// rows (`siege_request.rs`).
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq, Eq)]
pub struct GuildGpHistoryEntry {
    /// When, in Unix time: the original passes it to the CRT's `_localtime32_s`
    /// [V original handler].
    pub timestamp: u32,
    /// Who spent them.
    pub member_name: String,
    pub gp: u32,
    /// What on: 0 to 8, among them [`GP_FOR_LEVEL`] and [`GP_FOR_GOODS`]. The
    /// others are for a fortress.
    pub reason: u8,
}

/// The blessing of a fortress.
pub const GP_FOR_BLESSING: u8 = 0;
/// A structure of the fortress of the guild was built up.
pub const GP_FOR_STRUCTURE: u8 = 1;
/// A helper of the fortress of the guild was hired.
pub const GP_FOR_HELPERS: u8 = 2;
/// The smith or the trainer of the fortress of the guild was given an order.
pub const GP_FOR_FORGE: u8 = 4;
/// The guild rose to its next level.
pub const GP_FOR_LEVEL: u8 = 5;
/// The master bought something in the store for guilds.
pub const GP_FOR_GOODS: u8 = 6;
/// The way into the cave of a fortress.
pub const GP_FOR_CAVE: u8 = 7;

/// 0xB501 — what the guild has spent its points on, the last first
/// [V original handler].
///
/// Stated deviation (ADR-0009): openroad always reads the entries the count
/// announces, while the original reads them only while its window for them is open
/// [V original handler], so a server sends them only to who asked.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct GuildGpHistoryResponse {
    pub result: u8,
    pub entries: Vec<GuildGpHistoryEntry>,
    pub error_code: Option<u16>,
}

impl GuildGpHistoryResponse {
    /// The answer that tells `outcome`: 1 and the entries, or 2 and the code.
    pub fn of(outcome: Result<Vec<GuildGpHistoryEntry>, u16>) -> Self {
        Self {
            result: if outcome.is_ok() { 1 } else { 2 },
            error_code: outcome.as_ref().err().copied(),
            entries: outcome.unwrap_or_default(),
        }
    }

    pub fn is_success(&self) -> bool {
        self.result == 1
    }
}

impl TryFrom<Bytes> for GuildGpHistoryResponse {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        let mut c = Cursor::new(&value);
        let result = c.u8()?;
        if result != 1 {
            return Ok(GuildGpHistoryResponse {
                result,
                entries: Vec::new(),
                error_code: c.u16().ok(),
            });
        }
        let count = c.u8()?;
        let mut entries = Vec::with_capacity(count as usize);
        for _ in 0..count {
            entries.push(GuildGpHistoryEntry {
                timestamp: c.u32()?,
                member_name: c.string()?,
                gp: c.u32()?,
                reason: c.u8()?,
            });
        }
        Ok(GuildGpHistoryResponse {
            result,
            entries,
            error_code: None,
        })
    }
}

impl From<GuildGpHistoryResponse> for Bytes {
    fn from(p: GuildGpHistoryResponse) -> Self {
        let mut buf = BytesMut::new();
        buf.put_u8(p.result);
        if p.result == 1 {
            buf.put_u8(p.entries.len() as u8);
            for e in &p.entries {
                buf.put_u32_le(e.timestamp);
                buf.put_u16_le(e.member_name.len() as u16);
                buf.extend_from_slice(e.member_name.as_bytes());
                buf.put_u32_le(e.gp);
                buf.put_u8(e.reason);
            }
        } else if let Some(code) = p.error_code {
            buf.put_u16_le(code);
        }
        buf.freeze()
    }
}

struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], SerializationError> {
        let end = self.pos.checked_add(n).ok_or_else(short)?;
        let slice = self.buf.get(self.pos..end).ok_or_else(short)?;
        self.pos = end;
        Ok(slice)
    }
    fn u8(&mut self) -> Result<u8, SerializationError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, SerializationError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, SerializationError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn string(&mut self) -> Result<String, SerializationError> {
        let len = self.u16()? as usize;
        Ok(String::from_utf8_lossy(self.take(len)?).into_owned())
    }
}

fn short() -> SerializationError {
    SerializationError::IoError(std::io::Error::new(
        std::io::ErrorKind::UnexpectedEof,
        "short guild leadership body",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_leadership_requests_carry_their_builder_widths() {
        let transfer = GuildMasterTransferRequest {
            npc_unique_id: 1,
            member_id: 2,
        };
        let wire: Bytes = transfer.clone().into();
        assert_eq!(wire.len(), 8);
        assert_eq!(
            GuildMasterTransferRequest::try_from(wire).unwrap(),
            transfer
        );

        let vote = GuildElectionVoteRequest {
            npc_unique_id: 1,
            election_id: 2,
            choice: 3,
        };
        let wire: Bytes = vote.clone().into();
        assert_eq!(wire.len(), 9);
        assert_eq!(GuildElectionVoteRequest::try_from(wire).unwrap(), vote);

        let history = GuildGpHistoryRequest { npc_unique_id: 9 };
        let wire: Bytes = history.clone().into();
        assert_eq!(wire.as_ref(), &[9, 0, 0, 0]);
        assert_eq!(GuildGpHistoryRequest::try_from(wire).unwrap(), history);
    }

    /// Witness: only OpenVSRO; no capture has a nickname.
    #[test]
    fn a_nickname_goes_to_a_member_by_its_number() {
        use crate::judge::decode_exact_as;
        let request = GuildNicknameRequest {
            member_id: 2,
            nickname: "Smith".into(),
        };
        let wire = [&[2, 0, 0, 0, 5, 0][..], b"Smith"].concat();
        assert_eq!(decode_exact_as(&wire), Ok(request));

        let given = GuildNickname {
            guild_id: 1,
            member_id: 2,
            nickname: "Smith".into(),
        };
        let ok = [&[1, 1, 0, 0, 0][..], &wire].concat();
        assert_eq!(decode_exact_as(&ok), Ok(GuildNicknameAck::of(Ok(given))));
        let refused = GuildNicknameAck::of(Err(0x4C4D));
        assert_eq!(decode_exact_as(&[2, 0x4D, 0x4C]), Ok(refused));

        let told = GuildNicknameUpdate {
            guild_id: 1,
            member: "Kiro".into(),
            nickname: "Smith".into(),
        };
        let wire = b"\x01\0\0\0\x04\0Kiro\x05\0Smith";
        assert_eq!(decode_exact_as(wire), Ok(told));
    }

    /// The three plain acks are the shared cluster form, including the one
    /// recovered error constant.
    #[test]
    fn the_election_start_ack_carries_the_not_vote_time_code() {
        let refused = Bytes::from_static(&[0x02, 0x33, 0x4C]);
        let ack = GuildElectionStartAck::try_from(refused.clone()).unwrap();
        assert_eq!(ack.error_code, Some(GUILD_ELECTION_NOT_VOTE_TIME));
        assert_eq!(Bytes::from(ack), refused);

        let ok = Bytes::from_static(&[0x01]);
        assert!(GuildMasterTransferAck::try_from(ok.clone())
            .unwrap()
            .is_success());
        assert!(GuildElectionVoteAck::try_from(ok).unwrap().is_success());
    }

    /// 10 + 5*N bytes on success — the shape the server writer emits
    /// field-for-field.
    #[test]
    fn the_election_roster_is_ten_bytes_plus_five_per_entry() {
        let msg = GuildElectionRoster {
            result: 1,
            election_id: 7,
            left_ms: 0x1234,
            entries: vec![
                GuildElectionEntry {
                    member_id: 11,
                    votes: 0,
                },
                GuildElectionEntry {
                    member_id: 22,
                    votes: 1,
                },
            ],
            error_code: None,
        };
        let wire: Bytes = msg.clone().into();
        assert_eq!(wire.len(), 10 + 5 * 2);
        assert_eq!(GuildElectionRoster::try_from(wire).unwrap(), msg);
    }

    /// The error arm is the canonical three bytes and carries no roster.
    #[test]
    fn a_refused_election_roster_is_three_bytes() {
        let refused = Bytes::from_static(&[0x02, 0x0E, 0x1C]);
        let decoded = GuildElectionRoster::try_from(refused.clone()).unwrap();
        assert!(!decoded.is_success());
        assert_eq!(decoded.error_code, Some(0x1C0E));
        assert!(decoded.entries.is_empty());
        assert_eq!(Bytes::from(decoded), refused);
    }

    /// Witness: only OpenVSRO; no capture has an election.
    #[test]
    fn the_guild_hears_what_happens_in_an_election() {
        use crate::judge::decode_exact_as;
        let election_id = 7;
        let election = GuildElection {
            election_id,
            kind: 0,
            left_ms: 600_000,
        };
        let updates: [(&[u8], GuildElectionUpdate); 5] = [
            (
                &[1, 7, 0, 0, 0, 0, 0xC0, 0x27, 0x09, 0],
                GuildElectionUpdate::Began { election },
            ),
            (
                &[4, 7, 0, 0, 0, 0xFF, 2, 1],
                GuildElectionUpdate::Voted {
                    election_id,
                    from: NO_CHOICE,
                    to: 2,
                    votes: 1,
                },
            ),
            (
                &[5, 7, 0, 0, 0, 0x60, 0xEA, 0, 0],
                GuildElectionUpdate::Time {
                    election_id,
                    left_ms: 60_000,
                },
            ),
            (
                &[3, 7, 0, 0, 0, 1, 5, 0, 0, 0],
                GuildElectionUpdate::Over {
                    election_id,
                    end: ElectionEnd::Elected { member_id: 5 },
                },
            ),
            (
                &[3, 7, 0, 0, 0, 2],
                GuildElectionUpdate::Over {
                    election_id,
                    end: ElectionEnd::Broken,
                },
            ),
        ];
        for (wire, update) in updates {
            assert_eq!(decode_exact_as(wire), Ok(update));
        }
    }

    /// A GP-history row is `{time_t, name, amount, reason}` — the timestamp
    /// first, which is what the `_localtime32_s` call settles.
    #[test]
    fn a_gp_history_row_leads_with_the_timestamp_and_ends_with_the_reason() {
        let msg = GuildGpHistoryResponse {
            result: 1,
            entries: vec![GuildGpHistoryEntry {
                timestamp: 0x5F00_0000,
                member_name: "Kong".into(),
                gp: 1500,
                reason: 3,
            }],
            error_code: None,
        };
        let wire: Bytes = msg.clone().into();
        // 1 result + 1 count + (4 + 2 + 4 + 4 + 1)
        assert_eq!(wire.len(), 2 + 15);
        assert_eq!(&wire[2..6], &0x5F00_0000u32.to_le_bytes());
        assert_eq!(*wire.last().unwrap(), 3);
        assert_eq!(GuildGpHistoryResponse::try_from(wire).unwrap(), msg);
    }

    /// The client stops reading the rows when its history window is absent —
    /// a client quirk, not an optional wire field. A body that says `count` and
    /// then ends is therefore a short read, not a valid empty log.
    #[test]
    fn a_history_body_that_ends_after_the_count_is_an_error_not_an_empty_log() {
        assert!(GuildGpHistoryResponse::try_from(Bytes::from_static(&[0x01, 0x02])).is_err());
    }
}
