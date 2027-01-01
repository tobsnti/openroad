//! What becomes of something that a world has set up.
//!
//! No capture has it. What stands here is the original's [F OpenVSRO, e404152d5].

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// 0x351E — server → client: `unique_id` has changed.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct StructureUpdate {
    pub unique_id: u32,
    pub change: StructureChange,
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructureChange {
    /// A [`Door`](crate::agent::entity_spawn::SpawnKind::Door) opens or shuts.
    #[sro_packet(value = 16)]
    Door { is_open: bool },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::decode_exact_as;

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_door_opens_and_shuts() {
        let door = |is_open| StructureUpdate {
            unique_id: 7,
            change: StructureChange::Door { is_open },
        };
        assert_eq!(decode_exact_as(&[7, 0, 0, 0, 16, 1]), Ok(door(true)));
        assert_eq!(decode_exact_as(&[7, 0, 0, 0, 16, 0]), Ok(door(false)));
    }
}
