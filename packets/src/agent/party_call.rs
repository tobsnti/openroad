//! The leader of a party calls its members into its part of the Forgotten World, one at a time,
//! at the NPC for it. No capture has one of these: what stands here is the original's
//! [F OpenVSRO, e404152d5].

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
    /// Its account, by which a [`PartyCallRequest`] names it.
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

/// 0x751A — client → server: the leader calls a member.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct PartyCallRequest {
    pub member_id: u32,
}

/// 0x751A — server → client: the leader of the party calls the player.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct PartyCallQuestion {
    /// Goes back with the [`PartyCallAnswer`].
    pub call_id: u32,
    /// The account of the leader.
    pub caller_id: u32,
    /// From a yes to the teleport.
    pub seconds: u32,
    pub caller_name: String,
}

/// 0xB51A — server → client: why the member is not called. A call that goes out has no answer.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct PartyCallFailure {
    pub result: u8,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

/// 0x751C — client → server: the answer to a [`PartyCallQuestion`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct PartyCallAnswer {
    pub call_id: u32,
    /// The account of who answers.
    pub member_id: u32,
    /// 1 yes, 0 no.
    pub accept: u8,
}

/// 0xB51C — server → client: the answer to a yes. A no has none.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum PartyCallAnswerAck {
    #[sro_packet(value = 1)]
    Goes,
    #[sro_packet(value = 2)]
    Refused { code: u16 },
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

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn who_is_called_hears_the_name_of_the_leader() {
        let question = PartyCallQuestion {
            call_id: 7,
            caller_id: 21,
            seconds: 5,
            caller_name: "Ada".into(),
        };
        let wire = [7, 0, 0, 0, 21, 0, 0, 0, 5, 0, 0, 0, 3, 0, b'A', b'd', b'a'];
        assert_eq!(decode_exact_as(&wire), Ok(question));
        let yes = PartyCallAnswer {
            call_id: 7,
            member_id: 22,
            accept: 1,
        };
        assert_eq!(decode_exact_as(&[7, 0, 0, 0, 22, 0, 0, 0, 1]), Ok(yes));
        assert_eq!(decode_exact_as(&[1]), Ok(PartyCallAnswerAck::Goes));
    }
}
