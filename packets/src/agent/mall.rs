//! The item mall and the silk that pays for it. How much silk an account has
//! ([`SilkUpdate`](crate::agent::ingame::SilkUpdate), 0x3153) is the only one of
//! these that was captured. The others are as the original's client and server
//! build and read them `[F OpenVSRO, e404152d5]`.

use crate::agent::ingame::ServerTime;
use crate::agent::inventory::InventoryOperationRequest;
use crate::{Message, SubKind};

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// Op 24 of 0x7034: buy `quantity` of the good in `slot` of the `tab` of a shop
/// of the item mall. The answer is
/// [`BuyFromMall`](crate::agent::inventory::InventoryOperationResult::BuyFromMall).
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct MallBuyRequest {
    /// The id of the mall's row in `refshopgroup.txt`.
    pub group: u16,
    /// The place of the shop among the mall's rows of `refmappingshopgroup.txt`.
    pub shop: u8,
    /// Counted across the pages of the shop, as in a buy at an NPC's store.
    pub tab: u8,
    pub slot: u8,
    /// The code name of the package that the client shows there. The server
    /// refuses the buy if it sells another one there.
    pub package: String,
    pub quantity: u16,
    /// How much of the price is paid with silk points.
    pub points: u64,
    /// The package's id. The server goes by its code name.
    pub package_id: u32,
}

impl SubKind for MallBuyRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 24;
}

/// The three kinds of silk an account has, by their byte in [`SilkNotice`]. In
/// 0x3153 they stand in this order. The texts of the user's client call gift silk
/// activity points [V PK2].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SilkKind {
    Own = 0,
    Gift = 1,
    Point = 2,
}

/// 0x3154 — the silk of the account changed by `amount`. The new balance comes
/// behind it (0x3153).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct SilkNotice {
    /// What the original client says it was: 0 silk that the player bought, 1
    /// activity points ([`Self::ACTIVITY`]), 2 a gift that came ([`Self::GIFT`]), 3
    /// one that went, 4 points that came ([`Self::POINTS`]), 5 points that were used.
    pub reason: u8,
    /// Which silk ([`SilkKind`]).
    pub kind: u8,
    pub amount: u32,
}

impl SilkNotice {
    pub const ACTIVITY: u8 = 1;
    pub const GIFT: u8 = 2;
    pub const POINTS: u8 = 4;
}

/// 0x711A — client → server: when the account got silk, and how much.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct SilkHistoryRequest {
    /// 1 for the account's own silk, 2 for its gift silk.
    pub list: u8,
    /// How far back: 1 a day, 2 a week, 3 a month, 4 three months. With
    /// [`Self::CANCEL`] the client no longer waits for the answer.
    pub period: u8,
}

impl SilkHistoryRequest {
    pub const CANCEL: u8 = 0xFF;
}

/// 0xB11A — server → client: the answer to [`SilkHistoryRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct SilkHistoryResponse {
    pub list: u8,
    /// The client reads it and does not look at it.
    pub period: u8,
    /// 0, or the client reads nothing more and shows nothing.
    pub result: u8,
    #[sro_packet(size = 2, max = none, reason = "s2c: only the server builds it")]
    pub entries: Vec<SilkHistoryEntry>,
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct SilkHistoryEntry {
    pub amount: u32,
    pub at: ServerTime,
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;

    use super::*;
    use crate::agent::inventory::{InventoryOperationResponse, InventoryOperationResult};

    /// Witness: the original's client writes these fields in this order and its
    /// server reads them so [F OpenVSRO, e404152d5].
    #[test]
    fn a_buy_names_the_good_and_its_package() {
        let buy = InventoryOperationRequest::BuyFromMall(MallBuyRequest {
            group: 1051,
            shop: 0,
            tab: 1,
            slot: 2,
            package: "PACKAGE_X".to_owned(),
            quantity: 3,
            points: 0,
            package_id: 77062,
        });
        let body = Bytes::from(buy.clone());
        let wire = b"\x18\x1b\x04\x00\x01\x02\x09\x00PACKAGE_X\x03\x00\
                     \0\0\0\0\0\0\0\0\x06\x2d\x01\x00";
        assert_eq!(body, wire.as_slice());
        assert_eq!(InventoryOperationRequest::try_from(body).unwrap(), buy);
    }

    /// Witness: as the original's server writes it [F OpenVSRO, e404152d5], one
    /// block for the rent of each slot, 0 for none.
    #[test]
    fn a_buy_is_answered_with_the_slots() {
        let bought = InventoryOperationResponse {
            result: 1,
            operation: Some(InventoryOperationResult::BuyFromMall {
                group: 1051,
                shop: 0,
                tab: 1,
                slot: 2,
                destinations: vec![13, 15],
                quantity: 2,
            }),
            error: None,
        };
        let body = Bytes::from(bought.clone());
        let wire = b"\x01\x18\x1b\x04\x00\x01\x02\x02\x0d\x0f\x02\x00\0\0\0\0\0\0\0\0";
        assert_eq!(body, wire.as_slice());
        assert_eq!(InventoryOperationResponse::try_from(body).unwrap(), bought);
    }

    /// Witness: the client reads two bytes for the number of lines, and of each
    /// its amount and its date [F OpenVSRO, e404152d5].
    #[test]
    fn the_history_counts_its_lines_in_two_bytes() {
        let history = SilkHistoryResponse {
            list: 1,
            period: 4,
            result: 0,
            entries: vec![SilkHistoryEntry {
                amount: 500,
                at: ServerTime { packed: 7 },
            }],
        };
        let body = Bytes::from(history.clone());
        let wire = b"\x01\x04\x00\x01\x00\xf4\x01\x00\x00\x07\x00\x00\x00";
        assert_eq!(body, wire.as_slice());
        assert_eq!(SilkHistoryResponse::try_from(body).unwrap(), history);
    }
}
