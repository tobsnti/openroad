//! Guild war and siege authority: the war from its declaration (0x7110) to its
//! end (0x7112) and the prize (0x7113, 0x7114), the wars a guild has (0x3109),
//! who is at war in the eyes of all others (0x30EF), and the siege-authority
//! update 0x70FF.
//!
//! Idea: a war is one record, [`GuildWar`]. The whole list comes as the
//! character enters the world, and what happens after that comes as kinds of
//! [`GuildUpdate`](crate::agent::guild::GuildUpdate). The question to the other
//! guild's master is a kind of 0x3080 with the body of the declaration.
//!
//! The layouts are read from the original's builders and readers
//! [V original client]; what the fields mean is [F OpenVSRO, e404152d5]. No
//! capture has a war.

use std::io::Read;

use crate::Message;
use byteorder::ReadBytesExt;
use bytes::{BufMut, BytesMut};

use crate::agent::guild::guild_op_ack;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// The points that win a war at once, by [`GuildWarTerms::goal`]. The first is
/// no goal [F OpenVSRO, e404152d5].
pub const GUILD_WAR_GOALS: [u32; 8] =
    [0, 5_000, 10_000, 50_000, 100_000, 150_000, 250_000, 300_000];

/// The most a side lays down [F OpenVSRO, e404152d5].
pub const GUILD_WAR_MAX_STAKE: u32 = 500_000_000;

/// [`GuildWarTerms::period`] and [`GuildWar::seconds_left`] of a war without an
/// end.
pub const GUILD_WAR_ENDLESS: u32 = 0x7FFF_FFFF;

/// Nobody has a prize to fetch ([`GuildWarRewardAck`], [`GuildWarPrizeAck`]). The
/// original has a window of its own for it.
pub const GUILD_WAR_NO_COMPENSATION: u16 = 0x4C45;

/// 0x30EF — server → client: whether the guild fights any other. It goes to all
/// who see a member, as its first war begins and its last one ends. Who comes
/// into sight later has it in its spawn record, as
/// [`EntityGuild::at_peace`](crate::agent::guild::EntityGuild).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildRelationUpdate {
    /// 0 for a guild at war, 1 for one at peace.
    pub at_peace: u8,
    pub guild_id: u32,
}

/// 0x70FF — client → server: give a member of the guild a post in the war for a fortress, or take
/// it away. Body `b4 b1` [V original builder]; what the two are is [F OpenVSRO, e404152d5]. Only
/// the master can, and not while the guild is in a war.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct SiegeAuthorityUpdateRequest {
    /// The character id of the member.
    pub char_id: u32,
    /// The bit of the post, as in `GuildMember::fortress_position`, or 0 to take it away.
    pub authority: u8,
}

/// 0xB0FF — server → client: the answer to a [`SiegeAuthorityUpdateRequest`], to the master. `1`
/// and the post that the member has now, or `2` and a code [F OpenVSRO, e404152d5].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct SiegeAuthorityUpdateAck {
    pub result: u8,
    #[sro_packet(when = "result == 1")]
    pub post: Option<SiegePost>,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

impl SiegeAuthorityUpdateAck {
    /// The answer that tells `outcome`: 1 and the post, or 2 and the code.
    pub fn of(outcome: Result<SiegePost, u16>) -> Self {
        let (post, error_code) = match outcome {
            Ok(post) => (Some(post), None),
            Err(code) => (None, Some(code)),
        };
        Self {
            result: if post.is_some() { 1 } else { 2 },
            post,
            error_code,
        }
    }
}

/// A post in the war of a guild.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SiegePost {
    pub guild_id: u32,
    pub char_id: u32,
    /// 0 when the post was taken away.
    pub authority: u8,
}

/// 0x3103 — server → client: a character's post in the war has changed, to all around it
/// [F OpenVSRO, e404152d5]. The client reads the guild id and does not use it.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct SiegeAuthorityUpdate {
    pub guild_id: u32,
    /// The name of the character.
    pub name: String,
    /// 0 when the post was taken away.
    pub authority: u8,
}

/// 0x7110 — client → server: declare a war. The server asks the other guild's
/// master, and answers only a refusal (0xB110).
///
/// The question is a 0x3080 of kind 10 with this body behind the asker's unique
/// id. The original client also reads it as a packet of its own, which opens the
/// same window [V original handler]; no server is known to send that.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq, Eq)]
pub struct GuildWarStartRequest {
    /// The guild to fight; in the question the one that asks.
    pub guild: String,
    pub terms: GuildWarTerms,
}

/// What a war is about, which is the same for both guilds.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq, Eq)]
pub struct GuildWarTerms {
    /// 0 from the original client. Its servers do not look at it.
    pub kind: u8,
    /// How long the war lasts, as [`Self::lasting`] packs it.
    pub period: u32,
    /// Its place in [`GUILD_WAR_GOALS`].
    pub goal: u8,
    /// The gold each of the two masters lays down.
    pub stake: u32,
}

impl GuildWarTerms {
    /// The [`Self::period`] of so many days, hours and minutes: five bits, five
    /// and six from bit 10 up.
    pub fn lasting(days: u32, hours: u32, minutes: u32) -> u32 {
        days << 10 | hours << 15 | minutes << 20
    }

    /// The seconds the war lasts, `None` if it has no end.
    pub fn seconds(&self) -> Option<u32> {
        let (days, hours, minutes) = self.parts();
        let ends = self.period < GUILD_WAR_ENDLESS;
        ends.then_some(((days * 24 + hours) * 60 + minutes) * 60)
    }

    /// Whether a client offers such a period: up to 30 days, 23 hours and 50
    /// minutes, or no end.
    pub fn is_offered(&self) -> bool {
        let (days, hours, minutes) = self.parts();
        self.period >= GUILD_WAR_ENDLESS || (days <= 30 && hours <= 23 && minutes <= 50)
    }

    fn parts(&self) -> (u32, u32, u32) {
        let part = |from: u32, bits: u32| self.period >> from & ((1 << bits) - 1);
        (part(10, 5), part(15, 5), part(20, 6))
    }
}

/// 0x7112 — client → server: the master gives a war up. The other guild wins it a
/// minute later. Only a refusal is answered (0xB112).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildWarEndRequest {
    /// [`GuildWar::war_id`].
    pub war_id: u32,
}

/// 0x7113 — client → server: the master fetches the prize of the wars its guild
/// has won.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildWarPrizeRequest {
    /// The NPC for guilds the client talks to.
    pub npc_unique_id: u32,
}

/// 0x7114 — client → server: a member asks how much there is to fetch with 0x7113.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildWarRewardRequest {
    /// The NPC for guilds the client talks to.
    pub npc_unique_id: u32,
}

guild_op_ack! {
    /// 0xB110 — the refusal of a [`GuildWarStartRequest`], or why nothing came of
    /// the question. A war that begins shows in 0x38F5.
    GuildWarStartAck when "result == 2"
}

guild_op_ack! {
    /// 0xB112 — ack for [`GuildWarEndRequest`] [V original handler].
    GuildWarEndAck when "result == 2"
}

guild_op_ack! {
    /// 0xB113 — ack for [`GuildWarPrizeRequest`] [V original handler].
    GuildWarPrizeAck when "result == 2"
}

/// 0xB114 — ack for [`GuildWarRewardRequest`] [V original handler].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildWarRewardAck {
    pub result: u8,
    /// The gold there is to fetch.
    #[sro_packet(when = "result == 1")]
    pub gold: Option<u32>,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

impl GuildWarRewardAck {
    /// The answer that tells `outcome`: 1 and the gold, or 2 and the code.
    pub fn of(outcome: Result<u32, u16>) -> Self {
        Self {
            result: if outcome.is_ok() { 1 } else { 2 },
            gold: outcome.ok(),
            error_code: outcome.err(),
        }
    }
}

/// 0x3109 — server → client: the wars of the player's guild. It comes behind the
/// guild and its union as a member enters the world, if there are any.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildWarInfo {
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub wars: Vec<GuildWarEntry>,
}

/// One entry of a [`GuildWarInfo`]: a war, or four zero bytes for one whose other
/// guild is no more.
#[derive(Clone, Debug, PartialEq)]
pub struct GuildWarEntry(pub Option<GuildWar>);

/// A war of two guilds.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildWar {
    pub war_id: u32,
    /// [`GUILD_WAR_ENDLESS`] without an end.
    pub seconds_left: u32,
    /// Its place in [`GUILD_WAR_GOALS`].
    pub goal: u8,
    /// What the winner gets, which is what both have laid down.
    pub prize: u32,
    /// The guild that declared the war, and the one that took it on.
    pub declarer: u32,
    pub defender: u32,
    pub declarer_points: u32,
    pub defender_points: u32,
    /// The name of the guild that is not the player's.
    pub enemy: String,
}

impl Deserialize for GuildWarEntry {
    fn read_from<T: Read + ReadBytesExt>(reader: &mut T) -> Result<Self, SerializationError> {
        let war_id = u32::read_from(reader)?;
        if war_id == 0 {
            return Ok(Self(None));
        }
        let war_id = war_id.to_le_bytes();
        let mut war = (&war_id[..]).chain(reader);
        GuildWar::read_from(&mut war).map(|war| Self(Some(war)))
    }
}

impl Serialize for GuildWarEntry {
    fn serialize_to(&self, buf: &mut BytesMut) {
        match &self.0 {
            Some(war) => war.serialize_to(buf),
            None => buf.put_u32_le(0),
        }
    }
}

impl ByteSize for GuildWarEntry {
    fn byte_size(&self) -> usize {
        self.0.as_ref().map_or(4, ByteSize::byte_size)
    }
}

/// A member killed one of the other guild or was killed by one, as its own guild
/// is told ([`GuildUpdate::WarKill`](crate::agent::guild::GuildUpdate)).
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildWarKill {
    /// 1 if the member killed, 2 if it was killed.
    pub side: u8,
    pub war_id: u32,
    /// What the guild of the killer gets.
    pub points: u32,
    /// The guild's own member, by its
    /// [`member_id`](crate::agent::guild::GuildMember).
    pub member_id: u32,
    /// The other one. It is empty for who wears the suit of a job, whose
    /// [`Self::alias`] stands behind it.
    pub name: String,
    #[sro_packet(when = "name.is_empty()")]
    pub alias: Option<String>,
}

impl GuildWarKill {
    pub const KILLED: u8 = 1;
    pub const DIED: u8 = 2;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::guild::GuildUpdate;
    use crate::judge::{decode_exact_as, judge, Verdict};
    use bytes::Bytes;

    /// Witness: only OpenVSRO; no capture has a war.
    #[test]
    fn a_declaration_names_the_guild_and_the_terms() {
        let wire = [
            &[5, 0][..],
            b"Rival",
            &[0, 0, 0x04, 0x20, 0, 2, 0x40, 0x42, 0x0F, 0],
        ];
        let request: GuildWarStartRequest = decode_exact_as(&wire.concat()).unwrap();
        assert_eq!(request.guild, "Rival");
        let terms = GuildWarTerms {
            kind: 0,
            period: GuildWarTerms::lasting(1, 0, 2),
            goal: 2,
            stake: 1_000_000,
        };
        assert_eq!(request.terms, terms);
        assert_eq!(terms.seconds(), Some(86_520));
    }

    #[test]
    fn a_period_is_no_longer_than_a_client_offers() {
        let terms = |period| GuildWarTerms {
            kind: 0,
            period,
            goal: 0,
            stake: 0,
        };
        let lasting = |days, hours, minutes| terms(GuildWarTerms::lasting(days, hours, minutes));
        let longest = lasting(30, 23, 50);
        assert!(longest.is_offered());
        assert_eq!(longest.seconds(), Some(2_677_800));
        assert_eq!(lasting(0, 5, 0).seconds(), Some(18_000));
        for longer in [lasting(31, 0, 0), lasting(0, 24, 0), lasting(0, 0, 51)] {
            assert!(!longer.is_offered(), "{longer:?}");
        }
        let endless = terms(GUILD_WAR_ENDLESS);
        assert!(endless.is_offered());
        assert_eq!(endless.seconds(), None);
    }

    /// A refusal ends with its code, a success with the gold.
    #[test]
    fn the_answer_about_the_prize_has_the_gold_or_a_code() {
        let gold = decode_exact_as(&[1, 0x88, 0x13, 0, 0]);
        assert_eq!(gold, Ok(GuildWarRewardAck::of(Ok(5000))));
        let none = decode_exact_as(&[2, 0x45, 0x4C]);
        let refused = GuildWarRewardAck::of(Err(GUILD_WAR_NO_COMPENSATION));
        assert_eq!(none, Ok(refused));
    }

    /// The war 1 of the guilds 6 and 7, and the guild that hears of it is told
    /// the name "AB".
    const WAR: &[u8] = &[
        1, 0, 0, 0, 0x3C, 0, 0, 0, 3, 4, 0, 0, 0, 6, 0, 0, 0, 7, 0, 0, 0, 8, 0, 0, 0, 9, 0, 0, 0,
        2, 0, b'A', b'B',
    ];

    fn war() -> GuildWar {
        GuildWar {
            war_id: 1,
            seconds_left: 60,
            goal: 3,
            prize: 4,
            declarer: 6,
            defender: 7,
            declarer_points: 8,
            defender_points: 9,
            enemy: "AB".into(),
        }
    }

    /// The list can have an entry of nothing but four zero bytes, and the war
    /// behind it is still read. Witness: only OpenVSRO; no capture has a war.
    #[test]
    fn the_wars_of_a_guild_come_in_one_list() {
        let wire = [&[2, 0, 0, 0, 0][..], WAR].concat();
        let wars = vec![GuildWarEntry(None), GuildWarEntry(Some(war()))];
        assert_eq!(decode_exact_as(&wire), Ok(GuildWarInfo { wars }));
        assert_eq!(judge(0x3109, &[0]), Verdict::Exact);
        assert_eq!(judge(0x3109, &[1, 1, 0, 0, 0]), Verdict::Error);
        assert_eq!(judge(0x3109, &[1, 0, 0, 0, 0, 0xFF]), Verdict::Short(1));
    }

    /// Witness: only OpenVSRO; no capture has a war.
    #[test]
    fn a_guild_hears_what_happens_in_a_war() {
        let began = GuildUpdate::WarBegan { war: war() };
        assert_eq!(decode_exact_as(&[&[25][..], WAR].concat()), Ok(began));

        let ends = |wire: &[u8], update| assert_eq!(decode_exact_as(wire), Ok(update));
        ends(&[26, 1, 0, 0, 0], GuildUpdate::WarGivenUp { war_id: 1 });
        ends(&[27, 1, 0, 0, 0], GuildUpdate::WarYielded { war_id: 1 });
        let (war_id, winner) = (1, 7);
        ends(
            &[28, 1, 0, 0, 0, 7, 0, 0, 0],
            GuildUpdate::WarOver { war_id, winner },
        );
        let seconds_left = 60;
        ends(
            &[31, 1, 0, 0, 0, 60, 0, 0, 0],
            GuildUpdate::WarTime {
                war_id,
                seconds_left,
            },
        );
    }

    /// Who wears the suit of a job is named by its alias behind an empty name.
    /// Witness: only OpenVSRO; no capture has a war.
    #[test]
    fn a_kill_names_the_other_side() {
        let kill = |side, name: &str, alias: Option<&str>| GuildUpdate::WarKill {
            kill: GuildWarKill {
                side,
                war_id: 1,
                points: 100,
                member_id: 5,
                name: name.into(),
                alias: alias.map(Into::into),
            },
        };
        let wire = |side: u8, tail: &[u8]| {
            let head = [29, side, 1, 0, 0, 0, 100, 0, 0, 0, 5, 0, 0, 0];
            [&head[..], tail].concat()
        };
        let killed = wire(GuildWarKill::KILLED, b"\x04\0Kiro");
        assert_eq!(decode_exact_as(&killed), Ok(kill(1, "Kiro", None)));
        let died = wire(GuildWarKill::DIED, b"\0\0\x03\0Fox");
        assert_eq!(decode_exact_as(&died), Ok(kill(2, "", Some("Fox"))));
    }

    /// The question to the other master has the terms behind the name of the
    /// guild that asks. Witness: only OpenVSRO; no capture has a war.
    #[test]
    fn a_war_is_asked_for_with_its_terms() {
        use crate::agent::ingame::{InvitePetition, PETITION_GUILD_WAR};
        let head = [10, 0x2A, 0, 0, 0, 6, 0];
        let terms = [0, 0xFF, 0xFF, 0xFF, 0x7F, 1, 0x10, 0x27, 0, 0];
        let wire = [&head[..], b"Wolves", &terms].concat();
        let petition: InvitePetition = decode_exact_as(&wire).unwrap();
        let declared = GuildWarStartRequest {
            guild: "Wolves".into(),
            terms: GuildWarTerms {
                kind: 0,
                period: GUILD_WAR_ENDLESS,
                goal: 1,
                stake: 10_000,
            },
        };
        let expected = InvitePetition {
            war: Some(declared),
            ..InvitePetition::new(PETITION_GUILD_WAR, 0x2A)
        };
        assert_eq!(petition, expected);
        assert!(Bytes::from(petition).len() == wire.len());
    }

    /// Witness: the request is the five zeros of a probe of ours, `admin6/c2s/0x70ff.log`, that a
    /// vSRO server answered; the member and the bit are OpenVSRO, `[F OpenVSRO, e404152d5]`.
    #[test]
    fn a_post_in_the_war_is_a_member_and_a_bit() {
        let probe = SiegeAuthorityUpdateRequest {
            char_id: 0,
            authority: 0,
        };
        assert_eq!(decode_exact_as(&[0, 0, 0, 0, 0]), Ok(probe));
        let request = SiegeAuthorityUpdateRequest {
            char_id: 0x1234,
            authority: 4,
        };
        assert_eq!(decode_exact_as(&[0x34, 0x12, 0, 0, 4]), Ok(request));
    }

    /// Witness: a vSRO server, `admin6/0xb0ff.log`: the refusal `02 0D 4C` of that probe, for a
    /// character without a guild. The post is OpenVSRO, `[F OpenVSRO, e404152d5]`.
    #[test]
    fn the_answer_to_a_post_names_the_guild_and_the_member() {
        let refused = SiegeAuthorityUpdateAck {
            result: 2,
            post: None,
            error_code: Some(0x4C0D),
        };
        assert_eq!(decode_exact_as(&[2, 0x0D, 0x4C]), Ok(refused));
        let post = SiegePost {
            guild_id: 7,
            char_id: 0x1234,
            authority: 4,
        };
        let granted = SiegeAuthorityUpdateAck {
            result: 1,
            post: Some(post),
            error_code: None,
        };
        let wire = [1, 7, 0, 0, 0, 0x34, 0x12, 0, 0, 4];
        assert_eq!(decode_exact_as(&wire), Ok(granted));
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn those_around_a_member_hear_the_name() {
        let update = SiegeAuthorityUpdate {
            guild_id: 7,
            name: "Kong".to_owned(),
            authority: 4,
        };
        assert_eq!(decode_exact_as(b"\x07\0\0\0\x04\0Kong\x04"), Ok(update));
    }
}
