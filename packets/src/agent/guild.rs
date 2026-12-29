//! Guild wire opcodes: the chunked guild-record transfer (0x34B3 / 0x3101 /
//! 0x34B4), the create-guild echo (0xB0F0), the notice edit request (0x70F9),
//! what others see of a member (0x30FF) and what changes in a guild (0x38F5).
//!
//! The record, 0x30FF and one kind of 0x38F5 are captured: five logins of the
//! one member of a guild (`0x3101.log`, 2026-08-25 and 2026-09-01)
//! `[V capture, peer vSRO]`. What the fields mean, and the other kinds, are
//! `[F OpenVSRO, 3fd41c714]`; the other layouts come from statically reading
//! the original client's parser and builder.
//!
//! The record arrives **chunked**: BEGIN, then one or more DATA bodies whose
//! payloads concatenate, then END, at which point the original parses the
//! assembled buffer in one go. So [`GuildDataBody`] is a raw passthrough and
//! [`GuildData`] is the parsed shape — the same split the character-data blob
//! uses ([`CharacterDataBody`](crate::agent::ingame::CharacterDataBody)),
//! except that guild records need no itemdata resolver, so [`GuildData`] is a
//! plain derive and [`GuildData::parse`] is all the staging that is required.
//!
//! Guild storage (0x7250/0xB250), guild chat and unions
//! ([`crate::agent::guild_union`]) are not here.

use std::io::Read;

use crate::agent::guild_leadership::GuildElection;
use crate::agent::guild_union::{UnionGuild, UnionGuildChange, UnionLoss};
use crate::agent::guild_war::{GuildWar, GuildWarKill};
use crate::Message;
use byteorder::ReadBytesExt;
use bytes::{BufMut, Bytes, BytesMut};

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// `SRGuildMember.Permissions` — a `[Flags] uint`, so it is a newtype rather
/// than a derived enum: real servers can set bits this list does not name, and
/// an unknown discriminator would otherwise fail the whole packet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GuildPermissions(pub u32);

impl GuildPermissions {
    pub const JOIN: u32 = 0x0000_0001;
    pub const KICK: u32 = 0x0000_0002;
    pub const UNION_CHAT: u32 = 0x0000_0004;
    pub const STORAGE: u32 = 0x0000_0008;
    pub const NOTICE: u32 = 0x0000_0010;
    /// Everything a non-master can hold.
    pub const ALL: u32 = 0x0000_001F;
    /// The guild master's sentinel — every bit set, not just [`Self::ALL`].
    pub const MASTER: u32 = 0xFFFF_FFFF;

    pub fn can_invite(&self) -> bool {
        self.0 & Self::JOIN != 0
    }

    pub fn can_kick(&self) -> bool {
        self.0 & Self::KICK != 0
    }

    pub fn can_union_chat(&self) -> bool {
        self.0 & Self::UNION_CHAT != 0
    }

    pub fn can_use_storage(&self) -> bool {
        self.0 & Self::STORAGE != 0
    }

    pub fn can_edit_notice(&self) -> bool {
        self.0 & Self::NOTICE != 0
    }

    /// The master sentinel, distinct from merely holding every named right.
    pub fn is_master_sentinel(&self) -> bool {
        self.0 == Self::MASTER
    }
}

/// One roster entry inside the assembled guild record.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildMember {
    /// The character's id in the server's database, not its unique id.
    pub member_id: u32,
    pub name: String,
    /// [`GUILD_CLASS_MASTER`] or [`GUILD_CLASS_MEMBER`].
    pub class: u8,
    pub level: u8,
    /// How many of the guild's points the member gave.
    pub guild_points: u32,
    /// See [`GuildPermissions`].
    pub permissions: u32,
    pub contribution: u32,
    pub war_kills: u32,
    pub war_deaths: u32,
    /// The name the master gave the member, shown above its head.
    pub nickname: String,
    pub model_id: u32,
    /// The member's part in a siege, a bit each: 1 the commander, which the
    /// master is.
    pub fortress_position: u8,
    pub is_offline: bool,
}

/// [`GuildMember::class`] of the one master a guild has. The original's client
/// also knows 5, a staff its servers never give.
pub const GUILD_CLASS_MASTER: u8 = 0;
/// [`GuildMember::class`] of everybody else.
pub const GUILD_CLASS_MEMBER: u8 = 10;

impl GuildMember {
    pub fn is_master(&self) -> bool {
        self.class == GUILD_CLASS_MASTER
    }

    pub fn permissions(&self) -> GuildPermissions {
        GuildPermissions(self.permissions)
    }
}

/// The most members a guild has: 50 at level 5 `[F OpenVSRO, e404152d5]`.
pub const GUILD_MAX_MEMBERS: usize = 50;

/// The assembled guild record — the concatenation of every [`GuildDataBody`]
/// between BEGIN and END, and also the tail of a successful [`GuildCreatedData`].
///
/// Not a wire type of its own: nothing carries this as a single packet body,
/// which is why it is parsed via [`Self::parse`] rather than registered.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildData {
    pub guild_id: u32,
    pub name: String,
    pub level: u8,
    pub guild_points: u32,
    /// The title of the guild's notice.
    pub notice: String,
    /// The text of the guild's notice.
    pub message: String,
    /// Which picture is the guild's crest, 0 for none.
    pub crest: u32,
    pub mercenary_attr: u8,
    pub member_count: u8,
    /// At most [`GUILD_MAX_MEMBERS`] in the original.
    #[sro_packet(list_type = "by-size-field", size_field = "member_count")]
    #[sro_packet(max = none, reason = "s2c: another server may allow more")]
    pub members: Vec<GuildMember>,
    /// The election of a new master, while one runs.
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub elections: Vec<GuildElection>,
}

impl GuildData {
    /// Parse an assembled record. The original reads exactly to the end of the
    /// list behind the members, so a well-formed buffer leaves no tail.
    pub fn parse(assembled: Bytes) -> Result<Self, SerializationError> {
        Self::try_from(assembled)
    }
}

/// 0x34B3 — server → client: the guild record starts. Marker, empty body.
///
/// The original reads no bytes here. Whether a length or id prefix exists is
/// [U] — resolving capture `packet_dump/0x34B3.log`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildDataBegin;

/// 0x3101 — server → client: one chunk of the guild record.
///
/// Carried unparsed: a single chunk is not a complete record, so decoding it as
/// [`GuildData`] would fail on every packet but the last. Accumulate the bodies
/// between BEGIN and END, then call [`GuildData::parse`].
#[derive(Message, Clone, Debug, PartialEq)]
pub struct GuildDataBody {
    pub data: Bytes,
}

impl TryFrom<Bytes> for GuildDataBody {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        Ok(GuildDataBody { data: value })
    }
}

impl From<GuildDataBody> for Bytes {
    fn from(p: GuildDataBody) -> Self {
        p.data
    }
}

/// 0x34B4 — server → client: the guild record is complete. Marker, empty body.
///
/// Same [U] as [`GuildDataBegin`] — the original reads no bytes and takes no
/// packet argument; it only closes the accumulator.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildDataEnd;

/// 0x30FF — server → client: the guild of the player `entity_id`, for all who
/// see it. The opposite is [`EntityGuildRemove`]. With an empty name the
/// original's client reads nothing behind it `[V original handler]`; a server
/// sends it only for a member.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct EntityGuild {
    pub entity_id: u32,
    pub guild_id: u32,
    pub name: String,
    /// See [`GuildMember::nickname`].
    pub nickname: String,
    /// See [`GuildData::crest`].
    pub crest: u32,
    /// 0 without a union, and so is its crest.
    pub union_id: u32,
    pub union_crest: u32,
    /// See [`GuildMember::fortress_position`].
    pub fortress_position: u8,
    /// 1 where the guild fights no other, 0 where it does. A player's spawn
    /// record has it before the fortress position.
    pub at_peace: u8,
}

/// 0x38F5 — server → client: something changed in the player's guild. All
/// members in the game hear it.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum GuildUpdate {
    /// The guild is no more.
    #[sro_packet(value = 1)]
    Disbanded,
    /// The new member does not hear this: it gets the whole record.
    #[sro_packet(value = 2)]
    Joined { member: GuildMember },
    /// Who goes hears it too. See [`GUILD_LEFT`] and [`GUILD_EXPELLED`].
    #[sro_packet(value = 3)]
    Left { member_id: u32, reason: u8 },
    #[sro_packet(value = 5)]
    Guild { change: GuildChange },
    #[sro_packet(value = 6)]
    Member {
        member_id: u32,
        change: GuildMemberChange,
    },
    /// Another guild came into the union. The new one gets the whole union
    /// (0x3102) instead.
    #[sro_packet(value = 13)]
    UnionJoined { guild: UnionGuild },
    /// Another guild of the union is not what it was.
    #[sro_packet(value = 14)]
    UnionChanged { change: UnionGuildChange },
    /// The guild that goes hears it too.
    #[sro_packet(value = 18)]
    UnionLost { loss: UnionLoss },
    /// The master set the rights of these members.
    #[sro_packet(value = 20)]
    Permissions {
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        changes: Vec<GuildPermissionChange>,
    },
    /// The master hears it of the rights it set, and all of a new master and
    /// the old one.
    #[sro_packet(value = 22)]
    Members { changes: GuildMembersChange },
    /// The guild is at war with one more.
    #[sro_packet(value = 25)]
    WarBegan { war: GuildWar },
    /// The guild gives the war up: a minute from now the other one wins it.
    #[sro_packet(value = 26)]
    WarGivenUp { war_id: u32 },
    /// The other guild gives the war up.
    #[sro_packet(value = 27)]
    WarYielded { war_id: u32 },
    /// Both guilds hear it.
    #[sro_packet(value = 28)]
    WarOver { war_id: u32, winner: u32 },
    #[sro_packet(value = 29)]
    WarKill { kill: GuildWarKill },
    /// How long the war still lasts, once a minute.
    #[sro_packet(value = 31)]
    WarTime { war_id: u32, seconds_left: u32 },
    /// Every other kind.
    #[sro_packet(other)]
    Other { kind: u8 },
}

/// The member went by itself ([`GuildUpdate::Left`]).
pub const GUILD_LEFT: u8 = 1;
/// The member was thrown out ([`GuildUpdate::Left`]).
pub const GUILD_EXPELLED: u8 = 2;

/// The fields of the guild that `mask` names, with their new values.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq)]
pub struct GuildChange {
    pub mask: u8,
    #[sro_packet(when = "mask & 0x01 != 0")]
    pub guild_id: Option<u32>,
    #[sro_packet(when = "mask & 0x02 != 0")]
    pub name: Option<String>,
    #[sro_packet(when = "mask & 0x04 != 0")]
    pub level: Option<u8>,
    #[sro_packet(when = "mask & 0x08 != 0")]
    pub guild_points: Option<u32>,
    /// The notice's title and text have one bit.
    #[sro_packet(when = "mask & 0x10 != 0")]
    pub notice: Option<String>,
    #[sro_packet(when = "mask & 0x10 != 0")]
    pub message: Option<String>,
    #[sro_packet(when = "mask & 0x20 != 0")]
    pub crest: Option<u32>,
    #[sro_packet(when = "mask & 0x40 != 0")]
    pub mercenary_attr: Option<u8>,
}

impl GuildChange {
    pub fn points(guild_points: u32) -> Self {
        Self {
            mask: 0x08,
            guild_points: Some(guild_points),
            ..Self::default()
        }
    }

    /// The guild has another level, and has paid points for it.
    pub fn level(level: u8, guild_points: u32) -> Self {
        Self {
            mask: 0x0C,
            level: Some(level),
            guild_points: Some(guild_points),
            ..Self::default()
        }
    }

    /// Its mercenaries have these abilities now ([`crate::agent::guild_mercenary`]), and it has
    /// paid points for them.
    pub fn mercenaries(abilities: u8, guild_points: u32) -> Self {
        Self {
            mask: 0x48,
            guild_points: Some(guild_points),
            mercenary_attr: Some(abilities),
            ..Self::default()
        }
    }

    pub fn notice(title: String, message: String) -> Self {
        Self {
            mask: 0x10,
            notice: Some(title),
            message: Some(message),
            ..Self::default()
        }
    }
}

/// The fields of a [`GuildMember`] that `mask` names, with their new values.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq)]
pub struct GuildMemberChange {
    pub mask: u8,
    #[sro_packet(when = "mask & 0x01 != 0")]
    pub level: Option<u8>,
    #[sro_packet(when = "mask & 0x02 != 0")]
    pub is_offline: Option<bool>,
    #[sro_packet(when = "mask & 0x04 != 0")]
    pub class: Option<u8>,
    #[sro_packet(when = "mask & 0x08 != 0")]
    pub guild_points: Option<u32>,
    #[sro_packet(when = "mask & 0x10 != 0")]
    pub permissions: Option<u32>,
    #[sro_packet(when = "mask & 0x20 != 0")]
    pub name: Option<String>,
    #[sro_packet(when = "mask & 0x40 != 0")]
    pub fortress_position: Option<u8>,
}

impl GuildMemberChange {
    pub fn level(level: u8) -> Self {
        Self {
            mask: 0x01,
            level: Some(level),
            ..Self::default()
        }
    }

    pub fn offline(is_offline: bool) -> Self {
        Self {
            mask: 0x02,
            is_offline: Some(is_offline),
            ..Self::default()
        }
    }

    pub fn points(guild_points: u32) -> Self {
        Self {
            mask: 0x08,
            guild_points: Some(guild_points),
            ..Self::default()
        }
    }

    pub fn permissions(permissions: u32) -> Self {
        Self {
            mask: 0x10,
            permissions: Some(permissions),
            ..Self::default()
        }
    }

    /// [`GuildMember::fortress_position`].
    pub fn post(fortress_position: u8) -> Self {
        Self {
            mask: 0x40,
            fortress_position: Some(fortress_position),
            ..Self::default()
        }
    }

    /// All that makes `member` the master or not.
    pub fn role(member: &GuildMember) -> Self {
        Self {
            mask: 0x54,
            class: Some(member.class),
            permissions: Some(member.permissions),
            fortress_position: Some(member.fortress_position),
            ..Self::default()
        }
    }
}

/// The same fields of several members, each with its id. The wire has the mask
/// once, before the first of them.
#[derive(Clone, Debug, PartialEq)]
pub struct GuildMembersChange(pub Vec<(u32, GuildMemberChange)>);

impl Deserialize for GuildMembersChange {
    fn read_from<T: Read + ReadBytesExt>(reader: &mut T) -> Result<Self, SerializationError> {
        let count = reader.read_u8()?;
        let mask = [reader.read_u8()?];
        let mut members = Vec::new();
        for _ in 0..count {
            let member_id = u32::read_from(reader)?;
            let mut fields = (&mask[..]).chain(&mut *reader);
            members.push((member_id, GuildMemberChange::read_from(&mut fields)?));
        }
        Ok(Self(members))
    }
}

impl Serialize for GuildMembersChange {
    fn serialize_to(&self, buf: &mut BytesMut) {
        let mask = self.0.first().map_or(0, |(_, change)| change.mask);
        buf.put_slice(&[self.0.len() as u8, mask]);
        for (member_id, change) in &self.0 {
            debug_assert_eq!(change.mask, mask, "one mask for all members");
            member_id.serialize_to(buf);
            let mut fields = BytesMut::new();
            change.serialize_to(&mut fields);
            buf.put_slice(&fields[1..]);
        }
    }
}

impl ByteSize for GuildMembersChange {
    fn byte_size(&self) -> usize {
        // An id has four bytes, and the mask counts once.
        let members = self.0.iter().map(|(_, change)| 3 + change.byte_size());
        2 + members.sum::<usize>()
    }
}

/// 0xB0F0 — server → client: the answer to creating a guild. On result 1 it
/// carries the same record as the chunked transfer, inline; on result 2 a
/// `u16` error code `[V original handler]`, which vSRO sent as `02 0300`
/// `[V capture, peer vSRO]`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildCreatedData {
    pub result: u8,
    #[sro_packet(when = "result == 1")]
    pub data: Option<GuildData>,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
    /// Only after [`GUILD_SECESSION_PENALTY`]: the seconds until the character
    /// may found or join a guild again `[F OpenVSRO, 3fd41c714]`. The original
    /// shows them in `UIIT_MSG_GUILD_SECESSION_PENALTY`.
    #[sro_packet(when = "error_code == Some(GUILD_SECESSION_PENALTY)")]
    pub penalty_time: Option<u32>,
}

/// 0xB0F8 — server → client: nothing came of the question into a guild, for the
/// character asked. The one that asked has [`GuildInviteAck`]. A server sends
/// only refusals: to who joined the record comes in 0x3101
/// `[F OpenVSRO, 3fd41c714]`, though the original's client also reads one here.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildJoinAck {
    pub result: u8,
    #[sro_packet(when = "result == 1")]
    pub data: Option<GuildData>,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

/// The [`GuildCreatedData`] refusal that carries a `u32` more, the secession
/// penalty's time `[V original handler]`.
pub const GUILD_SECESSION_PENALTY: u16 = 0x4C3C;

/// 0x70F9 — client → server: edit the guild notice.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildNoticeEditRequest {
    pub title: String,
    pub message: String,
}

/// The guild command acks share **one body form**, a `result:u8` and then a
/// `u16` error code, but not one condition for the code: most read it only
/// after result 2; invite, kick and notice edit read it after any result but
/// 1 `[V original handler]`. So each ack names its condition, and one
/// generated form keeps the shared shape visible instead of copying a struct
/// fifteen times.
///
/// Each ack still gets its own type, because the opcode table in
/// [`crate::Packet`] maps one opcode to one type.
macro_rules! guild_op_ack {
    ($(#[$meta:meta])* $name:ident when $code_when:tt) => {
        $(#[$meta])*
        ///
        #[doc = concat!("Body: `result:u8`, then a `u16` error code when `", $code_when, "`.")]
        #[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
        pub struct $name {
            pub result: u8,
            #[sro_packet(when = $code_when)]
            pub error_code: Option<u16>,
        }

        impl $name {
            /// The answer that tells `outcome`: 1, or 2 and the code.
            pub fn of(outcome: Result<(), u16>) -> Self {
                Self {
                    result: if outcome.is_ok() { 1 } else { 2 },
                    error_code: outcome.err(),
                }
            }

            /// `result == 1`, the original's only success.
            pub fn is_success(&self) -> bool {
                self.result == 1
            }
        }
    };
}

/// Re-exported for the union family, whose acks live in the same handler
/// cluster ([`crate::agent::guild_union`]).
pub(crate) use guild_op_ack;

guild_op_ack! {
    /// 0xB0F1 — ack for the guild **disband** request (C→S `0x70F1`).
    ///
    /// Which of 0xB0F1/0xB0F2 is disband and which is leave is not stated by
    /// either handler — both refresh the same guild window. Two independent
    /// sources decide it the same way: the C→S catalog pairs `0x70F1` with
    /// disband and `0x70F2` with leave/secede, and the server function that
    /// emits the *kick* ack `0xB0F4` emits `0xB0F2` on its other branch
    /// (kick vs leave) — so `0xB0F2` is the
    /// member-side verb and `0xB0F1` is the one left over. Naming is [U],
    /// the layout is [V original handler].
    GuildDisbandAck when "result == 2"
}

guild_op_ack! {
    /// 0xB0F2 — ack for the guild **leave/secede** request (C→S `0x70F2`).
    /// See [`GuildDisbandAck`] for why this one is leave rather than disband.
    GuildLeaveAck when "result == 2"
}

guild_op_ack! {
    /// 0xB0F3 — ack for the guild **invite** (C→S `0x70F3`
    /// [`crate::agent::ingame::GuildInviteRequest`]).
    ///
    /// The success arm is deliberately inert in the original: the inviter
    /// learns nothing here, the invitee gets the `0x3080` petition popup. The
    /// error arm additionally clears the client's "invitation pending" flag.
    GuildInviteAck when "result != 1"
}

guild_op_ack! {
    /// 0xB0F4 — ack for **kicking** a member (C→S `0x70F4`); SilkroadDoc calls
    /// it `AGENT_GUILD_KICK`.
    ///
    /// The success arm does nothing: the roster change arrives out of band via
    /// `0x3100`/`0x38F5`. The original server's writer emits the single
    /// byte `01`.
    GuildKickAck when "result != 1"
}

guild_op_ack! {
    /// 0xB0F9 — ack for the notice edit ([`GuildNoticeEditRequest`], C→S
    /// `0x70F9`).
    ///
    /// On success the original shows `UIIT_MSG_GUILD_COMMON_KNOW_REMIND_UPDATE`
    /// and reads nothing further; the original server's writer
    /// agrees byte-for-byte.
    GuildNoticeEditAck when "result != 1"
}

guild_op_ack! {
    /// 0xB0FA — ack for raising the guild's level ([`GuildPromoteRequest`],
    /// C→S `0x70FA`); SilkroadDoc calls it `AGENT_GUILD_PROMOTE`.
    ///
    /// Success refreshes the guild panel and carries no payload. vSRO refused
    /// it without a talk to the guild's NPC as `02 0300`
    /// `[V capture, peer vSRO]`.
    GuildPromoteAck when "result == 2"
}

guild_op_ack! {
    /// 0xB104 — ack for a member **permission update** (C→S `0x7104`);
    /// SilkroadDoc calls it `AGENT_GUILD_UPDATE_PERMISSION`.
    ///
    /// Success is empty: the new rights came just before it, in a 0x38F5
    /// `[V capture, peer vSRO]`, and the next guild record holds them
    /// ([`GuildMember::permissions`]). The original server's writer agrees.
    GuildPermissionUpdateAck when "result == 2"
}

/// 0xB258 — ack for a gift of points to the guild ([`GuildDonateRequest`], C→S
/// `0x7258`) `[F OpenVSRO, 3fd41c714]`.
///
/// The one member of the cluster whose success arm is not empty: it carries the
/// points that were given, not the sum of them, which the original formats into
/// `UIIT_MSG_GUILD_GP_SUBSCRIPION_RESULT` (the misspelling is the original's).
/// 5 bytes on success, 3 on failure.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildDonateAck {
    pub result: u8,
    #[sro_packet(when = "result == 1")]
    pub donated_gp: Option<u32>,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

impl GuildDonateAck {
    /// The answer that tells `outcome`: 1 and the points, or 2 and the code.
    pub fn of(outcome: Result<u32, u16>) -> Self {
        Self {
            result: if outcome.is_ok() { 1 } else { 2 },
            donated_gp: outcome.ok(),
            error_code: outcome.err(),
        }
    }

    pub fn is_success(&self) -> bool {
        self.result == 1
    }
}

/// 0x3100 — server → client: this entity is no longer in a guild.
///
/// A bare entity id. The client drops the guild association on the spawned
/// object; the server emits one of these per member while disbanding a guild
/// (the original server writes exactly one `u32` per member, and the
/// original client's handler reads exactly one).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct EntityGuildRemove {
    pub entity_id: u32,
}

/// 0x70F0 — client → server: create a guild.
///
/// The original's builder writes one `b4` then an ASCII string
/// (`docs/re/net/outbound/guild-union.md`). The leading `u32` is the guild
/// NPC's unique id: a vSRO server refused the request without a talk to that
/// NPC and took it with one (`gf_admin5/c2s/0x70F0.log`, 2026-08-24)
/// `[V capture, peer vSRO]`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildCreateRequest {
    pub npc_unique_id: u32,
    pub name: String,
}

/// 0x70F1 — client → server: disband the guild.
/// Body `b4` `[V original builder]`.
///
/// See [`GuildDisbandAck`] for why this opcode is disband and 0x70F2 is leave.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildDisbandRequest {
    /// The guild NPC the client talks to `[F OpenVSRO, 3fd41c714]`.
    pub npc_unique_id: u32,
}

/// 0x70F2 — client → server: leave/secede from the guild.
/// Body `b4` `[V original builder]`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildLeaveRequest {
    /// The NPC the client talks to, as in [`GuildDisbandRequest`].
    pub npc_unique_id: u32,
}

/// 0x70F4 — client → server: kick a member, addressed **by name**, not by id.
/// Body `strA` `[V original builder]`.
///
/// The name-addressed form is the notable part: every other membership op in
/// the family carries a `u32`, so a consumer must pass the roster row's name
/// ([`GuildMember::name`]) rather than its `member_id`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildKickRequest {
    pub member_name: String,
}

/// 0x70FA — client → server: raise the guild by a level, up to 5, for the
/// master's gold and the guild's points `[F OpenVSRO, 3fd41c714]`.
/// Body `b4` `[V original builder]`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildPromoteRequest {
    /// The NPC the client talks to, as in [`GuildDisbandRequest`].
    pub npc_unique_id: u32,
}

/// 0x7258 — client → server: a member gives the guild this many of its skill
/// points, and each is a guild point `[F OpenVSRO, 3fd41c714]`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildDonateRequest {
    pub amount: u32,
}

/// 0x7104 — client → server: the guild master sets the rights of members. Its
/// ack is [`GuildPermissionUpdateAck`].
///
/// Six captured requests name one member each, and a vSRO server took all six
/// `[V capture, peer vSRO]`. That a request can name several is
/// `[F OpenVSRO, e404152d5]`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildPermissionUpdateRequest {
    #[sro_packet(max = GUILD_MAX_MEMBERS)]
    pub changes: Vec<GuildPermissionChange>,
}

/// One member's new rights in a [`GuildPermissionUpdateRequest`].
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildPermissionChange {
    /// [`GuildMember::member_id`].
    pub member_id: u32,
    /// All rights the member has from now on, not only the changed ones; see
    /// [`GuildPermissions`].
    pub permissions: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::BytesMut;

    fn ascii(s: &str) -> Vec<u8> {
        let mut out = (s.len() as u16).to_le_bytes().to_vec();
        out.extend(s.as_bytes());
        out
    }

    fn guild_record(members: &[(&str, u32)]) -> Vec<u8> {
        let mut out = 0x2A_u32.to_le_bytes().to_vec(); // guild_id
        out.extend(ascii("Wanderers"));
        out.push(5); // level
        out.extend(1234u32.to_le_bytes()); // guild_points
        out.extend(ascii("notice text"));
        out.extend(ascii("motd"));
        out.extend(0u32.to_le_bytes()); // crest
        out.push(0); // mercenary_attr
        out.push(members.len() as u8);
        for (name, perms) in members {
            out.extend(0x1234u32.to_le_bytes()); // member_id
            out.extend(ascii(name));
            out.push(0); // class
            out.push(40); // level
            out.extend(99u32.to_le_bytes()); // guild_points
            out.extend(perms.to_le_bytes());
            out.extend([0u8; 12]); // contribution, war_kills, war_deaths
            out.extend(ascii("nick"));
            out.extend(1907u32.to_le_bytes()); // model_id
            out.push(u8::from(*perms == GuildPermissions::MASTER));
            out.push(0); // is_offline
        }
        out.push(0); // elections: none
        out
    }

    /// The assembled record round-trips, the roster is sized by the header
    /// count rather than read to EOF, and the list behind the members is read
    /// too: vSRO's creation answer ends in its count byte, which was left
    /// unread (`packet_dump/gf_admin5/0xb0f0.log`, 2026-08-24).
    #[test]
    fn an_assembled_guild_record_round_trips() {
        let wire = Bytes::from(guild_record(&[
            ("Master", GuildPermissions::MASTER),
            ("Grunt", GuildPermissions::JOIN | GuildPermissions::STORAGE),
        ]));

        let decoded = GuildData::parse(wire.clone()).unwrap();

        assert_eq!(decoded.guild_id, 0x2A);
        assert_eq!(decoded.name, "Wanderers");
        assert_eq!(decoded.notice, "notice text");
        assert_eq!(decoded.members.len(), 2);
        assert_eq!(decoded.members[1].nickname, "nick");
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);

        let mut wire = guild_record(&[("Solo", GuildPermissions::ALL)]);
        *wire.last_mut().unwrap() = 1;
        wire.extend([7, 0, 0, 0, 2, 9, 0, 0, 0]);
        let decoded = GuildData::parse(Bytes::from(wire.clone())).unwrap();
        assert_eq!(decoded.elections.len(), 1);
        assert_eq!(&Bytes::from(decoded)[..], &wire[..]);

        let created: Vec<u8> = "010100000008004f70656e526f616405000000000000000000000000000105000000040044657669004400000000ffffffff00000000000000000000000000008b070000010100"
            .as_bytes()
            .chunks(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect();
        assert_eq!(
            crate::judge::judge(0xB0F0, &created),
            crate::judge::Verdict::Exact
        );
    }

    /// `permissions` is a bitfield, so the master sentinel is every bit set —
    /// not merely holding each named right — and a member can hold an
    /// arbitrary subset.
    #[test]
    fn permissions_decode_as_flags_not_an_enum() {
        let wire = Bytes::from(guild_record(&[
            ("Master", GuildPermissions::MASTER),
            ("Grunt", GuildPermissions::JOIN | GuildPermissions::STORAGE),
        ]));
        let decoded = GuildData::parse(wire).unwrap();

        let master = decoded.members[0].permissions();
        assert!(master.is_master_sentinel());
        assert!(master.can_kick() && master.can_edit_notice());

        let grunt = decoded.members[1].permissions();
        assert!(grunt.can_invite() && grunt.can_use_storage());
        assert!(!grunt.can_kick() && !grunt.can_edit_notice());
        assert!(!grunt.is_master_sentinel());

        // an unnamed bit must not fail decoding
        assert!(!GuildPermissions(0x8000_0000).can_invite());
    }

    /// A chunk is deliberately *not* a record: 0x3101 carries its payload raw
    /// so a partial buffer cannot fail the packet, and the pieces concatenate.
    #[test]
    fn chunks_pass_through_raw_and_concatenate_into_a_record() {
        let full = guild_record(&[("Solo", GuildPermissions::ALL)]);
        let (head, rest) = full.split_at(10);

        let a = GuildDataBody::try_from(Bytes::copy_from_slice(head)).unwrap();
        let b = GuildDataBody::try_from(Bytes::copy_from_slice(rest)).unwrap();

        // neither half is a record on its own
        assert!(GuildData::parse(a.data.clone()).is_err());

        let mut assembled = BytesMut::new();
        assembled.extend_from_slice(&a.data);
        assembled.extend_from_slice(&b.data);
        let decoded = GuildData::parse(assembled.freeze()).unwrap();
        assert_eq!(decoded.members[0].name, "Solo");
    }

    /// 0xB0F0 carries the same record inline on result 1, and on result 2 a
    /// code — vSRO's `02 0300` (packet_dump/gf_admin5, 2026-08-24), which a
    /// `success: bool` left unread — with a `u32` more behind 0x4C3C only.
    #[test]
    fn the_create_response_carries_the_record_or_a_code() {
        let refused = Bytes::from_static(&[0x02, 0x03, 0x00]);
        let decoded = GuildCreatedData::try_from(refused.clone()).unwrap();
        assert_eq!((decoded.error_code, decoded.penalty_time), (Some(3), None));
        assert_eq!(Bytes::from(decoded), refused);

        let penalty = Bytes::from_static(&[0x02, 0x3C, 0x4C, 0x10, 0x0E, 0x00, 0x00]);
        let decoded = GuildCreatedData::try_from(penalty.clone()).unwrap();
        assert_eq!(decoded.penalty_time, Some(3600));
        assert_eq!(Bytes::from(decoded), penalty);

        let mut body = vec![1u8];
        body.extend(guild_record(&[("Founder", GuildPermissions::MASTER)]));
        let wire = Bytes::from(body);
        let decoded = GuildCreatedData::try_from(wire.clone()).unwrap();
        assert_eq!(decoded.data.as_ref().unwrap().name, "Wanderers");
        assert_eq!(Bytes::from(decoded), wire);
    }

    /// Every byte of `wire` is read as `update`, which writes it again.
    #[track_caller]
    fn check_update(wire: &[u8], update: GuildUpdate) {
        assert_eq!(crate::judge::decode_exact_as(wire), Ok(update));
    }

    /// Witness: captures of our own client in the guild of a vSRO server
    /// (`gf_guild/0x38f5.log`, 2026-08-24). Member 5, the master, comes into the
    /// game, gives itself every right, which it hears as the member, as the
    /// master and with all, and writes a notice.
    #[test]
    fn the_captured_guild_updates_name_what_changed() {
        let member = |change| GuildUpdate::Member {
            member_id: 5,
            change,
        };
        check_update(
            &[6, 5, 0, 0, 0, 0x02, 0],
            member(GuildMemberChange {
                mask: 0x02,
                is_offline: Some(false),
                ..Default::default()
            }),
        );
        check_update(
            &[6, 5, 0, 0, 0, 0x10, 0x1F, 0, 0, 0],
            member(GuildMemberChange::permissions(GuildPermissions::ALL)),
        );
        let granted = GuildMemberChange::permissions(GuildPermissions::ALL);
        check_update(
            &[22, 1, 0x10, 5, 0, 0, 0, 0x1F, 0, 0, 0],
            GuildUpdate::Members {
                changes: GuildMembersChange(vec![(5, granted)]),
            },
        );
        let changes = vec![GuildPermissionChange {
            member_id: 5,
            permissions: GuildPermissions::ALL,
        }];
        check_update(
            &[20, 1, 5, 0, 0, 0, 0x1F, 0, 0, 0],
            GuildUpdate::Permissions { changes },
        );
        let notice = [&[5, 0x10][..], &ascii("OpenRoad"), &ascii("Founded")].concat();
        let change = GuildChange::notice("OpenRoad".to_owned(), "Founded".to_owned());
        check_update(&notice, GuildUpdate::Guild { change });
    }

    /// No capture has it: the new master first, then the old one, each with its
    /// class, its rights and its part in a siege.
    #[test]
    fn a_new_master_and_the_old_one_share_a_mask() {
        let role = |class, permissions, fortress_position| GuildMemberChange {
            mask: 0x54,
            class: Some(class),
            permissions: Some(permissions),
            fortress_position: Some(fortress_position),
            ..Default::default()
        };
        let new = (2, role(GUILD_CLASS_MASTER, GuildPermissions::MASTER, 1));
        let old = (1, role(GUILD_CLASS_MEMBER, 0, 0));
        let mut wire = vec![22, 2, 0x54];
        wire.extend([2, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 1]);
        wire.extend([1, 0, 0, 0, 10, 0, 0, 0, 0, 0]);
        let changes = GuildMembersChange(vec![new, old]);
        check_update(&wire, GuildUpdate::Members { changes });
    }

    /// No capture has these three.
    #[test]
    fn who_comes_and_goes_is_named_by_its_id() {
        let record = guild_record(&[("Grunt", GuildPermissions::JOIN)]);
        let member = GuildData::parse(record.into()).unwrap().members.remove(0);
        let joined = [&[2][..], &Bytes::from(member.clone())].concat();
        check_update(&joined, GuildUpdate::Joined { member });
        let left = GuildUpdate::Left {
            member_id: 0x1234,
            reason: GUILD_EXPELLED,
        };
        check_update(&[3, 0x34, 0x12, 0, 0, 2], left);
        check_update(&[1], GuildUpdate::Disbanded);
    }

    /// Witness: capture of our own client, the master of a guild without a
    /// union (`0x30FF.log`, 2026-08-25).
    #[test]
    fn the_captured_guild_of_a_player_is_read_to_the_end() {
        let name = ascii("OpenRoad");
        let ids = [0x67, 0xF1, 0x02, 0x00, 1, 0, 0, 0];
        let wire = [&ids[..], &name, &[0; 14], &[1, 1]].concat();
        let guild = EntityGuild {
            entity_id: 0x2F167,
            guild_id: 1,
            name: "OpenRoad".to_owned(),
            nickname: String::new(),
            crest: 0,
            union_id: 0,
            union_crest: 0,
            fortress_position: 1,
            at_peace: 1,
        };
        assert_eq!(crate::judge::decode_exact_as(&wire), Ok(guild));
    }

    #[test]
    fn the_notice_edit_request_round_trips() {
        let mut body = ascii("Title");
        body.extend(ascii("Body text"));
        let wire = Bytes::from(body);

        let decoded = GuildNoticeEditRequest::try_from(wire.clone()).unwrap();

        assert_eq!(
            (decoded.title.as_str(), decoded.message.as_str()),
            ("Title", "Body text")
        );
        assert_eq!(Bytes::from(decoded), wire);
    }

    /// The 0xB0Fx cluster is one body form: 1 byte on success, `result` plus a
    /// `u16` code on refusal — and it round-trips in both arms.
    #[test]
    fn a_guild_op_ack_is_one_byte_on_success_and_three_on_refusal() {
        let ok = Bytes::from_static(&[0x01]);
        let decoded = GuildKickAck::try_from(ok.clone()).unwrap();
        assert!(decoded.is_success());
        assert_eq!(decoded.error_code, None);
        assert_eq!(Bytes::from(decoded), ok);

        let refused = Bytes::from_static(&[0x02, 0x33, 0x4C]);
        let decoded = GuildKickAck::try_from(refused.clone()).unwrap();
        assert!(!decoded.is_success());
        assert_eq!(decoded.error_code, Some(0x4C33));
        assert_eq!(Bytes::from(decoded), refused);
    }

    /// Every ack in the cluster reads the same two fields — the point of the
    /// shared form. Decoding the identical wire through each type must agree.
    #[test]
    fn every_ack_in_the_cluster_reads_the_same_two_fields() {
        let refused = Bytes::from_static(&[0x02, 0x0E, 0x1C]);

        macro_rules! same {
            ($($ty:ty),*) => {$({
                let d = <$ty>::try_from(refused.clone()).unwrap();
                assert_eq!((d.result, d.error_code), (0x02, Some(0x1C0E)));
                assert_eq!(Bytes::from(d), refused);
            })*};
        }

        same!(
            GuildDisbandAck,
            GuildLeaveAck,
            GuildInviteAck,
            GuildKickAck,
            GuildNoticeEditAck,
            GuildPromoteAck,
            GuildPermissionUpdateAck
        );
    }

    /// 0xB258 is the exception: its success arm carries the donated GP.
    #[test]
    fn the_donate_ack_carries_the_contributed_gp_only_on_success() {
        let mut body = vec![0x01u8];
        body.extend(500u32.to_le_bytes());
        let wire = Bytes::from(body);
        let decoded = GuildDonateAck::try_from(wire.clone()).unwrap();
        assert_eq!(decoded.donated_gp, Some(500));
        assert_eq!(decoded.error_code, None);
        assert_eq!(Bytes::from(decoded), wire);

        let refused = Bytes::from_static(&[0x02, 0x0E, 0x1C]);
        let decoded = GuildDonateAck::try_from(refused.clone()).unwrap();
        assert_eq!(decoded.donated_gp, None);
        assert_eq!(decoded.error_code, Some(0x1C0E));
        assert_eq!(Bytes::from(decoded), refused);
    }

    /// 0x3100 is a bare entity id — four bytes, nothing else.
    #[test]
    fn the_guild_removal_push_is_a_bare_entity_id() {
        let wire = Bytes::from_static(&[0x2A, 0x00, 0x00, 0x00]);
        let decoded = EntityGuildRemove::try_from(wire.clone()).unwrap();
        assert_eq!(decoded.entity_id, 0x2A);
        assert_eq!(Bytes::from(decoded), wire);
    }

    /// The two lifecycle requests are one `u32` each — the same window slot,
    /// so they must encode identically.
    #[test]
    fn the_lifecycle_requests_are_a_single_u32() {
        let wire = Bytes::from_static(&[0x2A, 0x00, 0x00, 0x00]);

        let disband = GuildDisbandRequest::try_from(wire.clone()).unwrap();
        assert_eq!(disband.npc_unique_id, 0x2A);
        assert_eq!(Bytes::from(disband), wire);

        let leave = GuildLeaveRequest::try_from(wire.clone()).unwrap();
        assert_eq!(leave.npc_unique_id, 0x2A);
        assert_eq!(Bytes::from(leave), wire);

        let promote = GuildPromoteRequest::try_from(wire.clone()).unwrap();
        assert_eq!(promote.npc_unique_id, 0x2A);
        assert_eq!(Bytes::from(promote), wire);
    }

    /// 0x70F0 leads with the NPC id and then the guild name.
    #[test]
    fn the_create_request_is_an_id_then_a_name() {
        let mut body = 0x1234u32.to_le_bytes().to_vec();
        body.extend(ascii("Wanderers"));
        let wire = Bytes::from(body);

        let decoded = GuildCreateRequest::try_from(wire.clone()).unwrap();
        assert_eq!(decoded.npc_unique_id, 0x1234);
        assert_eq!(decoded.name, "Wanderers");
        assert_eq!(Bytes::from(decoded), wire);
    }

    /// The kick is addressed by name — no id anywhere in the body.
    #[test]
    fn the_kick_request_addresses_the_member_by_name() {
        let wire = Bytes::from(ascii("Grunt"));
        let decoded = GuildKickRequest::try_from(wire.clone()).unwrap();
        assert_eq!(decoded.member_name, "Grunt");
        assert_eq!(Bytes::from(decoded), wire);
    }

    /// A result other than 1 and 2 ends most guild acks: their code follows
    /// result 2 only. Invite, kick, notice edit and the two of the storage read
    /// it after any result but 1. Each frame is exactly as long as the original
    /// reads it.
    #[test]
    fn each_ack_reads_its_code_under_its_own_condition() {
        use crate::judge::{judge, Verdict};
        for opcode in [
            0xB0F1, 0xB0F2, 0xB0FA, 0xB0FB, 0xB0FC, 0xB0FD, 0xB103, 0xB104, 0xB105, 0xB107, 0xB110,
            0xB112, 0xB114, 0xB258,
        ] {
            assert_eq!(judge(opcode, &[0x03]), Verdict::Exact, "{opcode:#06X}");
        }
        for opcode in [0xB0F3, 0xB0F4, 0xB0F9, 0xB251, 0xB252] {
            assert_eq!(
                judge(opcode, &[0x03, 0x0E, 0x1C]),
                Verdict::Exact,
                "{opcode:#06X}"
            );
        }
    }

    /// Member 5 gets every right a member can have. Witness: capture,
    /// 2026-08-24, our own client against a vSRO server. The server took it,
    /// and the next guild record held member 5 with these rights.
    #[test]
    fn a_permission_update_names_the_member_and_its_rights() {
        let wire = [1, 5, 0, 0, 0, 0x1F, 0, 0, 0];
        let Ok(crate::Packet::GuildPermissionUpdateRequest(request)) =
            crate::judge::decode_exact(0x7104, &wire)
        else {
            panic!("every byte of a captured body is read");
        };
        assert_eq!(
            request.changes,
            [GuildPermissionChange {
                member_id: 5,
                permissions: GuildPermissions::ALL,
            }]
        );
    }
}
