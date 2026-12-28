//! What a client hears of the fortresses and the war for them (`0x385F`).
//!
//! Idea: the packet is a `u8` kind with a body of its own. The original's client has a body for
//! each of the kinds 0 to 22 and 49 to 52 and passes over the others [V original handler]. Our
//! capture is from peace and has the kinds 0 and 52. What it cannot show, the fields of a
//! fortress that somebody holds and the kinds of the war, is as [F OpenVSRO, e404152d5] sends
//! it.

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// 0x385F — server → client: something about the fortresses.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum SiegeUpdate {
    /// All of them, for a character that comes into the world.
    #[sro_packet(value = 0)]
    Fortresses {
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        fortresses: Vec<FortressStatus>,
        /// What is on now, a bit each: 1 the war, 2 the applications for it, 4 the taxes.
        phases: u8,
        /// The one that the player's guild holds or has applied for, 0 without one.
        own_fortress: u32,
    },
    /// A guild has taken a fortress.
    #[sro_packet(value = 8)]
    Taken {
        fortress_id: u32,
        guild: String,
        master: String,
        greeting: String,
        guild_id: u32,
        crest: u32,
        union_id: u32,
        union_crest: u32,
    },
    /// The hearer has another rank in the war, or one of its side has.
    #[sro_packet(value = 14)]
    Rank { gained: SiegeRank },
    /// What the player did in this war.
    #[sro_packet(value = 17)]
    Score {
        fortress_id: u32,
        kills: u32,
        deaths: u32,
    },
    /// Nobody can apply for the next war any more.
    #[sro_packet(value = 52)]
    ApplicationsEnded,
    /// Every other kind.
    #[sro_packet(other)]
    Other { kind: u8 },
}

/// One fortress, 28 bytes while nobody holds it. Its name is not here but in the client's
/// `siegefortress.txt`.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq, Eq)]
pub struct FortressStatus {
    /// The id in `siegefortress.txt`.
    pub fortress_id: u32,
    /// The guild that holds it, empty for nobody, and 0 in the numbers.
    pub guild: String,
    pub guild_id: u32,
    pub master: String,
    /// What the guild has to say to those who come in.
    pub greeting: String,
    pub crest: u32,
    pub union_id: u32,
    pub union_crest: u32,
    /// For how many seconds more no attacker gets in, after it has fallen in this war.
    pub closed_for: Option<u32>,
    /// For how many seconds more its heart cannot be struck, after its towers have fallen.
    pub heart_guarded_for: Option<u32>,
}

/// A rank that a character has gained in the war, by its kills.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct SiegeRank {
    /// 1 if it is the hearer's own.
    pub own: u8,
    #[sro_packet(when = "own == 0")]
    pub name: Option<String>,
    /// The rank in `siegefortressbattlerank.txt`.
    pub rank: u8,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::decode_exact_as;

    /// Every byte of `wire` is read as `update`, which writes it again.
    #[track_caller]
    fn check(wire: &[u8], update: SiegeUpdate) {
        assert_eq!(decode_exact_as(wire), Ok(update));
    }

    /// Witness: a vSRO server, `0x385f.log`: 91 bytes. Later ones end in five zeros.
    #[test]
    fn nobody_holds_a_fortress_in_the_capture() {
        let record = |id: u8| [&[id][..], &[0; 27]].concat();
        let records = [1, 3, 6].map(record).concat();
        let wire = [&[0, 3][..], &records, &[2, 0, 0, 0, 0]].concat();
        let fortresses = [1, 3, 6].map(|fortress_id| FortressStatus {
            fortress_id,
            ..FortressStatus::default()
        });
        let list = SiegeUpdate::Fortresses {
            fortresses: fortresses.to_vec(),
            phases: 2,
            own_fortress: 0,
        };
        check(&wire, list);
    }

    /// Witness: a vSRO server, `0x385f.log`: the one byte, on the full hour.
    #[test]
    fn the_applications_end_with_one_byte() {
        check(&[52], SiegeUpdate::ApplicationsEnded);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The order is that of the
    /// original's reader [V original handler].
    #[test]
    fn a_fortress_names_who_holds_it() {
        let held = FortressStatus {
            fortress_id: 6,
            guild: "Reds".to_owned(),
            guild_id: 0x11,
            master: "Kong".to_owned(),
            greeting: "Hi".to_owned(),
            crest: 0x22,
            union_id: 0x33,
            union_crest: 0x44,
            closed_for: Some(300),
            heart_guarded_for: Some(180),
        };
        let list = SiegeUpdate::Fortresses {
            fortresses: vec![held],
            phases: 1,
            own_fortress: 6,
        };
        let texts = b"\x04\0Reds\x11\0\0\0\x04\0Kong\x02\0Hi";
        let wire = [
            &[0, 1, 6, 0, 0, 0][..],
            texts,
            &[0x22, 0, 0, 0, 0x33, 0, 0, 0, 0x44, 0, 0, 0],
            &[1, 0x2C, 1, 0, 0, 1, 180, 0, 0, 0],
            &[1, 6, 0, 0, 0],
        ];
        check(&wire.concat(), list);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_fortress_that_is_taken_names_who_took_it() {
        let taken = SiegeUpdate::Taken {
            fortress_id: 6,
            guild: "Reds".to_owned(),
            master: "Kong".to_owned(),
            greeting: String::new(),
            guild_id: 0x11,
            crest: 0x22,
            union_id: 0x33,
            union_crest: 0x44,
        };
        let numbers = [0x11, 0, 0, 0, 0x22, 0, 0, 0, 0x33, 0, 0, 0, 0x44, 0, 0, 0];
        let texts = b"\x04\0Reds\x04\0Kong\0\0";
        check(&[&[8, 6, 0, 0, 0][..], texts, &numbers].concat(), taken);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. That the name is there
    /// only behind a 0 is [V original handler].
    #[test]
    fn a_rank_names_whoever_is_not_the_hearer() {
        let rank = |own, name: Option<&str>, rank| SiegeUpdate::Rank {
            gained: SiegeRank {
                own,
                name: name.map(str::to_owned),
                rank,
            },
        };
        check(b"\x0E\0\x04\0Hero\x06", rank(0, Some("Hero"), 6));
        check(&[14, 1, 2], rank(1, None, 2));
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_score_is_the_kills_and_the_deaths() {
        let score = SiegeUpdate::Score {
            fortress_id: 1,
            kills: 42,
            deaths: 7,
        };
        check(&[17, 1, 0, 0, 0, 42, 0, 0, 0, 7, 0, 0, 0], score);
    }
}
