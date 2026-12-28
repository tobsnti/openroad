//! What a smith does for a costume (TypeID 3/1/13): it gives it a magic option, for nothing.
//!
//! Idea: the client names a slot of the bag and a row of `magicoption.txt` by its code
//! name, and the answer carries the costume as it is now.
//!
//! `[U]` on the wire: no frame of either has been captured.

use bytes::{BufMut, Bytes, BytesMut};
use sro_macro::{ByteSize, Deserialize, SerializationError, Serialize};
use sro_macro_derive::*;

use crate::agent::character_data::{InventoryItem, ItemClassResolver};
use crate::agent::inventory::{read_record, record};
use crate::Message;

/// 0x34A9 — client → server: the costume in `slot` of the bag gets the option with the code
/// name `option` (`MATTR_AVATAR_*`) `[F OpenVSRO, e404152d5]`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct MagicOptionGrantRequest {
    pub slot: u8,
    pub option: String,
}

/// 0x34AA — server → client: what came of a [`MagicOptionGrantRequest`]
/// `[F OpenVSRO, e404152d5]`.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum MagicOptionGrantResponse {
    /// `record` is the costume without its slot ([`Self::costume`]).
    Granted {
        slot: u8,
        record: Bytes,
    },
    Refused {
        code: u16,
    },
}

/// The first byte of the answer.
const GRANTED: u8 = 1;
const REFUSED: u8 = 2;

impl MagicOptionGrantResponse {
    /// `costume` is what became of it. `None` when its data does not fit its class.
    pub fn granted(costume: &InventoryItem, resolver: &impl ItemClassResolver) -> Option<Self> {
        let (slot, record) = record(costume, resolver)?;
        Some(Self::Granted { slot, record })
    }

    /// The costume as it is now.
    pub fn costume(&self, resolver: &impl ItemClassResolver) -> Option<InventoryItem> {
        match self {
            Self::Granted { slot, record } => read_record(*slot, record, resolver),
            Self::Refused { .. } => None,
        }
    }
}

impl TryFrom<Bytes> for MagicOptionGrantResponse {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        match value[..] {
            // The third byte says that a costume follows, which it always does.
            [GRANTED, 1, slot, ..] => Ok(Self::Granted {
                slot,
                record: value.slice(3..),
            }),
            [REFUSED, low, high] => Ok(Self::Refused {
                code: u16::from_le_bytes([low, high]),
            }),
            _ => Err(SerializationError::IoError(
                std::io::ErrorKind::InvalidData.into(),
            )),
        }
    }
}

impl From<MagicOptionGrantResponse> for Bytes {
    fn from(answer: MagicOptionGrantResponse) -> Self {
        let mut body = BytesMut::new();
        match answer {
            MagicOptionGrantResponse::Granted { slot, record } => {
                body.put_slice(&[GRANTED, 1, slot]);
                body.put_slice(&record);
            }
            MagicOptionGrantResponse::Refused { code } => {
                body.put_u8(REFUSED);
                body.put_u16_le(code);
            }
        }
        body.freeze()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::{judge, Verdict};

    /// Witness: the original server and client alone, `[F OpenVSRO, e404152d5]`.
    #[test]
    fn both_are_read_and_written_as_the_original_does() {
        let request = MagicOptionGrantRequest {
            slot: 13,
            option: "MATTR_AVATAR_HP".to_owned(),
        };
        let asked = b"\x0D\x0F\0MATTR_AVATAR_HP";
        assert_eq!(Bytes::from(request), asked[..]);
        assert_eq!(judge(0x34A9, asked), Verdict::Exact);
        for told in [&[1, 1, 13, 7, 7][..], &[2, 8, 0]] {
            assert_eq!(judge(0x34AA, told), Verdict::Exact, "{told:02X?}");
        }
    }
}
