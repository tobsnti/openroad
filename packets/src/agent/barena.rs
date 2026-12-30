//! Battle Arena: what the server tells everybody of its rounds and a player of its own part in
//! them (0x34D2), and what a player asks for (0x74D3).
//!
//! The forms 2, 3, 5, 13, 14 and 15 of 0x34D2 are captured in rounds of all four kinds, and one
//! refusal with its request [V capture, peer vSRO]. The other forms are as the original client
//! reads and the original server writes them [F OpenVSRO, e404152d5].

use crate::Message;
use bytes::{Buf, BufMut, Bytes, BytesMut};

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// Who meets whom in a round.
#[derive(
    Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub enum ArenaKind {
    /// Everybody registers alone, and the teams are drawn.
    #[sro_packet(value = 0)]
    Random,
    #[sro_packet(value = 1)]
    Party,
    #[sro_packet(value = 2)]
    Guild,
    /// Traders and hunters against thieves.
    #[sro_packet(value = 3)]
    Job,
}

/// What is played. The original has a third game, 0, which it never starts.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArenaGame {
    /// Who kills gets points, and the team with more of them wins.
    #[sro_packet(value = 1)]
    Score,
    /// The team with more flags at its poles wins.
    #[sro_packet(value = 2)]
    Flag,
}

impl ArenaGame {
    pub const ALL: [Self; 2] = [Self::Score, Self::Flag];

    /// Its bit in a set of games, as in [`ArenaUpdate::Opens`].
    pub const fn bit(self) -> u16 {
        match self {
            Self::Score => 0x20,
            Self::Flag => 0x40,
        }
    }
}

/// What the manager of the arena says of the rounds to who clicks on it, a u16 in 0xB045
/// [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArenaOffer {
    /// There is no round that one could register for.
    #[default]
    None,
    /// The player is registered and can take that back.
    Registered,
    /// Players may register for one of the `games` ([`ArenaGame::bit`]) of a round.
    Open { kind: ArenaKind, games: u16 },
}

impl ArenaOffer {
    const REGISTERED: u16 = 0x8000;
    const KINDS: [ArenaKind; 4] = [
        ArenaKind::Random,
        ArenaKind::Party,
        ArenaKind::Guild,
        ArenaKind::Job,
    ];

    pub fn word(self) -> u16 {
        match self {
            Self::None => Self::KINDS.len() as u16,
            Self::Registered => Self::REGISTERED,
            Self::Open { kind, games } => kind as u16 | games,
        }
    }

    pub fn from_word(word: u16) -> Self {
        if word & Self::REGISTERED != 0 {
            return Self::Registered;
        }
        let kind = Self::KINDS.get(usize::from(word & 0x0F));
        kind.map_or(Self::None, |kind| Self::Open {
            kind: *kind,
            games: word & 0xF0,
        })
    }
}

/// One of the two teams, by the gate it comes in at.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArenaSide {
    #[sro_packet(value = 0)]
    A,
    #[sro_packet(value = 1)]
    B,
}

impl ArenaSide {
    /// Its byte in the records of a character (0x3013, 0x3015), [`Self::NONE`] for who is in
    /// no team.
    pub const fn byte(side: Option<Self>) -> u8 {
        match side {
            Some(Self::A) => 0,
            Some(Self::B) => 1,
            None => Self::NONE,
        }
    }

    pub const fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(Self::A),
            1 => Some(Self::B),
            _ => None,
        }
    }

    const NONE: u8 = 0xFF;
}

/// How a fight ended for the player.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArenaOutcome {
    #[sro_packet(value = 1)]
    Won,
    #[sro_packet(value = 2)]
    Lost,
    #[sro_packet(value = 3)]
    Drawn,
}

/// 0x34D2 — server → client. What has a `kind` everybody in the game is told, the rest only
/// who takes part.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ArenaUpdate {
    /// Players may register from now on, for the `games` ([`ArenaGame::bit`]).
    #[sro_packet(value = 2)]
    Opens { kind: ArenaKind, games: u16 },
    /// Nobody may register any more. The last field is 0, as in the next two.
    #[sro_packet(value = 3)]
    Shuts { kind: ArenaKind, unused: u16 },
    /// The teams come into the arena.
    #[sro_packet(value = 4)]
    Gathers { kind: ArenaKind, game: ArenaGame },
    /// The round is over, and everybody has left the arena.
    #[sro_packet(value = 5)]
    Ends { kind: ArenaKind },
    /// The fight begins and takes this long.
    #[sro_packet(value = 8)]
    Fights { length_ms: u32 },
    /// The fight is over, and this is what the player has of it.
    #[sro_packet(value = 9)]
    Rewards {
        kind: ArenaKind,
        outcome: ArenaOutcome,
        coins: u8,
        skill_exp: u32,
    },
    #[sro_packet(value = 13)]
    InFiveMinutes { kind: ArenaKind, unused: u16 },
    #[sro_packet(value = 14)]
    InOneMinute { kind: ArenaKind, unused: u16 },
    /// Players may still register: every ten minutes since [`Self::Opens`].
    #[sro_packet(value = 15)]
    StaysOpen { kind: ArenaKind, games: u16 },
    #[sro_packet(value = 255)]
    Notice { notice: ArenaNotice },
}

/// What [`ArenaUpdate::Notice`] says.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ArenaNotice {
    #[sro_packet(value = 0)]
    Registration { change: ArenaRegistration },
    /// There is nothing to cancel, or the request made no sense. The original client says
    /// nothing to it.
    #[sro_packet(value = 1)]
    Refused,
    #[sro_packet(value = 2)]
    AlreadyRegistered,
    #[sro_packet(value = 3)]
    NotRegistered,
    /// Nobody may register now, or not for this game.
    #[sro_packet(value = 4)]
    Shut,
    /// It never had level 20.
    #[sro_packet(value = 5)]
    LevelTooLow,
    /// Too few have registered.
    #[sro_packet(value = 6)]
    TooFew,
    /// It could not be brought into the arena.
    #[sro_packet(value = 8)]
    CannotEnter,
    /// It is dead, not in a town, rides, trades or wears a cape.
    #[sro_packet(value = 9)]
    Busy,
    /// Only the leader of a party registers it.
    #[sro_packet(value = 11)]
    NoLeader,
    /// Only the master of a guild registers its members.
    #[sro_packet(value = 12)]
    NoMaster,
    /// It wears the suit of a job where it may not, or none where it has to.
    #[sro_packet(value = 13)]
    WrongSuit,
    /// The original client says nothing to this one and the next.
    #[sro_packet(value = 14)]
    PartyTooSmall,
    #[sro_packet(value = 15)]
    GuildTooSmall,
    /// The points the player got for a kill.
    #[sro_packet(value = 0x40)]
    Points { points: u32 },
    /// The points of the two teams, and who has most of them, the best first.
    #[sro_packet(value = 0x41)]
    Score {
        a: u32,
        b: u32,
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        best: Vec<ArenaRank>,
    },
    /// One of the player's own team has got a flag.
    #[sro_packet(value = 0x80)]
    FlagTaken { by: String },
    #[sro_packet(value = 0x81)]
    FoeTookFlag,
    /// The player begins to take or to place a flag, which holds it for five seconds.
    #[sro_packet(value = 0x82)]
    AtFlagpole,
    #[sro_packet(value = 0x83)]
    FlagDropped,
    #[sro_packet(value = 0x84)]
    FlagPlaced { side: ArenaSide, by: String },
    /// Another player is taking that flag already.
    #[sro_packet(value = 0x85)]
    FlagIsTaken,
    /// Another player is placing a flag there already.
    #[sro_packet(value = 0x86)]
    FlagIsPlaced,
    /// Something is between the player and the flag on the ground.
    #[sro_packet(value = 0x87)]
    FlagOutOfReach,
    /// As [`Self::Score`], in the game for flags.
    #[sro_packet(value = 0x88)]
    FlagScore { a: u32, b: u32 },
    #[sro_packet(value = 0x89)]
    HasFlag,
    /// How long the fight takes and how much of that is over.
    #[sro_packet(value = 0xF0)]
    Clock {
        length_ms: u32,
        elapsed_ms: u32,
        kind: ArenaKind,
        game: ArenaGame,
    },
    /// The player gets up at the gate of its team in ten seconds.
    #[sro_packet(value = 0xF1)]
    BackToGate,
    /// There is no place in its bag for its coins.
    #[sro_packet(value = 0xF2)]
    BagFull,
}

/// What became of a request.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ArenaRegistration {
    #[sro_packet(value = 1)]
    Registered { kind: ArenaKind },
    #[sro_packet(value = 2)]
    Canceled { kind: ArenaKind },
}

/// One of the best in the game for points.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq, Eq)]
pub struct ArenaRank {
    /// The [`ArenaSide::byte`] of its team. Who left the game has none, and no name.
    pub team: u8,
    pub name: String,
    pub points: u32,
}

/// 0x74D3 — client → server.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum ArenaRequest {
    /// 1: the player registers itself, its party or its guild. For a guild its master names the
    /// `members` that fight, by their ids in the store.
    Register {
        kind: ArenaKind,
        game: ArenaGame,
        members: Vec<u32>,
    },
    /// 2: it takes that back.
    Cancel,
}

impl ArenaRequest {
    /// The most members of a guild that may fight.
    pub const MOST_MEMBERS: usize = 16;
}

/// No count comes ahead of the members: they take the rest of the frame.
impl TryFrom<Bytes> for ArenaRequest {
    type Error = SerializationError;

    fn try_from(body: Bytes) -> Result<Self, Self::Error> {
        let mut reader = body.reader();
        match u8::read_from(&mut reader)? {
            1 => {
                let kind = ArenaKind::read_from(&mut reader)?;
                let game = ArenaGame::read_from(&mut reader)?;
                let mut members = Vec::new();
                while reader.get_ref().has_remaining() {
                    if members.len() == Self::MOST_MEMBERS {
                        return Err(SerializationError::TooManyEntries {
                            list: "members",
                            max: Self::MOST_MEMBERS,
                        });
                    }
                    members.push(u32::read_from(&mut reader)?);
                }
                Ok(Self::Register {
                    kind,
                    game,
                    members,
                })
            }
            2 => Ok(Self::Cancel),
            other => Err(SerializationError::UnknownVariation(
                other as usize,
                "ArenaRequest",
            )),
        }
    }
}

impl From<ArenaRequest> for Bytes {
    fn from(request: ArenaRequest) -> Self {
        let mut body = BytesMut::new();
        match request {
            ArenaRequest::Register {
                kind,
                game,
                members,
            } => {
                body.put_u8(1);
                kind.serialize_to(&mut body);
                game.serialize_to(&mut body);
                for member in members {
                    body.put_u32_le(member);
                }
            }
            ArenaRequest::Cancel => body.put_u8(2),
        }
        body.freeze()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::both_ways;

    /// Rounds of all four kinds in `packet_dump/0x34d2.log`, all for flags. `0F 03` comes with
    /// and without its games there [V capture, peer vSRO].
    #[test]
    fn the_captured_rounds_round_trip() {
        let games = ArenaGame::Flag.bit();
        let unused = 0;
        let kind = ArenaKind::Random;
        both_ways(ArenaUpdate::Opens { kind, games }, &[2, 0, 0x40, 0]);
        both_ways(ArenaUpdate::Shuts { kind, unused }, &[3, 0, 0, 0]);
        both_ways(ArenaUpdate::InFiveMinutes { kind, unused }, &[13, 0, 0, 0]);
        both_ways(ArenaUpdate::InOneMinute { kind, unused }, &[14, 0, 0, 0]);
        both_ways(ArenaUpdate::Ends { kind }, &[5, 0]);
        let kind = ArenaKind::Party;
        both_ways(ArenaUpdate::StaysOpen { kind, games }, &[15, 1, 0x40, 0]);
        let kind = ArenaKind::Guild;
        both_ways(ArenaUpdate::Opens { kind, games }, &[2, 2, 0x40, 0]);
        let (kind, games) = (ArenaKind::Job, 0);
        both_ways(ArenaUpdate::StaysOpen { kind, games }, &[15, 3, 0, 0]);
    }

    /// The answer to a player who canceled without being registered [V capture, peer vSRO].
    #[test]
    fn the_captured_refusal_round_trips() {
        both_ways(ArenaRequest::Cancel, &[2]);
        let notice = ArenaNotice::Refused;
        both_ways(ArenaUpdate::Notice { notice }, &[0xFF, 1]);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_fight_goes_from_its_gates_to_its_rewards() {
        let (kind, game) = (ArenaKind::Random, ArenaGame::Score);
        both_ways(ArenaUpdate::Gathers { kind, game }, &[4, 0, 1]);
        let length_ms = 300_000;
        both_ways(ArenaUpdate::Fights { length_ms }, &[8, 0xE0, 0x93, 4, 0]);
        let outcome = ArenaOutcome::Drawn;
        both_ways(
            ArenaUpdate::Rewards {
                kind,
                outcome,
                coins: 5,
                skill_exp: 0x1234,
            },
            &[9, 0, 3, 5, 0x34, 0x12, 0, 0],
        );
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_player_is_told_of_its_own_part() {
        fn told(notice: ArenaNotice, body: &'static [u8]) {
            both_ways(ArenaUpdate::Notice { notice }, body);
        }
        let (kind, game) = (ArenaKind::Job, ArenaGame::Flag);
        let change = ArenaRegistration::Canceled { kind };
        told(ArenaNotice::Registration { change }, &[0xFF, 0, 2, 3]);
        told(ArenaNotice::BagFull, &[0xFF, 0xF2]);
        let points = 6;
        told(ArenaNotice::Points { points }, &[0xFF, 0x40, 6, 0, 0, 0]);
        let best = ArenaRank {
            team: ArenaSide::byte(Some(ArenaSide::B)),
            name: "Ab".into(),
            points,
        };
        let score = ArenaNotice::Score {
            a: 1,
            b: 2,
            best: vec![best],
        };
        let body = &[
            0xFF, 0x41, 1, 0, 0, 0, 2, 0, 0, 0, 1, 1, 2, 0, b'A', b'b', 6, 0, 0, 0,
        ];
        told(score, body);
        let (side, by) = (ArenaSide::A, "Ab".to_string());
        told(
            ArenaNotice::FlagPlaced { side, by },
            &[0xFF, 0x84, 0, 2, 0, b'A', b'b'],
        );
        let clock = ArenaNotice::Clock {
            length_ms: 3,
            elapsed_ms: 2,
            kind,
            game,
        };
        told(clock, &[0xFF, 0xF0, 3, 0, 0, 0, 2, 0, 0, 0, 3, 2]);
    }

    /// The master of a guild names who fights, up to 16. Witness: OpenVSRO alone,
    /// `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_player_registers() {
        let request = |kind, members| ArenaRequest::Register {
            kind,
            game: ArenaGame::Score,
            members,
        };
        both_ways(request(ArenaKind::Random, Vec::new()), &[1, 0, 1]);
        both_ways(
            request(ArenaKind::Guild, vec![7, 0x0102]),
            &[1, 2, 1, 7, 0, 0, 0, 2, 1, 0, 0],
        );
        let named = |members| Bytes::from(request(ArenaKind::Guild, vec![7; members]));
        assert!(ArenaRequest::try_from(named(16)).is_ok());
        assert!(ArenaRequest::try_from(named(17)).is_err());
        assert!(ArenaRequest::try_from(named(1).slice(..5)).is_err());
    }
}
