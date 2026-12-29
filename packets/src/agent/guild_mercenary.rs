//! What the mercenaries of a guild are good at (0x7259/0xB259). How they are called and let go
//! stands elsewhere: a scroll calls them, and `pet.rs` has the 0x725A.
//!
//! Idea: the guild may give all its mercenaries two of four abilities, each a bit of
//! [`GuildData::mercenary_attr`](crate::agent::guild::GuildData::mercenary_attr).

use sro_macro::{ByteSize, Deserialize, SerializationError, Serialize};
use sro_macro_derive::*;

use crate::Message;

pub const MERCENARY_DEFENCE: u8 = 0x01;
pub const MERCENARY_ATTACK: u8 = 0x02;
pub const MERCENARY_HIT: u8 = 0x04;
pub const MERCENARY_HEALTH: u8 = 0x08;

/// 0x7259 — the guild pays for one ability more of its mercenaries, or for having none again.
/// Body `b4 b1` [V original builder].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildMercenaryAbilityRequest {
    /// The NPC for guilds the client talks to.
    pub npc_unique_id: u32,
    /// One of the bits, or 0 to take all away.
    pub ability: u8,
}

/// 0xB259 — the answer to it [V original handler]. The original's server sends it only to
/// refuse: what the mercenaries have now stands in the 0x38F5 for the whole guild
/// [F OpenVSRO, e404152d5: CGuildManager::OnMercenaryAttrPaid].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildMercenaryAbilityAck {
    pub result: u8,
    /// The bits that come on top of those the guild has, or 0 if it has none any more.
    #[sro_packet(when = "result == 1")]
    pub abilities: Option<u8>,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

impl GuildMercenaryAbilityAck {
    pub fn refused(code: u16) -> Self {
        Self {
            result: 2,
            abilities: None,
            error_code: Some(code),
        }
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;

    use super::*;

    /// Witness: the readers and the builder of the original's client.
    #[test]
    fn the_request_and_both_answers_have_the_originals_layout() {
        let request = GuildMercenaryAbilityRequest {
            npc_unique_id: 0x0102,
            ability: MERCENARY_HIT,
        };
        assert_eq!(Bytes::from(request)[..], [2, 1, 0, 0, 4]);
        let refused = GuildMercenaryAbilityAck::refused(0x4C52);
        assert_eq!(Bytes::from(refused)[..], [2, 0x52, 0x4C]);
        let given = Bytes::from_static(&[1, MERCENARY_HEALTH]);
        let given = GuildMercenaryAbilityAck::try_from(given).expect("a whole answer");
        assert_eq!(given.abilities, Some(MERCENARY_HEALTH));
    }
}
