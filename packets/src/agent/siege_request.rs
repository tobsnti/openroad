//! What a player asks of a fortress, and what it answers (`0x705E`, `0xB05E`), and the way back to
//! it (`0x705D`, `0xB05D`).
//!
//! Idea: one request carries all that the windows of a fortress do: the tax, the helpers, the
//! application for the war, the structures, the forge and the trainer, the gate, the greeting,
//! the blessing and the cave. It is a `u32` target, a `u8` kind and the fields of that kind. The
//! answer says the kind again, then 1 and the fields of the kind, or 2 and an error code. The
//! answers that follow a database job have the fields that the job writes. All of it is as
//! [F OpenVSRO, e404152d5] reads and writes it, server and client; no capture has one. The way
//! back has the request of a probe of ours and a refusal of vSRO [V capture, peer vSRO].

use std::io::Read;

use crate::agent::guild::guild_op_ack;
use crate::agent::guild_leadership::GuildGpHistoryEntry;
use crate::agent::inventory::LastByte;
use crate::Message;
use byteorder::{LittleEndian, ReadBytesExt};
use bytes::{BufMut, Bytes, BytesMut};

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// 0x705E — client → server: a request to the NPC of a fortress, or to one of its guards or
/// barricades.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct SiegeRequest {
    /// The unique id of the NPC that was talked to. For `RemoveGuard` and `RemoveBarricade` it is
    /// the one of the guard or the barricade.
    pub target: u32,
    pub ask: SiegeAsk,
}

/// What is asked. The manager takes 0 to 5 and 25 to 31, the official 6 to 8, the war manager 9
/// to 12 and 24, the smith 13 to 16, the trainer 17 to 20, a gate 21 and the exit of the cave 32.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum SiegeAsk {
    /// The tax chest and the rate.
    #[sro_packet(value = 0)]
    TaxChest { fortress_id: u32 },
    /// A new rate, from -20 to 20 percent, in the time of the taxes.
    #[sro_packet(value = 1)]
    SetTax { fortress_id: u32, percent: i16 },
    /// Take gold out of the tax chest, in the time of the taxes.
    #[sro_packet(value = 2)]
    TakeTaxes { fortress_id: u32, gold: i64 },
    /// Which helpers are hired.
    #[sro_packet(value = 3)]
    Helpers { fortress_id: u32 },
    /// Hire helpers, a bit each. Not in a war.
    #[sro_packet(value = 4)]
    HireHelpers { fortress_id: u32, hired: u8 },
    /// The times of the last war and of the next.
    #[sro_packet(value = 5)]
    Schedule { fortress_id: u32 },
    /// The times of the war and of the applications, and the application of the guild.
    #[sro_packet(value = 6)]
    Application,
    /// Apply for the war: `side` is 0 to attack and 1 to defend.
    #[sro_packet(value = 7)]
    Apply { fortress_id: u32, side: u8 },
    /// Take the application back. The original's client writes the side behind the fortress, and
    /// the server does not read it.
    #[sro_packet(value = 8)]
    Withdraw { fortress_id: u32, side: LastByte },
    /// Asks only whether the NPC is a war manager: a refusal answers it, or nothing.
    #[sro_packet(value = 9)]
    Works,
    /// Build the structure of a place.
    #[sro_packet(value = 10)]
    Build { fortress_id: u32, place: u32 },
    /// Upgrade the structure of a place to one of four, `choice` 0 to 3. Not in a war, except a
    /// command post.
    #[sro_packet(value = 11)]
    Upgrade {
        fortress_id: u32,
        place: u32,
        choice: u8,
    },
    /// Repair a structure, not in a war. The server works out the price.
    #[sro_packet(value = 12)]
    Repair { fortress_id: u32, place: u32 },
    /// The job of the smith.
    #[sro_packet(value = 13)]
    Forge { fortress_id: u32 },
    /// Have the smith make wares, at most 20.
    #[sro_packet(value = 14)]
    ForgeOrder {
        fortress_id: u32,
        item: u32,
        count: u16,
    },
    #[sro_packet(value = 15)]
    ForgeCancel { fortress_id: u32, item: u32 },
    /// Take made wares.
    #[sro_packet(value = 16)]
    ForgeCollect {
        fortress_id: u32,
        item: u32,
        count: u16,
    },
    /// The same four for the trainer.
    #[sro_packet(value = 17)]
    Training { fortress_id: u32 },
    #[sro_packet(value = 18)]
    TrainingOrder {
        fortress_id: u32,
        item: u32,
        count: u16,
    },
    #[sro_packet(value = 19)]
    TrainingCancel { fortress_id: u32, item: u32 },
    #[sro_packet(value = 20)]
    TrainingCollect {
        fortress_id: u32,
        item: u32,
        count: u16,
    },
    /// Open (2) or shut (0) a gate, by the NPC that is the gate.
    #[sro_packet(value = 21)]
    Gate { fortress_id: u32, state: u16 },
    #[sro_packet(value = 22)]
    RemoveGuard { fortress_id: u32 },
    #[sro_packet(value = 23)]
    RemoveBarricade { fortress_id: u32 },
    /// How long until each structure can be upgraded again.
    #[sro_packet(value = 24)]
    BuildTimes { fortress_id: u32 },
    /// The greeting that the guild of the fortress wrote.
    #[sro_packet(value = 25)]
    Greeting { fortress_id: u32 },
    /// A new greeting, of at most 120 characters.
    #[sro_packet(value = 26)]
    SetGreeting { fortress_id: u32, text: String },
    /// The guild points that were spent.
    #[sro_packet(value = 27)]
    PointHistory { fortress_id: u32 },
    #[sro_packet(value = 28)]
    BuyBlessing { fortress_id: u32, blessing: u32 },
    /// The state of the cave.
    #[sro_packet(value = 29)]
    Cave { fortress_id: u32 },
    #[sro_packet(value = 30)]
    OpenCave { fortress_id: u32 },
    #[sro_packet(value = 31)]
    EnterCave { fortress_id: u32 },
    #[sro_packet(value = 32)]
    LeaveCave { fortress_id: u32 },
}

/// 0xB05E — server → client: the answer to a [`SiegeRequest`].
///
/// The original's client shows a refusal with the text of its group 30 for the code. It reads
/// no other result than 1 and 2.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum SiegeResponse {
    /// The kind of the request, 1 and the fields of the kind.
    Done(SiegeDone),
    /// The kind of the request, 2 and a code.
    Refused { ask: u8, error_code: u16 },
}

/// The fields of an answer that says 1, by the kind of the request. The server answers neither
/// 9 nor 31 and 32: the last two take the player there.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum SiegeDone {
    /// The rate, in percent, and the gold in the chest.
    #[sro_packet(value = 0)]
    TaxChest {
        fortress_id: u32,
        percent: i16,
        chest: i64,
    },
    /// The rate that is set now.
    #[sro_packet(value = 1)]
    TaxSet { percent: i16 },
    /// The gold that came out of the chest.
    #[sro_packet(value = 2)]
    TaxTaken { gold: i64 },
    #[sro_packet(value = 3)]
    Helpers { hired: u8 },
    #[sro_packet(value = 4)]
    HelpersHired { hired: u8 },
    /// `attack_applied` is 1 when some guild has applied to attack.
    #[sro_packet(value = 5)]
    Schedule {
        previous: PlanDate,
        next: PlanDate,
        attack_applied: u8,
    },
    /// The application of the player's guild, if it has one.
    #[sro_packet(value = 6)]
    Application {
        war_begins: PlanTime,
        war_ends: PlanTime,
        applications_open: PlanTime,
        applications_close: PlanTime,
        own: Option<OwnApplication>,
    },
    #[sro_packet(value = 7)]
    Applied { fortress_id: u32, side: u8 },
    #[sro_packet(value = 8)]
    Withdrawn { fortress_id: u32, side: u8 },
    #[sro_packet(value = 10)]
    Built { fortress_id: u32, place: u32 },
    #[sro_packet(value = 11)]
    Upgraded {
        fortress_id: u32,
        place: u32,
        choice: u8,
    },
    /// `hp` is what the structure has now.
    #[sro_packet(value = 12)]
    Repaired {
        fortress_id: u32,
        place: u32,
        hp: u32,
    },
    /// The smith: its job, then the answers to an order, a cancel and a collect. The trainer has
    /// the same four.
    #[sro_packet(value = 13)]
    Forge(ForgeInfo),
    #[sro_packet(value = 14)]
    ForgeOrdered(ForgeOrdered),
    #[sro_packet(value = 15)]
    ForgeCancelled(ForgeCancelled),
    #[sro_packet(value = 16)]
    ForgeCollected(ForgeCollected),
    #[sro_packet(value = 17)]
    Training(ForgeInfo),
    #[sro_packet(value = 18)]
    TrainingOrdered(ForgeOrdered),
    #[sro_packet(value = 19)]
    TrainingCancelled(ForgeCancelled),
    #[sro_packet(value = 20)]
    TrainingCollected(ForgeCollected),
    /// The gate has the state now.
    #[sro_packet(value = 21)]
    GateSet {
        fortress_id: u32,
        place: u32,
        state: u16,
    },
    #[sro_packet(value = 22)]
    GuardRemoved,
    /// The place of the barricade, 0 if there was none.
    #[sro_packet(value = 23)]
    BarricadeRemoved { place: u32 },
    #[sro_packet(value = 24)]
    BuildTimes {
        fortress_id: u32,
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        times: Vec<BuildTime>,
    },
    #[sro_packet(value = 25)]
    Greeting { fortress_id: u32, text: String },
    #[sro_packet(value = 26)]
    GreetingSet,
    /// The rows of the guild's window of points.
    #[sro_packet(value = 27)]
    PointHistory {
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        rows: Vec<GuildGpHistoryEntry>,
    },
    #[sro_packet(value = 28)]
    BlessingBought,
    #[sro_packet(value = 29)]
    Cave {
        /// How often it was opened today.
        created: u8,
        open: u8,
        /// How often somebody went into the open cave, who came back counts again
        /// [F OpenVSRO, e404152d5].
        #[sro_packet(when = "open == 1")]
        counter: Option<u8>,
        /// 1 when the player can go in without paying, 0 when it costs gold and guild points.
        entry: u8,
    },
    #[sro_packet(value = 30)]
    CaveOpened,
}

/// A day and a time of the plan of a war, one byte each. Weekday 0 is Sunday.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanDate {
    pub month: u8,
    pub day: u8,
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
}

/// The same without the weekday.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanTime {
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

/// What a guild applied for: the fortress and the side, 0 to attack and 1 to defend.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnApplication {
    pub fortress_id: u32,
    pub side: u8,
}

/// The state of the smith or the trainer: the job that runs, if one does.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq, Eq)]
pub struct ForgeInfo {
    pub fortress_id: u32,
    pub job: Option<ForgeJob>,
}

/// What is made, how many, whether it is done, and the seconds that are left.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ForgeJob {
    pub item: u32,
    pub count: u16,
    pub finished: u8,
    pub seconds: i64,
}

/// A job that was ordered.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ForgeOrdered {
    pub fortress_id: u32,
    pub item: u32,
    pub count: u16,
    pub seconds: i64,
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ForgeCancelled {
    pub fortress_id: u32,
    pub item: u32,
}

/// Wares that were taken.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ForgeCollected {
    pub fortress_id: u32,
    pub item: u32,
    pub count: u16,
}

/// The minutes until the structure of a place can be upgraded again.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildTime {
    pub place: u32,
    pub minutes: u32,
}

impl Deserialize for SiegeResponse {
    fn read_from<T: Read + ReadBytesExt>(reader: &mut T) -> Result<Self, SerializationError> {
        let ask = reader.read_u8()?;
        match reader.read_u8()? {
            1 => {
                // The kind is the tag of `SiegeDone`, so it goes back in front of its fields.
                let kind = [ask];
                let mut body = (&kind[..]).chain(&mut *reader);
                Ok(Self::Done(SiegeDone::read_from(&mut body)?))
            }
            2 => Ok(Self::Refused {
                ask,
                error_code: reader.read_u16::<LittleEndian>()?,
            }),
            other => Err(SerializationError::UnknownVariation(
                usize::from(other),
                "SiegeResponse",
            )),
        }
    }
}

impl Serialize for SiegeResponse {
    fn serialize_to(&self, buf: &mut BytesMut) {
        match self {
            Self::Done(done) => {
                let mut body = BytesMut::new();
                done.serialize_to(&mut body);
                buf.put_u8(body[0]);
                buf.put_u8(1);
                buf.put_slice(&body[1..]);
            }
            Self::Refused { ask, error_code } => {
                buf.put_u8(*ask);
                buf.put_u8(2);
                error_code.serialize_to(buf);
            }
        }
    }
}

impl ByteSize for SiegeResponse {
    fn byte_size(&self) -> usize {
        match self {
            Self::Done(done) => 1 + done.byte_size(),
            Self::Refused { .. } => 4,
        }
    }
}

impl TryFrom<Bytes> for SiegeResponse {
    type Error = SerializationError;

    fn try_from(data: Bytes) -> Result<Self, Self::Error> {
        Self::read_from(&mut bytes::Buf::reader(data))
    }
}

impl From<SiegeResponse> for Bytes {
    fn from(response: SiegeResponse) -> Bytes {
        let mut buffer = BytesMut::with_capacity(response.byte_size());
        response.serialize_to(&mut buffer);
        buffer.freeze()
    }
}

/// 0x705D — client → server: go to the fortress that the guild holds.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct SiegeReturnRequest {
    pub fortress_id: u32,
}

guild_op_ack! {
    /// 0xB05D — server → client: the refusal of a [`SiegeReturnRequest`]. The server of the
    /// original sends no other: a success moves the player. The text of the code is in group 31
    /// of the client's table.
    SiegeReturnResponse when "result == 2"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::decode_exact_as;

    /// A request for the NPC 0x12345678 with the kind and the fields behind it, read as `ask`,
    /// which writes it again.
    #[track_caller]
    fn asks(kind: u8, fields: &[u8], ask: SiegeAsk) {
        let wire = [&[0x78, 0x56, 0x34, 0x12, kind][..], fields].concat();
        let request = SiegeRequest {
            target: 0x1234_5678,
            ask,
        };
        assert_eq!(decode_exact_as(&wire), Ok(request));
    }

    /// An answer to the kind `ask` that says 1, with the fields behind it.
    #[track_caller]
    fn done(ask: u8, fields: &[u8], body: SiegeDone) {
        let wire = [&[ask, 1][..], fields].concat();
        assert_eq!(decode_exact_as(&wire), Ok(SiegeResponse::Done(body)));
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. Fourteen kinds ask for the
    /// fortress and nothing else.
    #[test]
    fn most_requests_name_only_the_fortress() {
        let kinds = [
            (0, SiegeAsk::TaxChest { fortress_id: 6 }),
            (3, SiegeAsk::Helpers { fortress_id: 6 }),
            (5, SiegeAsk::Schedule { fortress_id: 6 }),
            (13, SiegeAsk::Forge { fortress_id: 6 }),
            (17, SiegeAsk::Training { fortress_id: 6 }),
            (22, SiegeAsk::RemoveGuard { fortress_id: 6 }),
            (23, SiegeAsk::RemoveBarricade { fortress_id: 6 }),
            (24, SiegeAsk::BuildTimes { fortress_id: 6 }),
            (25, SiegeAsk::Greeting { fortress_id: 6 }),
            (27, SiegeAsk::PointHistory { fortress_id: 6 }),
            (29, SiegeAsk::Cave { fortress_id: 6 }),
            (30, SiegeAsk::OpenCave { fortress_id: 6 }),
            (31, SiegeAsk::EnterCave { fortress_id: 6 }),
            (32, SiegeAsk::LeaveCave { fortress_id: 6 }),
        ];
        for (kind, ask) in kinds {
            asks(kind, &[6, 0, 0, 0], ask);
        }
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. These two are the kind alone.
    #[test]
    fn two_requests_have_no_fields() {
        asks(6, &[], SiegeAsk::Application);
        asks(9, &[], SiegeAsk::Works);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. Its server reads no more
    /// than the fortress of a withdrawal, and its client writes a side behind it.
    #[test]
    fn the_other_requests_have_fields_of_their_own() {
        let fortress = |fields: &[u8]| [&[6, 0, 0, 0][..], fields].concat();
        let rate = SiegeAsk::SetTax {
            fortress_id: 6,
            percent: -20,
        };
        asks(1, &fortress(&[0xEC, 0xFF]), rate);
        let take = SiegeAsk::TakeTaxes {
            fortress_id: 6,
            gold: 1_000_000,
        };
        asks(2, &fortress(&[0x40, 0x42, 0x0F, 0, 0, 0, 0, 0]), take);
        let hire = SiegeAsk::HireHelpers {
            fortress_id: 6,
            hired: 3,
        };
        asks(4, &fortress(&[3]), hire);
        let apply = SiegeAsk::Apply {
            fortress_id: 6,
            side: 1,
        };
        asks(7, &fortress(&[1]), apply);
        let withdraw = |side| SiegeAsk::Withdraw {
            fortress_id: 6,
            side: LastByte(side),
        };
        asks(8, &fortress(&[]), withdraw(None));
        asks(8, &fortress(&[1]), withdraw(Some(1)));
        let build = SiegeAsk::Build {
            fortress_id: 6,
            place: 42,
        };
        asks(10, &fortress(&[42, 0, 0, 0]), build);
        let upgrade = SiegeAsk::Upgrade {
            fortress_id: 6,
            place: 42,
            choice: 2,
        };
        asks(11, &fortress(&[42, 0, 0, 0, 2]), upgrade);
        let repair = SiegeAsk::Repair {
            fortress_id: 6,
            place: 42,
        };
        asks(12, &fortress(&[42, 0, 0, 0]), repair);
        let gate = SiegeAsk::Gate {
            fortress_id: 6,
            state: 2,
        };
        asks(21, &fortress(&[2, 0]), gate);
        let greeting = SiegeAsk::SetGreeting {
            fortress_id: 6,
            text: "Hi".to_owned(),
        };
        asks(26, &fortress(b"\x02\0Hi"), greeting);
        let blessing = SiegeAsk::BuyBlessing {
            fortress_id: 6,
            blessing: 32088,
        };
        asks(28, &fortress(&[0x58, 0x7D, 0, 0]), blessing);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The smith has 14 to 16 and
    /// the trainer 18 to 20: the same three requests.
    #[test]
    fn the_smith_and_the_trainer_take_the_same_orders() {
        let item = |fields: &[u8]| [&[6, 0, 0, 0, 0x0B, 0x0A, 0, 0][..], fields].concat();
        let order = SiegeAsk::ForgeOrder {
            fortress_id: 6,
            item: 0x0A0B,
            count: 20,
        };
        asks(14, &item(&[20, 0]), order);
        let cancel = SiegeAsk::ForgeCancel {
            fortress_id: 6,
            item: 0x0A0B,
        };
        asks(15, &item(&[]), cancel);
        let collect = SiegeAsk::ForgeCollect {
            fortress_id: 6,
            item: 0x0A0B,
            count: 5,
        };
        asks(16, &item(&[5, 0]), collect);
        let order = SiegeAsk::TrainingOrder {
            fortress_id: 6,
            item: 0x0A0B,
            count: 20,
        };
        asks(18, &item(&[20, 0]), order);
        let cancel = SiegeAsk::TrainingCancel {
            fortress_id: 6,
            item: 0x0A0B,
        };
        asks(19, &item(&[]), cancel);
        let collect = SiegeAsk::TrainingCollect {
            fortress_id: 6,
            item: 0x0A0B,
            count: 5,
        };
        asks(20, &item(&[5, 0]), collect);
    }

    /// Witness: a probe of ours, `admin6/c2s/0x705d.log`, asked for fortress 0, and a vSRO server
    /// refused it with `02 01 00`, `admin6/0xb05d.log`.
    #[test]
    fn the_way_back_to_a_fortress_names_it() {
        let request = SiegeReturnRequest { fortress_id: 0 };
        assert_eq!(decode_exact_as(&[0, 0, 0, 0]), Ok(request));
        let refused = SiegeReturnResponse::of(Err(1));
        assert_eq!(decode_exact_as(&[2, 1, 0]), Ok(refused));
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. A refusal is the kind, 2 and
    /// a code, whatever the kind.
    #[test]
    fn a_refusal_is_the_kind_two_and_a_code() {
        let refused = SiegeResponse::Refused {
            ask: 1,
            error_code: 0x2808,
        };
        assert_eq!(decode_exact_as(&[1, 2, 0x08, 0x28]), Ok(refused));
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. These four answers are the
    /// kind and the 1.
    #[test]
    fn four_answers_have_no_fields() {
        done(22, &[], SiegeDone::GuardRemoved);
        done(26, &[], SiegeDone::GreetingSet);
        done(28, &[], SiegeDone::BlessingBought);
        done(30, &[], SiegeDone::CaveOpened);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn the_answers_about_the_tax_and_the_helpers() {
        let chest = SiegeDone::TaxChest {
            fortress_id: 6,
            percent: -20,
            chest: 1_000_000,
        };
        let wire = [6, 0, 0, 0, 0xEC, 0xFF, 0x40, 0x42, 0x0F, 0, 0, 0, 0, 0];
        done(0, &wire, chest);
        done(1, &[0xEC, 0xFF], SiegeDone::TaxSet { percent: -20 });
        let taken = SiegeDone::TaxTaken { gold: 1_000_000 };
        done(2, &[0x40, 0x42, 0x0F, 0, 0, 0, 0, 0], taken);
        done(3, &[3], SiegeDone::Helpers { hired: 3 });
        done(4, &[3], SiegeDone::HelpersHired { hired: 3 });
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn the_answers_about_the_war_and_the_application() {
        let at = |month, day, weekday, hour, minute| PlanDate {
            month,
            day,
            weekday,
            hour,
            minute,
        };
        let schedule = SiegeDone::Schedule {
            previous: at(1, 2, 3, 4, 5),
            next: at(6, 7, 1, 8, 9),
            attack_applied: 1,
        };
        done(5, &[1, 2, 3, 4, 5, 6, 7, 1, 8, 9, 1], schedule);
        let time = |month, day, hour, minute| PlanTime {
            month,
            day,
            hour,
            minute,
        };
        let application = |own| SiegeDone::Application {
            war_begins: time(1, 2, 3, 4),
            war_ends: time(5, 6, 7, 8),
            applications_open: time(9, 10, 11, 12),
            applications_close: time(13, 14, 15, 16),
            own,
        };
        let times = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        done(6, &[&times[..], &[0]].concat(), application(None));
        let own = OwnApplication {
            fortress_id: 6,
            side: 1,
        };
        let wire = [&times[..], &[1, 6, 0, 0, 0, 1]].concat();
        done(6, &wire, application(Some(own)));
        let applied = SiegeDone::Applied {
            fortress_id: 6,
            side: 1,
        };
        done(7, &[6, 0, 0, 0, 1], applied);
        let withdrawn = SiegeDone::Withdrawn {
            fortress_id: 6,
            side: 1,
        };
        done(8, &[6, 0, 0, 0, 1], withdrawn);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn the_answers_about_the_structures() {
        let built = SiegeDone::Built {
            fortress_id: 6,
            place: 42,
        };
        done(10, &[6, 0, 0, 0, 42, 0, 0, 0], built);
        let upgraded = SiegeDone::Upgraded {
            fortress_id: 6,
            place: 42,
            choice: 2,
        };
        done(11, &[6, 0, 0, 0, 42, 0, 0, 0, 2], upgraded);
        let repaired = SiegeDone::Repaired {
            fortress_id: 6,
            place: 42,
            hp: 464_000,
        };
        done(12, &[6, 0, 0, 0, 42, 0, 0, 0, 0x80, 0x14, 7, 0], repaired);
        let gate = SiegeDone::GateSet {
            fortress_id: 6,
            place: 42,
            state: 2,
        };
        done(21, &[6, 0, 0, 0, 42, 0, 0, 0, 2, 0], gate);
        done(
            23,
            &[42, 0, 0, 0],
            SiegeDone::BarricadeRemoved { place: 42 },
        );
        let times = SiegeDone::BuildTimes {
            fortress_id: 6,
            times: vec![
                BuildTime {
                    place: 42,
                    minutes: 60,
                },
                BuildTime {
                    place: 43,
                    minutes: 0,
                },
            ],
        };
        let wire = [
            6, 0, 0, 0, 2, 42, 0, 0, 0, 60, 0, 0, 0, 43, 0, 0, 0, 0, 0, 0, 0,
        ];
        done(24, &wire, times);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The smith has 13 to 16 and
    /// the trainer 17 to 20, with the same bodies.
    #[test]
    fn the_smith_and_the_trainer_answer_alike() {
        let info = |job| ForgeInfo {
            fortress_id: 6,
            job,
        };
        let job = ForgeJob {
            item: 0x0A0B,
            count: 20,
            finished: 0,
            seconds: 3600,
        };
        let running = [
            6, 0, 0, 0, 1, 0x0B, 0x0A, 0, 0, 20, 0, 0, 0x10, 0x0E, 0, 0, 0, 0, 0, 0,
        ];
        done(13, &running, SiegeDone::Forge(info(Some(job.clone()))));
        done(13, &[6, 0, 0, 0, 0], SiegeDone::Forge(info(None)));
        done(17, &running, SiegeDone::Training(info(Some(job))));
        let ordered = ForgeOrdered {
            fortress_id: 6,
            item: 0x0A0B,
            count: 20,
            seconds: 3600,
        };
        let wire = [
            6, 0, 0, 0, 0x0B, 0x0A, 0, 0, 20, 0, 0x10, 0x0E, 0, 0, 0, 0, 0, 0,
        ];
        done(14, &wire, SiegeDone::ForgeOrdered(ordered.clone()));
        done(18, &wire, SiegeDone::TrainingOrdered(ordered));
        let cancelled = ForgeCancelled {
            fortress_id: 6,
            item: 0x0A0B,
        };
        let wire = [6, 0, 0, 0, 0x0B, 0x0A, 0, 0];
        done(15, &wire, SiegeDone::ForgeCancelled(cancelled.clone()));
        done(19, &wire, SiegeDone::TrainingCancelled(cancelled));
        let collected = ForgeCollected {
            fortress_id: 6,
            item: 0x0A0B,
            count: 5,
        };
        let wire = [6, 0, 0, 0, 0x0B, 0x0A, 0, 0, 5, 0];
        done(16, &wire, SiegeDone::ForgeCollected(collected.clone()));
        done(20, &wire, SiegeDone::TrainingCollected(collected));
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The counter of the cave is
    /// there only while it is open.
    #[test]
    fn the_answers_about_the_greeting_the_points_and_the_cave() {
        let greeting = SiegeDone::Greeting {
            fortress_id: 6,
            text: "Hi".to_owned(),
        };
        done(25, b"\x06\0\0\0\x02\0Hi", greeting);
        let row = GuildGpHistoryEntry {
            timestamp: 1_700_000_000,
            member_name: "Kong".to_owned(),
            gp: 3000,
            reason: 2,
        };
        let history = SiegeDone::PointHistory { rows: vec![row] };
        let wire = [
            &[1, 0, 0xF1, 0x53, 0x65][..],
            b"\x04\0Kong",
            &[0xB8, 0x0B, 0, 0, 2],
        ];
        done(27, &wire.concat(), history);
        let cave = |created, open, counter, entry| SiegeDone::Cave {
            created,
            open,
            counter,
            entry,
        };
        done(29, &[1, 1, 2, 1], cave(1, 1, Some(2), 1));
        done(29, &[0, 0, 0], cave(0, 0, None, 0));
    }
}
