//! Guild unions (alliances): what the master of a guild asks for (0x70FB, 0x70FC
//! and 0x70FD) and the answers (0xB0FB, 0xB0FC and 0xB0FD), and the guilds of a
//! union, all at once (0x3102) or one that comes, changes or goes (kinds 13, 14
//! and 18 of [`GuildUpdate`](crate::agent::guild::GuildUpdate)).
//!
//! Idea: nobody founds a union. It begins with the first guild that is asked and
//! says yes, and the guild that asked is its master to the end. The answers have
//! the one body of [`crate::agent::guild`], and only a refusal of 0x70FB has one:
//! a yes shows in the union itself [F OpenVSRO, 3fd41c714].
//!
//! No capture has any of these.

use crate::Message;
use bytes::{Bytes, BytesMut};

use crate::agent::guild::guild_op_ack;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// 0x70FB — client → server: invite a guild into the union.
/// Body `b4` `[V original builder]`.
///
/// Target-addressed like the guild invite 0x70F3: the `u32` is the invited
/// guild master's spawned entity id, which is why the original only offers the
/// command on a selected player.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct UnionInviteRequest {
    pub target_unique_id: u32,
}

/// 0x70FD — client → server: expel a guild from the union.
/// Body `b4` `[V original builder]`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct UnionExpelRequest {
    /// The number of the guild, not the id of its master
    /// [F OpenVSRO, 3fd41c714].
    pub guild_id: u32,
}

/// 0x70FC — client → server: leave the union. **Empty body.**
///
/// The original's builder writes no field at all — the server infers the
/// sender's guild. An empty body is a real layout, not a missing one, which is
/// why it is modelled rather than skipped: it is the cheapest possible
/// round-trip anchor for this family.
#[derive(Message, Clone, Debug, Default, PartialEq, Eq)]
pub struct UnionLeaveRequest;

impl TryFrom<Bytes> for UnionLeaveRequest {
    type Error = SerializationError;
    fn try_from(_: Bytes) -> Result<Self, SerializationError> {
        Ok(UnionLeaveRequest)
    }
}

impl From<UnionLeaveRequest> for Bytes {
    fn from(_: UnionLeaveRequest) -> Self {
        BytesMut::new().freeze()
    }
}

guild_op_ack! {
    /// 0xB0FB — ack for [`UnionInviteRequest`].
    UnionInviteAck when "result == 2"
}

guild_op_ack! {
    /// 0xB0FC — ack for [`UnionLeaveRequest`] (the original server's writer
    /// emits the single byte `01`).
    UnionLeaveAck when "result == 2"
}

guild_op_ack! {
    /// 0xB0FD — ack for [`UnionExpelRequest`] (the original server's writer
    /// agrees).
    UnionExpelAck when "result == 2"
}

/// 0x3102 — server → client: the union of the player's guild, with that guild
/// among the others. It comes with a new union, to a guild that joins one, and
/// behind the guild record of every member that comes into the world
/// [F OpenVSRO, 3fd41c714].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct UnionData {
    pub union_id: u32,
    /// The revision of the union's emblem, 0 without one.
    pub crest: u32,
    /// The guild that the union began with.
    pub master_guild: u32,
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub guilds: Vec<UnionGuild>,
}

/// What a union knows of one of its guilds [F OpenVSRO, e404152d5].
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct UnionGuild {
    pub guild_id: u32,
    pub name: String,
    pub level: u8,
    pub master: String,
    /// The character model of the master.
    pub master_ref_id: u32,
    pub member_count: u8,
}

/// The fields of the [`UnionGuild`] `guild_id` that `mask` names, with their new
/// values. The mask comes first [F OpenVSRO, e404152d5].
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq)]
pub struct UnionGuildChange {
    pub mask: u8,
    pub guild_id: u32,
    #[sro_packet(when = "mask & 0x01 != 0")]
    pub name: Option<String>,
    #[sro_packet(when = "mask & 0x02 != 0")]
    pub level: Option<u8>,
    /// The master's name and model have one bit.
    #[sro_packet(when = "mask & 0x04 != 0")]
    pub master: Option<String>,
    #[sro_packet(when = "mask & 0x04 != 0")]
    pub master_ref_id: Option<u32>,
    #[sro_packet(when = "mask & 0x08 != 0")]
    pub member_count: Option<u8>,
}

impl UnionGuildChange {
    pub fn level(guild_id: u32, level: u8) -> Self {
        Self {
            mask: 0x02,
            guild_id,
            level: Some(level),
            ..Self::default()
        }
    }

    pub fn master(guild_id: u32, master: String, master_ref_id: u32) -> Self {
        Self {
            mask: 0x04,
            guild_id,
            master: Some(master),
            master_ref_id: Some(master_ref_id),
            ..Self::default()
        }
    }

    pub fn member_count(guild_id: u32, member_count: u8) -> Self {
        Self {
            mask: 0x08,
            guild_id,
            member_count: Some(member_count),
            ..Self::default()
        }
    }
}

/// How a union lost a guild, or all of them [F OpenVSRO, 3fd41c714].
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum UnionLoss {
    #[sro_packet(value = 1)]
    Left { guild_id: u32 },
    #[sro_packet(value = 2)]
    Expelled { guild_id: u32 },
    /// Its master guild went, or only one was left.
    #[sro_packet(value = 3)]
    Dissolved,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::guild::GuildUpdate;
    use crate::judge::decode_exact_as;

    /// The empty body is the point: it encodes to nothing and decodes from
    /// nothing, and a stray tail does not turn it into an error.
    #[test]
    fn the_union_leave_request_has_no_body() {
        let wire: Bytes = UnionLeaveRequest.into();
        assert!(wire.is_empty());
        assert_eq!(
            UnionLeaveRequest::try_from(wire).unwrap(),
            UnionLeaveRequest
        );
    }

    /// Invite and expel are one `u32` each, little-endian.
    #[test]
    fn invite_and_expel_are_a_single_u32() {
        let wire = Bytes::from_static(&[0x2A, 0x00, 0x00, 0x00]);

        let invite = UnionInviteRequest::try_from(wire.clone()).unwrap();
        assert_eq!(invite.target_unique_id, 0x2A);
        assert_eq!(Bytes::from(invite), wire);

        let expel = UnionExpelRequest::try_from(wire.clone()).unwrap();
        assert_eq!(expel.guild_id, 0x2A);
        assert_eq!(Bytes::from(expel), wire);
    }

    /// The three acks are the guild cluster's shared form, not a union-specific
    /// one — same success byte, same refusal shape.
    #[test]
    fn the_union_acks_are_the_shared_guild_ack_form() {
        let ok = Bytes::from_static(&[0x01]);
        assert!(UnionInviteAck::try_from(ok.clone()).unwrap().is_success());
        assert!(UnionLeaveAck::try_from(ok.clone()).unwrap().is_success());
        assert!(UnionExpelAck::try_from(ok).unwrap().is_success());

        let refused = Bytes::from_static(&[0x02, 0x0E, 0x1C]);
        let ack = UnionExpelAck::try_from(refused.clone()).unwrap();
        assert!(!ack.is_success());
        assert_eq!(ack.error_code, Some(0x1C0E));
        assert_eq!(Bytes::from(ack), refused);
    }

    /// The guild 7 "Wolves", level 2, with 3 members; its master is "Hero".
    const WOLVES: &[u8] = &[
        7, 0, 0, 0, 6, 0, b'W', b'o', b'l', b'v', b'e', b's', 2, 4, 0, b'H', b'e', b'r', b'o',
        0x73, 0x07, 0, 0, 3,
    ];

    fn wolves() -> UnionGuild {
        UnionGuild {
            guild_id: 7,
            name: "Wolves".to_owned(),
            level: 2,
            master: "Hero".to_owned(),
            master_ref_id: 1907,
            member_count: 3,
        }
    }

    /// Witness: only OpenVSRO; no capture has a union.
    #[test]
    fn a_union_names_its_guilds() {
        let head = [9, 0, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0, 1];
        let union = UnionData {
            union_id: 9,
            crest: 0,
            master_guild: 7,
            guilds: vec![wolves()],
        };
        assert_eq!(decode_exact_as(&[&head[..], WOLVES].concat()), Ok(union));
    }

    /// Witness: only OpenVSRO; no capture has a union.
    #[test]
    fn a_guild_hears_what_happens_in_its_union() {
        let joined = GuildUpdate::UnionJoined { guild: wolves() };
        assert_eq!(decode_exact_as(&[&[13][..], WOLVES].concat()), Ok(joined));

        let change = UnionGuildChange {
            mask: 0x0A,
            guild_id: 7,
            level: Some(3),
            member_count: Some(4),
            ..UnionGuildChange::default()
        };
        let changed = GuildUpdate::UnionChanged { change };
        assert_eq!(decode_exact_as(&[14, 0x0A, 7, 0, 0, 0, 3, 4]), Ok(changed));

        let lost = |loss| Ok(GuildUpdate::UnionLost { loss });
        let left = lost(UnionLoss::Left { guild_id: 7 });
        assert_eq!(decode_exact_as(&[18, 1, 7, 0, 0, 0]), left);
        let expelled = lost(UnionLoss::Expelled { guild_id: 7 });
        assert_eq!(decode_exact_as(&[18, 2, 7, 0, 0, 0]), expelled);
        assert_eq!(decode_exact_as(&[18, 3]), lost(UnionLoss::Dissolved));
    }
}
