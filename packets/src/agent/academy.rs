//! The academy ("Training Camp"): up to eight characters that level together, a leader, two
//! guardians and five apprentices. What they ask for (0x7470 to 0x7478), the answers (0xB470
//! to 0xB478), all of an academy for a member that comes into the world (0x3C81), and what
//! happens in it (0x3C80). Its matching board is [`crate::agent::academy_match`].
//!
//! Idea: as with a guild, an answer mostly says why a request was refused. What came of it
//! every member hears as an [`AcademyUpdate`].
//!
//! A vSRO server refused an invite with `02 03 00` [V capture, peer vSRO]. No capture has an
//! academy, so the rest is the original's [F OpenVSRO, e404152d5].

use crate::Message;
use bytes::Bytes;

use crate::agent::guild::guild_op_ack;
use crate::agent::ingame::empty_packet;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// 0x7470 — client → server: found an academy at the NPC for them.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyCreationRequest {
    pub npc_unique_id: u32,
}

/// 0x7471 — client → server: the leader ends the academy. Empty body.
#[derive(Message, Clone, Debug, Default, PartialEq)]
pub struct AcademyDisbandRequest;

empty_packet!(AcademyDisbandRequest);

/// 0x7473 — client → server: the leader expels a member, by its name.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyExpelRequest {
    pub member_name: String,
}

/// 0x7474 — client → server: leave the academy. Empty body.
#[derive(Message, Clone, Debug, Default, PartialEq)]
pub struct AcademyLeaveRequest;

empty_packet!(AcademyLeaveRequest);

/// 0x7475 — client → server: graduate.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyGraduateRequest {
    /// What an apprentice thinks of the academy, from 0 to 4 for the best. 0 of a guardian.
    pub rating: u8,
}

/// 0x7476 — client → server: the leader has a member graduate, by its name.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyForcedGraduationRequest {
    pub member_name: String,
}

/// 0x7477 — client → server: the leader writes the notice of the academy.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyNoticeEditRequest {
    pub title: String,
    pub notice: String,
}

/// 0x7478 — client → server: the academies with the most honor, at the NPC for them.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyRankingRequest {
    pub npc_unique_id: u32,
}

/// The leader ended an academy less than a week ago ([`AcademyCreationResponse`]).
pub const ACADEMY_ENDED_LATELY: u16 = 0x681C;
/// The academy began less than a week ago ([`AcademyDisbandAck`]).
pub const ACADEMY_BEGAN_LATELY: u16 = 0x681D;

/// 0xB470 — server → client: the new academy, or why there is none.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyCreationResponse {
    pub result: u8,
    #[sro_packet(when = "result == 1")]
    pub academy: Option<Academy>,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
    /// For how long it is too soon.
    #[sro_packet(when = "error_code == Some(ACADEMY_ENDED_LATELY)")]
    pub seconds_left: Option<u32>,
}

/// 0xB471 — server → client: ack for [`AcademyDisbandRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyDisbandAck {
    pub result: u8,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
    /// For how long it is too soon.
    #[sro_packet(when = "error_code == Some(ACADEMY_BEGAN_LATELY)")]
    pub seconds_left: Option<u32>,
}

guild_op_ack! {
    /// 0xB472 — ack for [`AcademyInviteRequest`](crate::agent::ingame::AcademyInviteRequest).
    AcademyInviteAck when "result == 2"
}

guild_op_ack! {
    /// 0xB473 — ack for [`AcademyExpelRequest`].
    AcademyExpelAck when "result == 2"
}

guild_op_ack! {
    /// 0xB474 — ack for [`AcademyLeaveRequest`].
    AcademyLeaveAck when "result == 2"
}

guild_op_ack! {
    /// 0xB475 — ack for [`AcademyGraduateRequest`].
    AcademyGraduateAck when "result == 2"
}

guild_op_ack! {
    /// 0xB476 — ack for [`AcademyForcedGraduationRequest`].
    AcademyForcedGraduationAck when "result == 2"
}

guild_op_ack! {
    /// 0xB477 — ack for [`AcademyNoticeEditRequest`].
    AcademyNoticeEditAck when "result == 2"
}

/// 0xB478 — server → client: the academies with the most honor, all at once.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyRankingResponse {
    pub result: u8,
    #[sro_packet(when = "result == 1")]
    pub ranking: Option<AcademyRanking>,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyRanking {
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub academies: Vec<RankedAcademy>,
}

/// [F OpenVSRO, e404152d5: CTrainingCamp::WriteRankingEntry]
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct RankedAcademy {
    pub place: u32,
    pub honor_rank: u8,
    pub leader: String,
    pub level: u8,
    pub highest_level: u8,
    pub graduates: u32,
    /// The guild of the leader, empty without one.
    pub guild: String,
}

/// 0x3C81 — server → client: the academy of a character that comes into the world. One
/// without an academy gets nothing.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyData {
    pub academy: Academy,
}

/// An academy and all of its members [F OpenVSRO, e404152d5:
/// CTrainingCampCommon::WriteToMsg].
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct Academy {
    pub academy_id: u32,
    pub founded: AcademyDate,
    pub honor_rank: u8,
    pub notice_title: String,
    pub notice: String,
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub members: Vec<AcademyMember>,
}

/// When something happened, as a database keeps it.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, Default, PartialEq)]
pub struct AcademyDate {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    /// Of the second, in billionths.
    pub fraction: u32,
}

/// The one that founded the academy ([`AcademyMember::role`]).
pub const ACADEMY_LEADER: u8 = 0;
/// One of two that help the leader ([`AcademyMember::role`]).
pub const ACADEMY_GUARDIAN: u8 = 1;
/// One of five that learn ([`AcademyMember::role`]).
pub const ACADEMY_APPRENTICE: u8 = 2;

/// [F OpenVSRO, e404152d5: TrainingCampMember::WriteToMsg]
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyMember {
    pub academy_id: u32,
    pub member_id: u32,
    pub ref_id: u32,
    pub name: String,
    pub role: u8,
    pub joined_at_level: u8,
    pub joined: AcademyDate,
    pub level: u8,
    pub highest_level: u8,
    pub honor_points: u32,
    pub offline: bool,
    pub place: AcademyPlace,
    /// As in [`AcademyUpdate::Moved`].
    pub shown_name: String,
}

/// Where a member is. A map shows only who is in the same world as its player.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, Default, PartialEq)]
pub struct AcademyPlace {
    pub world: u32,
    pub region: u16,
    pub x: i16,
    pub y: i16,
    pub z: i16,
}

/// 0x3C80 — server → client: something changed in the player's academy.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum AcademyUpdate {
    /// The academy is no more.
    #[sro_packet(value = 1)]
    Disbanded,
    /// The new member does not hear this, but [`Entered`](Self::Entered).
    #[sro_packet(value = 2)]
    Joined { member: AcademyMember },
    /// Who goes hears it too. See [`ACADEMY_LEFT`], [`ACADEMY_EXPELLED`] and
    /// [`ACADEMY_REMOVED`].
    #[sro_packet(value = 3)]
    Left { member_id: u32, reason: u8 },
    /// Who graduates hears it too. `by_itself` is false of one that its leader has graduate
    /// ([`AcademyForcedGraduationRequest`]); the client does not use it.
    #[sro_packet(value = 4)]
    Graduated { member_id: u32, by_itself: bool },
    #[sro_packet(value = 5)]
    Member {
        member_id: u32,
        change: AcademyMemberChange,
    },
    #[sro_packet(value = 7)]
    Notice { title: String, notice: String },
    /// The player is in an academy now, or is not after all.
    #[sro_packet(value = 10)]
    Entered { entry: AcademyEntry },
    #[sro_packet(value = 12)]
    HonorRank { honor_rank: u8 },
    /// Another member is somewhere else. `shown_name` is what the others see over its head:
    /// its own name, or that of its job. It is empty if the member is offline.
    #[sro_packet(value = 13)]
    Moved {
        member_id: u32,
        shown_name: String,
        place: AcademyPlace,
    },
    #[sro_packet(other)]
    Other { kind: u8 },
}

/// The member went by itself ([`AcademyUpdate::Left`]).
pub const ACADEMY_LEFT: u8 = 1;
/// The leader expelled the member ([`AcademyUpdate::Left`]).
pub const ACADEMY_EXPELLED: u8 = 2;
/// The member is gone, and nobody is told how ([`AcademyUpdate::Left`]).
pub const ACADEMY_REMOVED: u8 = 3;

/// The answer to who said yes to an invite, or asked at the matching board.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyEntry {
    pub result: u8,
    #[sro_packet(when = "result == 1")]
    pub academy: Option<Academy>,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

/// A field of a member, with its new value [F OpenVSRO, e404152d5:
/// CTrainingCamp::OnMemberValueChanged].
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum AcademyMemberChange {
    #[sro_packet(value = 1)]
    Offline { offline: bool },
    #[sro_packet(value = 2)]
    HighestLevel { level: u8 },
    #[sro_packet(value = 3)]
    HonorPoints { points: u32 },
    /// The original client does not read it.
    #[sro_packet(value = 5)]
    Name { name: String },
    #[sro_packet(value = 6)]
    Level { level: u8 },
    #[sro_packet(value = 7)]
    Model { ref_id: u32 },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::decode_exact_as;

    /// 28.12.2026, 14:05:30.
    const DATE: &[u8] = &[0xEA, 0x07, 12, 0, 28, 0, 14, 0, 5, 0, 30, 0, 0, 0, 0, 0];
    /// World 1, region 25256, at 528, 0 and -1.
    const PLACE: &[u8] = &[1, 0, 0, 0, 0xA8, 0x62, 0x10, 2, 0, 0, 0xFF, 0xFF];
    const NAME: &[u8] = b"\x04\0Hero";

    /// The leader of academy 3, who founded it at level 60.
    fn hero_wire() -> Vec<u8> {
        let ids = [3, 0, 0, 0, 9, 0, 0, 0, 0x73, 0x07, 0, 0];
        let progress = [61, 62, 7, 0, 0, 0];
        let parts: [&[u8]; 8] = [&ids, NAME, &[0, 60], DATE, &progress, &[0], PLACE, NAME];
        parts.concat()
    }

    fn hero() -> AcademyMember {
        AcademyMember {
            academy_id: 3,
            member_id: 9,
            ref_id: 1907,
            name: "Hero".to_owned(),
            role: ACADEMY_LEADER,
            joined_at_level: 60,
            joined: date(),
            level: 61,
            highest_level: 62,
            honor_points: 7,
            offline: false,
            place: place(),
            shown_name: "Hero".to_owned(),
        }
    }

    fn date() -> AcademyDate {
        AcademyDate {
            year: 2026,
            month: 12,
            day: 28,
            hour: 14,
            minute: 5,
            second: 30,
            fraction: 0,
        }
    }

    fn place() -> AcademyPlace {
        AcademyPlace {
            world: 1,
            region: 25256,
            x: 528,
            y: 0,
            z: -1,
        }
    }

    fn academy_wire() -> Vec<u8> {
        let notice = b"\x02\0Hi\x04\0All!";
        let parts: [&[u8]; 6] = [&[3, 0, 0, 0], DATE, &[2], notice, &[1], &hero_wire()];
        parts.concat()
    }

    fn academy() -> Academy {
        Academy {
            academy_id: 3,
            founded: date(),
            honor_rank: 2,
            notice_title: "Hi".to_owned(),
            notice: "All!".to_owned(),
            members: vec![hero()],
        }
    }

    /// Every byte of `wire` is read as `update`, which writes it again.
    #[track_caller]
    fn check_update(wire: &[u8], update: AcademyUpdate) {
        assert_eq!(decode_exact_as(wire), Ok(update));
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn an_academy_is_its_notice_and_its_members() {
        let data = AcademyData { academy: academy() };
        assert_eq!(decode_exact_as(&academy_wire()), Ok(data));
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn the_members_hear_what_happens_in_their_academy() {
        let member_id = 9;
        check_update(&[1], AcademyUpdate::Disbanded);
        let joined = AcademyUpdate::Joined { member: hero() };
        check_update(&[&[2][..], &hero_wire()].concat(), joined);
        let reason = ACADEMY_EXPELLED;
        check_update(
            &[3, 9, 0, 0, 0, 2],
            AcademyUpdate::Left { member_id, reason },
        );
        let by_itself = true;
        check_update(
            &[4, 9, 0, 0, 0, 1],
            AcademyUpdate::Graduated {
                member_id,
                by_itself,
            },
        );
        let notice = AcademyUpdate::Notice {
            title: "Hi".to_owned(),
            notice: "All!".to_owned(),
        };
        check_update(b"\x07\x02\0Hi\x04\0All!", notice);
        check_update(&[12, 3], AcademyUpdate::HonorRank { honor_rank: 3 });
        let moved = AcademyUpdate::Moved {
            member_id,
            shown_name: "Hero".to_owned(),
            place: place(),
        };
        check_update(&[&[13, 9, 0, 0, 0][..], NAME, PLACE].concat(), moved);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn an_update_of_a_member_has_one_field() {
        let name = "Me".to_owned();
        let changes: [(&[u8], AcademyMemberChange); 6] = [
            (&[1, 1], AcademyMemberChange::Offline { offline: true }),
            (&[2, 40], AcademyMemberChange::HighestLevel { level: 40 }),
            (
                &[3, 7, 0, 0, 0],
                AcademyMemberChange::HonorPoints { points: 7 },
            ),
            (b"\x05\x02\0Me", AcademyMemberChange::Name { name }),
            (&[6, 39], AcademyMemberChange::Level { level: 39 }),
            (
                &[7, 0x73, 0x07, 0, 0],
                AcademyMemberChange::Model { ref_id: 1907 },
            ),
        ];
        for (wire, change) in changes {
            let member = AcademyUpdate::Member {
                member_id: 9,
                change,
            };
            check_update(&[&[5, 9, 0, 0, 0][..], wire].concat(), member);
        }
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn who_wants_in_gets_the_academy_or_the_reason() {
        let entry = AcademyEntry {
            result: 1,
            academy: Some(academy()),
            error_code: None,
        };
        let entered = AcademyUpdate::Entered { entry };
        check_update(&[&[10, 1][..], &academy_wire()].concat(), entered);

        let entry = AcademyEntry {
            result: 2,
            academy: None,
            error_code: Some(0x6812),
        };
        check_update(&[10, 2, 0x12, 0x68], AcademyUpdate::Entered { entry });
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_refusal_in_the_first_week_says_how_long_it_lasts() {
        let too_soon = AcademyCreationResponse {
            result: 2,
            academy: None,
            error_code: Some(ACADEMY_ENDED_LATELY),
            seconds_left: Some(86_400),
        };
        assert_eq!(
            decode_exact_as(&[2, 0x1C, 0x68, 0x80, 0x51, 1, 0]),
            Ok(too_soon)
        );
        let too_soon = AcademyDisbandAck {
            result: 2,
            error_code: Some(ACADEMY_BEGAN_LATELY),
            seconds_left: Some(86_400),
        };
        assert_eq!(
            decode_exact_as(&[2, 0x1D, 0x68, 0x80, 0x51, 1, 0]),
            Ok(too_soon)
        );
        let no_academy = AcademyDisbandAck {
            result: 2,
            error_code: Some(0x680B),
            seconds_left: None,
        };
        assert_eq!(decode_exact_as(&[2, 0x0B, 0x68]), Ok(no_academy));
    }

    /// Witness: a vSRO server, `0xb472.log`.
    #[test]
    fn a_refused_invite_says_why() {
        let refused = AcademyInviteAck::of(Err(3));
        assert_eq!(decode_exact_as(&[2, 3, 0]), Ok(refused));
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn the_ranking_names_the_leader_and_the_guild() {
        let ranked = RankedAcademy {
            place: 1,
            honor_rank: 2,
            leader: "Hero".to_owned(),
            level: 61,
            highest_level: 62,
            graduates: 5,
            guild: "Wolves".to_owned(),
        };
        let ranking = AcademyRankingResponse {
            result: 1,
            ranking: Some(AcademyRanking {
                academies: vec![ranked],
            }),
            error_code: None,
        };
        let wire = b"\x01\x01\x01\0\0\0\x02\x04\0Hero\x3D\x3E\x05\0\0\0\x06\0Wolves";
        assert_eq!(decode_exact_as(wire), Ok(ranking));
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_request_says_no_more_than_the_original_client() {
        let npc_unique_id = 42;
        let founding = AcademyCreationRequest { npc_unique_id };
        assert_eq!(decode_exact_as(&[42, 0, 0, 0]), Ok(founding));
        assert_eq!(decode_exact_as(&[]), Ok(AcademyDisbandRequest));
        let member_name = "Hero".to_owned();
        let expelling = AcademyExpelRequest { member_name };
        assert_eq!(decode_exact_as(NAME), Ok(expelling));
        let graduating = AcademyGraduateRequest { rating: 4 };
        assert_eq!(decode_exact_as(&[4]), Ok(graduating));
        let notice = AcademyNoticeEditRequest {
            title: "Hi".to_owned(),
            notice: "All!".to_owned(),
        };
        assert_eq!(decode_exact_as(b"\x02\0Hi\x04\0All!"), Ok(notice));
    }
}
