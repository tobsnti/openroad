//! The stall network: from anywhere in a town, a character searches what the stalls
//! that are in it sell, and buys it without going there. The client asks for the
//! fields in this order `[F OpenVSRO, e404152d5]`; no capture has one of these
//! packets.
//!
//! An owner puts its stall into the network as it puts it on sale (0x70BA, see
//! [`stall_network_entry`]), and what is sold through it is told at the stall with
//! 0x30B7 ([`StallEntityAction::Buy`](crate::agent::stall::StallEntityAction::Buy)).

use std::io::{Cursor, Read};

use crate::agent::character_data::{InventoryItem, ItemClassResolver};
use crate::agent::stall::{put_ascii, read_ascii};
use crate::Message;
use byteorder::ReadBytesExt;
use bytes::{BufMut, Bytes, BytesMut};

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// How a stall gets into the network: the last field of 0x70BA and of its answer
/// 0xB0BA, where they put the stall on sale or take it off.
pub mod stall_network_entry {
    /// The stall is not in it, and is not to be.
    pub const NONE: u16 = 0;
    /// The owner wants it in.
    pub const JOIN: u16 = 1;
    /// The owner takes it off sale and out.
    pub const LEAVE: u16 = 3;
    /// The answer to [`JOIN`]: it is in.
    pub const JOINED: u16 = 1;
    /// The answer to [`JOIN`]: it is on sale and not in, for it is in no town.
    pub const NOT_IN_A_TOWN: u16 = 0x3C4A;
}

/// What the owner pays when a good is sold through the network. The original client
/// works it out for itself, to say it to the owner.
pub fn stall_network_fee(price: u64) -> u64 {
    (price / 100).clamp(1, 100_000)
}

/// 0x7461 — client → server: search the goods of all stalls in the network, or turn
/// the page of what the last search found.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct StallNetworkSearchRequest {
    /// Of [`stall_network_search`].
    pub step: u8,
    /// From 0.
    pub page: u8,
    /// The kind of item, from the tree of kinds (`fmncategorytreedata.txt`).
    pub kind: u32,
    /// 0 for a kind without grades.
    pub grade: u8,
}

/// What a [`StallNetworkSearchRequest`] is for.
pub mod stall_network_search {
    /// The first search since the client started.
    pub const FIRST: u8 = 1;
    pub const AGAIN: u8 = 2;
    /// Another page. The original client repeats the kind and the grade.
    pub const PAGE: u8 = 3;
}

/// 0xB461 — server → client: the answer to a [`StallNetworkSearchRequest`]. The client
/// goes on waiting if it says 0 pages, so a search that finds nothing has one.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum StallNetworkSearchResponse {
    #[sro_packet(value = 1)]
    Found {
        count: u8,
        pages: u8,
        goods: NetworkGoods,
    },
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// 0x7462 — client → server: the window closed after a search. The original client
/// reads an answer 0xB462 of one byte and does nothing with it.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct StallNetworkLeaveRequest;

/// 0x7463 — client → server: buy a good that the last search found. Every field is as
/// the search said it.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct StallNetworkBuyRequest {
    pub stall: u32,
    pub slot: u8,
    pub price: u64,
    pub pieces: u16,
    pub level: u8,
    pub item_id: u64,
}

/// 0xB463 — server → client: the answer to a [`StallNetworkBuyRequest`]. The client
/// puts the item into the first free slot of the bag.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum StallNetworkBuyResponse {
    #[sro_packet(value = 1)]
    Bought,
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// A good on a page of a search.
#[derive(Clone, Debug, PartialEq)]
pub struct NetworkGood {
    /// Its slot is the one in the stall.
    pub item: InventoryItem,
    /// The unique id of the owner.
    pub stall: u32,
    pub seller: String,
    pub pieces: u16,
    /// The column of the window that shows it is headed "Level". That it is the level
    /// the item asks for is `[U]`.
    pub level: u8,
    /// Of all pieces together.
    pub price: u64,
    pub item_id: u64,
}

/// The goods of a [`StallNetworkSearchResponse`]. How wide an item is depends on its
/// class, which only the itemdata tells.
#[derive(Clone, Debug, PartialEq)]
pub struct NetworkGoods(Bytes);

impl Serialize for NetworkGoods {
    fn serialize_to(&self, buf: &mut BytesMut) {
        buf.put_slice(&self.0);
    }
}

impl ByteSize for NetworkGoods {
    fn byte_size(&self) -> usize {
        self.0.len()
    }
}

impl Deserialize for NetworkGoods {
    fn read_from<T: Read + ReadBytesExt>(reader: &mut T) -> Result<Self, SerializationError> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        Ok(Self(bytes.into()))
    }
}

impl NetworkGood {
    fn write(&self, buf: &mut BytesMut, resolver: &impl ItemClassResolver) -> Option<()> {
        let mut item = BytesMut::new();
        self.item.write_with(&mut item, resolver)?;
        buf.put_slice(&item[1..]);
        self.stall.serialize_to(buf);
        put_ascii(buf, &self.seller);
        self.item.slot.serialize_to(buf);
        self.pieces.serialize_to(buf);
        self.level.serialize_to(buf);
        self.price.serialize_to(buf);
        self.item_id.serialize_to(buf);
        Some(())
    }

    fn read(rest: &mut Cursor<&[u8]>, resolver: &impl ItemClassResolver) -> Option<Self> {
        let mut item =
            InventoryItem::read_with(&mut (&[0u8][..]).chain(&mut *rest), resolver).ok()?;
        let stall = u32::read_from(rest).ok()?;
        let seller = read_ascii(rest).ok()?;
        item.slot = u8::read_from(rest).ok()?;
        Some(Self {
            item,
            stall,
            seller,
            pieces: u16::read_from(rest).ok()?,
            level: u8::read_from(rest).ok()?,
            price: u64::read_from(rest).ok()?,
            item_id: u64::read_from(rest).ok()?,
        })
    }
}

impl StallNetworkSearchResponse {
    /// A page with `goods`. `None` when an item's data does not fit its class.
    pub fn found(
        pages: u8,
        goods: &[NetworkGood],
        resolver: &impl ItemClassResolver,
    ) -> Option<Self> {
        let mut records = BytesMut::new();
        for good in goods {
            good.write(&mut records, resolver)?;
        }
        Some(Self::Found {
            count: goods.len().try_into().ok()?,
            pages,
            goods: NetworkGoods(records.freeze()),
        })
    }

    /// `None` for a refusal, or when one of the goods does not read.
    pub fn goods(&self, resolver: &impl ItemClassResolver) -> Option<Vec<NetworkGood>> {
        let Self::Found { count, goods, .. } = self else {
            return None;
        };
        let mut rest = Cursor::new(&goods.0[..]);
        (0..*count)
            .map(|_| NetworkGood::read(&mut rest, resolver))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::both_ways;
    use crate::agent::character_data::{ItemClass, ItemTypeData, RentInfo};

    struct Potions;

    impl ItemClassResolver for Potions {
        fn item_class(&self, _ref_id: u32) -> ItemClass {
            ItemClass::Expendable { tid3: 1, tid4: 1 }
        }
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_search_and_the_end_of_it() {
        let request = StallNetworkSearchRequest {
            step: stall_network_search::PAGE,
            page: 2,
            kind: 0x0102_0304,
            grade: 5,
        };
        both_ways(request, &[3, 2, 4, 3, 2, 1, 5]);
        both_ways(StallNetworkLeaveRequest, &[]);
        let refused = StallNetworkSearchResponse::Refused { code: 0x3C49 };
        both_ways(refused, &[2, 0x49, 0x3C]);
    }

    /// Slot 4 of the stall of `Bo`: 40 potions of kind 5 for 6 gold, from level 7 on.
    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_page_of_goods() {
        const BODY: &[u8] = b"\x01\x01\x03\
            \0\0\0\0\x05\0\0\0\x28\0\
            \x09\0\0\0\x02\0Bo\x04\x28\0\x07\
            \x06\0\0\0\0\0\0\0\x08\0\0\0\0\0\0\0";
        let good = NetworkGood {
            item: InventoryItem {
                slot: 4,
                rent: RentInfo::default(),
                ref_id: 5,
                data: ItemTypeData::Expendable {
                    stack_count: 40,
                    assimilation_prob: None,
                    mag_params: vec![],
                },
            },
            stall: 9,
            seller: "Bo".into(),
            pieces: 40,
            level: 7,
            price: 6,
            item_id: 8,
        };
        let goods = [good];
        let found = StallNetworkSearchResponse::found(3, &goods, &Potions).unwrap();
        assert_eq!(found.goods(&Potions).unwrap(), goods);
        both_ways(found, BODY);

        let cut = Bytes::from_static(&BODY[..BODY.len() - 1]);
        let cut = StallNetworkSearchResponse::try_from(cut).unwrap();
        assert_eq!(cut.goods(&Potions), None);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_purchase() {
        let request = StallNetworkBuyRequest {
            stall: 9,
            slot: 4,
            price: 6,
            pieces: 40,
            level: 7,
            item_id: 8,
        };
        both_ways(
            request,
            b"\x09\0\0\0\x04\x06\0\0\0\0\0\0\0\x28\0\x07\x08\0\0\0\0\0\0\0",
        );
        both_ways(StallNetworkBuyResponse::Bought, &[1]);
        let refused = StallNetworkBuyResponse::Refused { code: 0x3C52 };
        both_ways(refused, &[2, 0x52, 0x3C]);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn what_a_sale_costs() {
        for (price, fee) in [
            (1, 1),
            (199, 1),
            (200, 2),
            (10_000_000, 100_000),
            (9_999_999_999, 100_000),
        ] {
            assert_eq!(stall_network_fee(price), fee, "{price}");
        }
    }
}
