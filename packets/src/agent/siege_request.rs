//! What a player asks of a fortress (`0x705E`).
//!
//! Idea: one request carries all that the windows of a fortress do: the tax, the helpers, the
//! application for the war, the structures, the forge and the trainer, the gate, the greeting,
//! the blessing and the cave. It is a `u32` target, a `u8` kind and the fields of that kind. All
//! of it is as [F OpenVSRO, e404152d5] reads it, server and client; no capture has one.

use crate::agent::inventory::LastByte;
use crate::Message;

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
}
