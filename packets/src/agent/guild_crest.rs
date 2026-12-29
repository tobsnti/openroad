//! The crests of guilds and unions (0x3257).
//!
//! The original gets the picture of a crest from an FTP server, under a name made of the number
//! of the guild and the revision of its crest [F OpenVSRO, e404152d5]. Here the picture comes on
//! the game's own connection: the kinds 3 and 4 of 0x3257 are **ours**. The original's client
//! knows only 1 and 2 and passes over any other [V original handler].

use sro_macro::{ByteSize, Deserialize, SerializationError, Serialize};
use sro_macro_derive::*;

use crate::Message;

/// 16 by 16 pixels, the lowest row first, each a place in the palette of Windows
/// [F OpenVSRO, e404152d5].
pub type CrestPicture = [u8; 256];

/// 0x3257 — a crest has changed [V original handler]. A revision of 0 stands for no crest.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum CrestUpdate {
    #[sro_packet(value = 1)]
    Guild {
        guild_id: u32,
        guild_name: String,
        revision: u32,
    },
    #[sro_packet(value = 2)]
    Union {
        union_id: u32,
        #[sro_packet(max = 8)]
        guild_names: Vec<String>,
        revision: u32,
    },
    /// **Ours**, no kind of the original's: what the crest of a guild looks like.
    #[sro_packet(value = 3)]
    GuildPicture { guild_id: u32, picture: [u8; 256] },
    /// **Ours** as well: the same for a union.
    #[sro_packet(value = 4)]
    UnionPicture { union_id: u32, picture: [u8; 256] },
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;

    use super::*;

    /// Witness: the order in which the original reads it [V original handler].
    #[test]
    fn the_crest_of_a_union_names_its_guilds() {
        let update = CrestUpdate::Union {
            union_id: 7,
            guild_names: vec!["Red".into(), "Blue".into()],
            revision: 3,
        };
        let wire = Bytes::from(update.clone());
        assert_eq!(
            &wire[..],
            b"\x02\x07\0\0\0\x02\x03\0Red\x04\0Blue\x03\0\0\0"
        );
        assert_eq!(CrestUpdate::try_from(wire).expect("our own bytes"), update);
    }

    #[test]
    fn a_picture_has_256_pixels() {
        let update = CrestUpdate::GuildPicture {
            guild_id: 7,
            picture: [9; 256],
        };
        let wire = Bytes::from(update.clone());
        assert_eq!(wire.len(), 1 + 4 + 256);
        assert_eq!(CrestUpdate::try_from(wire).expect("our own bytes"), update);
    }
}
