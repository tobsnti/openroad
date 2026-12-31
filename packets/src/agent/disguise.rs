//! A character that looks like a monster or like another character, because of a skill with
//! `'msch'`. Who sees it change is told here. Who sees it later finds the mask in its record
//! ([`SpawnKind::Player`](crate::agent::entity_spawn::SpawnKind)).
//!
//! No frame of the two packets is captured. They are as the original server writes them
//! `[F OpenVSRO, e404152d5]`.

use std::io::{ErrorKind, Read};

use crate::Message;
use byteorder::ReadBytesExt;
use bytes::BytesMut;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// What a character looks like instead of itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    /// The model of a monster or of a player.
    pub ref_id: u32,
    /// Only with the model of a player.
    pub figure: Option<Figure>,
}

/// How the character is built whose look another has, and what it wears.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq, Eq)]
pub struct Figure {
    pub scale: u8,
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub worn: Vec<u32>,
}

/// As the last thing of a body, where a figure is all that can follow the model.
impl Deserialize for Mask {
    fn read_from<T: Read + ReadBytesExt>(reader: &mut T) -> Result<Self, SerializationError> {
        let ref_id = u32::read_from(reader)?;
        let figure = match reader.read_u8() {
            Ok(scale) => Some(Figure::read_from(&mut (&[scale][..]).chain(reader))?),
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => None,
            Err(e) => return Err(e.into()),
        };
        Ok(Mask { ref_id, figure })
    }
}

impl Serialize for Mask {
    fn serialize_to(&self, buf: &mut BytesMut) {
        self.ref_id.serialize_to(buf);
        if let Some(figure) = &self.figure {
            figure.serialize_to(buf);
        }
    }
}

impl ByteSize for Mask {
    fn byte_size(&self) -> usize {
        self.ref_id.byte_size() + self.figure.as_ref().map_or(0, ByteSize::byte_size)
    }
}

/// 0x3207 — server → client: the character `unique_id` looks like `mask` from now on.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct DisguiseStarted {
    pub unique_id: u32,
    pub mask: Mask,
}

/// 0x3208 — server → client, empty: somebody looks like itself again. Whose turn it was is
/// not in it: the original client does not read it and goes by the end of the skill
/// ([`BuffRemove`](crate::agent::ingame::BuffRemove)).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct DisguiseEnded;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::both_ways;

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn only_the_look_of_a_player_has_a_figure() {
        let looks_like = |mask| DisguiseStarted { unique_id: 5, mask };
        let monster = Mask {
            ref_id: 1933,
            figure: None,
        };
        both_ways(looks_like(monster), &[5, 0, 0, 0, 0x8D, 7, 0, 0]);

        let worn = vec![10, 20];
        let player = Mask {
            ref_id: 1907,
            figure: Some(Figure { scale: 34, worn }),
        };
        let body = [
            &[5, 0, 0, 0, 0x73, 7, 0, 0][..],
            &[34, 2, 10, 0, 0, 0, 20, 0, 0, 0],
        ];
        both_ways(looks_like(player), body.concat().leak());
    }
}
