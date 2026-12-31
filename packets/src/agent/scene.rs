//! A scene: a little film that the client plays in the world, with the character in it.
//!
//! No capture has one of these. What stands here is the original's
//! [F OpenVSRO, e404152d5].

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// 0x3CA2 — server → client: the scene `name` begins, one of the files in `script/q_script` of
/// the user's Media, without its `.txt` and in upper or lower case.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct QuestScene {
    pub name: String,
    /// For how long the server lets nobody strike the character. The scene itself ends as its
    /// file says.
    pub seconds: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::decode_exact_as;

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_scene_has_a_name_and_a_time() {
        let scene = QuestScene {
            name: "ROC".into(),
            seconds: 12,
        };
        let wire = [3, 0, b'R', b'O', b'C', 12, 0, 0, 0];
        assert_eq!(decode_exact_as(&wire), Ok(scene));
    }
}
