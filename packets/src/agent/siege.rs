//! What a client hears of the fortresses and the war for them (`0x385F`).
//!
//! Idea: the packet is a `u8` kind with a body of its own. The original's client has a body for
//! each of the kinds 0 to 22 and 49 to 52 and passes over the others [V original handler]. Our
//! capture is from peace and has the kinds 0 and 52. What it cannot show, the fields of a
//! fortress that somebody holds and the kinds of the war, is as [F OpenVSRO, e404152d5] sends
//! it. All of those kinds are modelled; the rest are `Other`.

use std::io::{ErrorKind, Read};

use crate::Message;
use byteorder::{LittleEndian, ReadBytesExt};
use bytes::{BufMut, BytesMut};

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
    /// The war begins in 30 minutes. The notices of the war, 1 to 6 and 9, go to everybody.
    #[sro_packet(value = 1)]
    WarInThirtyMinutes,
    #[sro_packet(value = 2)]
    WarBegins,
    #[sro_packet(value = 3)]
    WarEndsInThirtyMinutes,
    #[sro_packet(value = 4)]
    WarEndsInTwentyMinutes,
    #[sro_packet(value = 5)]
    WarEndsInTenMinutes,
    #[sro_packet(value = 6)]
    WarEnds,
    /// A fortress has another tax rate, in percent, to everybody. A master sets it from -20 to 20.
    #[sro_packet(value = 7)]
    TaxRate { fortress_id: u32, percent: i16 },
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
    #[sro_packet(value = 9)]
    WarEndsInOneMinute,
    /// The towers that hold the seal of the heart have fallen. For 180 seconds more the heart
    /// cannot be struck. To those in the fortress.
    #[sro_packet(value = 10)]
    SealBroken { fortress_id: u32 },
    /// A structure is destroyed, or a gate opens or shuts. To those in the fortress.
    #[sro_packet(value = 11)]
    StructureChanged {
        fortress_id: u32,
        /// The unique id of the structure in the world.
        uid: u32,
        /// Its place, a number in `eventzonedata.txt`.
        place: u32,
        /// As in [`StructureStatus`].
        state: u16,
        /// The guild of a command post, behind the others.
        guild: LastName,
    },
    /// The application of the guild for the war is taken, to the guild. `side` is 0 for the
    /// attack and 1 for the defence.
    #[sro_packet(value = 12)]
    Applied { fortress_id: u32, side: u8 },
    /// The application of the guild is taken back, to the guild.
    #[sro_packet(value = 13)]
    Withdrawn { fortress_id: u32, side: u8 },
    /// The hearer has another rank in the war, or one of its side has.
    #[sro_packet(value = 14)]
    Rank { gained: SiegeRank },
    /// All structures of a fortress, to those in it: every 30 seconds in a war, and after a
    /// build.
    #[sro_packet(value = 15)]
    Structures {
        fortress_id: u32,
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        structures: Vec<StructureStatus>,
    },
    /// The guilds that defend a fortress, to those in it.
    #[sro_packet(value = 16)]
    Defenders {
        fortress_id: u32,
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        guilds: Vec<u32>,
    },
    /// What the player did in this war.
    #[sro_packet(value = 17)]
    Score {
        fortress_id: u32,
        kills: u32,
        deaths: u32,
    },
    /// The helpers that the guild of the fortress has hired, a bit each, to the guild.
    #[sro_packet(value = 18)]
    Helpers { fortress_id: u32, hired: u8 },
    /// The reward for the fortress has come, to the guild or its union.
    #[sro_packet(value = 19)]
    Rewarded,
    /// The master's bag had no room for the item of the reward, to the master.
    #[sro_packet(value = 20)]
    RewardDidNotFit {
        /// 0 from the server. The original's client shows its notice for 0 only.
        other: u8,
    },
    /// The cave of the fortress is open, to the guild or its union.
    #[sro_packet(value = 21)]
    CaveOpened,
    #[sro_packet(value = 22)]
    CaveClosed,
    /// The time for the taxes begins. It and the three kinds behind it go to everybody.
    #[sro_packet(value = 49)]
    TaxesOpen,
    #[sro_packet(value = 50)]
    TaxesClosed,
    /// Guilds can apply for the next war.
    #[sro_packet(value = 51)]
    ApplicationsOpen,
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

/// One structure of a fortress: a gate, a tower, the heart, a command post, a barricade or a
/// stand.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq, Eq)]
pub struct StructureStatus {
    /// Its place, a number in `eventzonedata.txt`.
    pub place: u32,
    /// What it is, a row of `characterdata`.
    pub ref_id: u32,
    pub hp: u32,
    /// Bit 0: destroyed. A gate has bit 1 while it is open.
    pub state: u16,
    /// The guild of a command post.
    pub guild: Option<String>,
}

/// A name that ends a body when there is one, and is left out when there is none. The fields
/// before it are the same either way, so it is read to the end of the body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LastName(pub Option<String>);

impl Deserialize for LastName {
    fn read_from<T: Read + ReadBytesExt>(reader: &mut T) -> Result<Self, SerializationError> {
        let len = match reader.read_u16::<LittleEndian>() {
            Ok(len) => len,
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(Self(None)),
            Err(e) => return Err(e.into()),
        };
        let mut bytes = vec![0; usize::from(len)];
        reader.read_exact(&mut bytes)?;
        Ok(Self(Some(String::from_utf8(bytes)?)))
    }
}

impl Serialize for LastName {
    fn serialize_to(&self, buf: &mut BytesMut) {
        if let Some(name) = &self.0 {
            (name.len() as u16).serialize_to(buf);
            buf.put_slice(name.as_bytes());
        }
    }
}

impl ByteSize for LastName {
    fn byte_size(&self) -> usize {
        self.0.as_ref().map_or(0, |name| 2 + name.len())
    }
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

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The kind is all of these.
    #[test]
    fn the_kinds_without_fields_are_one_byte() {
        let kinds = [
            (1, SiegeUpdate::WarInThirtyMinutes),
            (2, SiegeUpdate::WarBegins),
            (3, SiegeUpdate::WarEndsInThirtyMinutes),
            (4, SiegeUpdate::WarEndsInTwentyMinutes),
            (5, SiegeUpdate::WarEndsInTenMinutes),
            (6, SiegeUpdate::WarEnds),
            (9, SiegeUpdate::WarEndsInOneMinute),
            (19, SiegeUpdate::Rewarded),
            (21, SiegeUpdate::CaveOpened),
            (22, SiegeUpdate::CaveClosed),
            (49, SiegeUpdate::TaxesOpen),
            (50, SiegeUpdate::TaxesClosed),
            (51, SiegeUpdate::ApplicationsOpen),
        ];
        for (kind, update) in kinds {
            check(&[kind], update);
        }
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The rate is a signed
    /// word, as the fortress table keeps it.
    #[test]
    fn the_small_kinds_name_the_fortress_and_one_number() {
        let fortress = |kind: u8, tail: &[u8]| [&[kind, 6, 0, 0, 0][..], tail].concat();
        let rate = SiegeUpdate::TaxRate {
            fortress_id: 6,
            percent: -20,
        };
        check(&fortress(7, &[0xEC, 0xFF]), rate);
        check(
            &fortress(10, &[]),
            SiegeUpdate::SealBroken { fortress_id: 6 },
        );
        let applied = SiegeUpdate::Applied {
            fortress_id: 6,
            side: 1,
        };
        check(&fortress(12, &[1]), applied);
        let withdrawn = SiegeUpdate::Withdrawn {
            fortress_id: 6,
            side: 0,
        };
        check(&fortress(13, &[0]), withdrawn);
        let helpers = SiegeUpdate::Helpers {
            fortress_id: 6,
            hired: 3,
        };
        check(&fortress(18, &[3]), helpers);
        check(&[20, 0], SiegeUpdate::RewardDidNotFit { other: 0 });
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. Only the body that ends
    /// there says that no guild follows.
    #[test]
    fn a_command_post_names_its_guild_behind_the_state() {
        let changed = |guild: Option<&str>| SiegeUpdate::StructureChanged {
            fortress_id: 6,
            uid: 0x1234,
            place: 42,
            state: 1,
            guild: LastName(guild.map(str::to_owned)),
        };
        let wire = [11, 6, 0, 0, 0, 0x34, 0x12, 0, 0, 42, 0, 0, 0, 1, 0];
        check(&wire, changed(None));
        check(&[&wire[..], b"\x04\0Reds"].concat(), changed(Some("Reds")));
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn the_structures_of_a_fortress_name_the_guild_of_a_command_post() {
        let gate = StructureStatus {
            place: 3,
            ref_id: 0x4C4B,
            hp: 936_000,
            state: 2,
            guild: None,
        };
        let post = StructureStatus {
            place: 9,
            ref_id: 0x4D00,
            hp: 300_000,
            state: 0,
            guild: Some("Reds".to_owned()),
        };
        let list = SiegeUpdate::Structures {
            fortress_id: 1,
            structures: vec![gate, post],
        };
        let wire = [
            &[15, 1, 0, 0, 0, 2][..],
            &[3, 0, 0, 0, 0x4B, 0x4C, 0, 0, 0x40, 0x48, 0x0E, 0, 2, 0, 0],
            &[9, 0, 0, 0, 0, 0x4D, 0, 0, 0xE0, 0x93, 4, 0, 0, 0, 1],
            b"\x04\0Reds",
        ];
        check(&wire.concat(), list);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn the_defenders_are_the_ids_of_their_guilds() {
        let defenders = SiegeUpdate::Defenders {
            fortress_id: 1,
            guilds: vec![0x11, 0x22],
        };
        check(
            &[16, 1, 0, 0, 0, 2, 0x11, 0, 0, 0, 0x22, 0, 0, 0],
            defenders,
        );
    }
}
