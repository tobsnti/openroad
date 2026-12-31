//! The leader of a party asks the NPC for it who can come into its part of the Forgotten World.
//! No capture has one: what stands here is the original's [F OpenVSRO, e404152d5].

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// 0x7519 — client → server: the leader of a party asks the NPC who of it can come.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct PartyCallListRequest {
    pub npc_unique_id: u32,
}

/// 0xB519 — server → client: the answer to a [`PartyCallListRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum PartyCallListResponse {
    #[sro_packet(value = 1)]
    Members {
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        members: Vec<CallableMember>,
    },
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// A member of the party other than its leader.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct CallableMember {
    /// Its account.
    pub member_id: u32,
    pub state: Callable,
    pub level: u8,
    /// How long it is still kept out of the other copies.
    pub minutes: u16,
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Callable {
    #[sro_packet(value = 1)]
    IsHere,
    #[sro_packet(value = 2)]
    Yes,
    #[sro_packet(value = 3)]
    No,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::decode_exact_as;

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn the_leader_sees_who_can_come() {
        let member = |member_id, state, minutes| CallableMember {
            member_id,
            state,
            level: 60,
            minutes,
        };
        let members = vec![member(21, Callable::Yes, 0), member(22, Callable::No, 299)];
        let wire = [1, 2, 21, 0, 0, 0, 2, 60, 0, 0, 22, 0, 0, 0, 3, 60, 0x2B, 1];
        let list = PartyCallListResponse::Members { members };
        assert_eq!(decode_exact_as(&wire), Ok(list));
        let refused = PartyCallListResponse::Refused { code: 0x1C34 };
        assert_eq!(decode_exact_as(&[2, 0x34, 0x1C]), Ok(refused));
    }
}
