//! The way out of a part of the Forgotten World, at the NPC for it. No capture has one: what
//! stands here is the original's [F OpenVSRO, e404152d5].

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// 0x751D — client → server: the way out, at its NPC.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct WorldExitRequest {
    pub npc_unique_id: u32,
}

/// 0xB51D — server → client: the answer to a [`WorldExitRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum WorldExitResponse {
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
    fn who_does_not_get_out_is_told_why() {
        let refused = WorldExitResponse::Refused { code: 0x1C10 };
        assert_eq!(decode_exact_as(&[2, 0x10, 0x1C]), Ok(refused));
        assert_eq!(decode_exact_as(&[1]), Ok(WorldExitResponse::Goes));
    }
}
