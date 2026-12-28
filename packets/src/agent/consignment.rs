//! Consignment: a character leaves goods with a merchant, every other one can
//! search and buy them, and the seller fetches the gold. The goods belong to the
//! account, so each of its characters has them. A good goes by the number the
//! server gave it.
//!
//! The original client asks for its own goods (0x750E) when it enters the world,
//! and hears of every change after that. This request and the answer without a
//! good are captured `[V capture, peer vSRO]`. All else here is
//! `[F OpenVSRO, e404152d5]`, which calls it the "open market".

use std::io::{Cursor, Read};

use crate::agent::character_data::{InventoryItem, ItemClassResolver};
use crate::Message;
use byteorder::ReadBytesExt;
use bytes::{BufMut, Bytes, BytesMut};

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// The terms on which the merchant takes a good.
pub mod consignment_terms {
    /// How many goods can be left at once, as many as a page of the original client has.
    pub const MOST_AT_ONCE: usize = 10;
    /// How many goods an account can have here with the one ticket of the user's data.
    pub const MOST_GOODS: usize = 40;
    pub const HIGHEST_PRICE: u64 = 9_999_999_999;
    /// How long the gold of a sold good, or a good nobody bought, waits for the
    /// seller.
    pub const DAYS_TO_FETCH: u32 = 28;

    /// What the seller pays when it leaves a good. It comes back with the gold.
    pub fn deposit(price: u64) -> u64 {
        percent_of(price, 1)
    }

    /// What a ticket of the item mall makes better.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Terms {
        /// How many goods an account can have here, whatever became of them.
        pub most_goods: usize,
        /// For how many seconds a good is for sale.
        pub for_sale: u32,
        /// How many percent of the price the merchant keeps.
        pub percent: u32,
    }

    /// Without a ticket.
    pub const COMMON: Terms = Terms {
        most_goods: 10,
        for_sale: 3 * 24 * 60 * 60,
        percent: 3,
    };

    impl Terms {
        /// What the merchant keeps of the price.
        pub fn selling_fee(&self, price: u64) -> u64 {
            percent_of(price, self.percent.into())
        }
    }

    /// Nothing for a price below a million.
    fn percent_of(price: u64, percent: u64) -> u64 {
        if price < 1_000_000 {
            0
        } else {
            price / 100 * percent
        }
    }
}

/// What became of a good.
pub mod consignment_state {
    pub const FOR_SALE: u8 = 0;
    pub const SOLD: u8 = 1;
    /// Nobody bought it in time.
    pub const EXPIRED: u8 = 2;
    /// The seller did not fetch it, or its gold, in time.
    pub const GONE: u8 = 0xFF;
}

/// 0x750E — client → server: the goods of the own account. The only request that
/// needs no merchant.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ConsignmentListRequest;

/// 0xB50E — server → client: the answer to a [`ConsignmentListRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ConsignmentListResponse {
    #[sro_packet(value = 1)]
    Goods {
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        goods: Vec<ConsignedGood>,
    },
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// A good of the own account.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ConsignedGood {
    pub id: u32,
    /// Of [`consignment_state`].
    pub state: u8,
    pub ref_id: u32,
    pub pieces: u32,
    pub price: u64,
    pub deposit: u64,
    pub selling_fee: u64,
    /// When the state ends, in seconds since 1970.
    pub ends: u32,
}

/// 0x350D — server → client: what became of goods of the own account, unasked.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ConsignmentUpdate {
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub goods: Vec<ConsignmentChange>,
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ConsignmentChange {
    pub id: u32,
    pub ref_id: u32,
    /// As in [`ConsignedGood`], like `ends`.
    pub state: u8,
    pub ends: u32,
}

/// 0x7508 — client → server: leave goods from the bag for sale.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ConsignmentRegisterRequest {
    #[sro_packet(max = consignment_terms::MOST_AT_ONCE)]
    pub offers: Vec<ConsignmentOffer>,
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ConsignmentOffer {
    pub slot: u8,
    pub pieces: u32,
    pub ref_id: u32,
    /// The original client has no sense in it, so the server takes the kind from
    /// the item.
    pub kind: u32,
    pub price: u64,
}

/// 0xB508 — server → client: the answer to a [`ConsignmentRegisterRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ConsignmentRegisterResponse {
    #[sro_packet(value = 1)]
    Registered {
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        goods: Vec<RegisteredGood>,
    },
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// A good that left the bag.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct RegisteredGood {
    /// Where in the bag it was.
    pub slot: u8,
    /// As in [`ConsignedGood`], like all that follows.
    pub state: u8,
    pub id: u32,
    pub ref_id: u32,
    pub deposit: u64,
    pub selling_fee: u64,
    pub ends: u32,
}

/// 0x7509 — client → server: goods back into the bag.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ConsignmentUnregisterRequest {
    #[sro_packet(value = 0)]
    AllExpired,
    /// One that is expired or still for sale.
    #[sro_packet(value = 1)]
    One { id: u32 },
}

/// 0xB509 — server → client: the answer to a [`ConsignmentUnregisterRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ConsignmentUnregisterResponse {
    #[sro_packet(value = 1)]
    Returned { count: u8, goods: ItemRecords },
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// 0x750C — client → server: search the goods of all, or turn the page of what
/// the last search found.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ConsignmentSearchRequest {
    /// Of [`consignment_search`].
    pub step: u8,
    /// From 0.
    pub page: u8,
    /// The kind of item, from the tree of kinds (`fmncategorytreedata.txt`).
    pub kind: u32,
    /// 0 for every grade.
    pub grade: u8,
    /// The original server reads it and does not look at it.
    pub name: String,
}

/// What a [`ConsignmentSearchRequest`] is for.
pub mod consignment_search {
    /// The first search since the client started.
    pub const FIRST: u8 = 1;
    pub const AGAIN: u8 = 2;
    /// Another page. The rest of the request says nothing then.
    pub const PAGE: u8 = 3;
}

/// 0xB50C — server → client: the answer to a [`ConsignmentSearchRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ConsignmentSearchResponse {
    #[sro_packet(value = 1)]
    Found {
        count: u8,
        pages: u8,
        #[sro_packet(list_type = "by-size-field", size_field = "count")]
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        goods: Vec<FoundGood>,
    },
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// A good on a page of a search.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct FoundGood {
    pub id: u32,
    pub seller: String,
    /// As in [`ConsignedGood`], like all that follows.
    pub state: u8,
    pub ref_id: u32,
    pub pieces: u32,
    pub price: u64,
    pub ends: u32,
}

/// 0x750A — client → server: buy a good that the last search found.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ConsignmentBuyRequest {
    pub seller: String,
    pub id: u32,
    /// The original server does not look at it.
    pub ref_id: u32,
}

/// 0xB50A — server → client: the answer to a [`ConsignmentBuyRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ConsignmentBuyResponse {
    #[sro_packet(value = 1)]
    Bought { good: ItemRecords },
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// 0x3530 — server → client: from its use on, and after each entry again, a ticket of the
/// item mall gives the character better [`consignment_terms::Terms`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ConsignmentTicketStart {
    pub ref_id: u32,
    pub seconds_left: u32,
}

/// 0x3531 — server → client: another ticket of the kind that runs was used, so there is
/// more time left.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ConsignmentTicketExtend {
    pub ref_id: u32,
    pub seconds_left: u32,
}

/// 0x3532 — server → client: the time of the ticket is over.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ConsignmentTicketEnd {
    pub ref_id: u32,
}

/// 0x7507 — client → server: the window closed, and what the character searched for is
/// done with.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ConsignmentCloseRequest;

/// 0xB507 — server → client: the answer to a [`ConsignmentCloseRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ConsignmentCloseResponse {
    #[sro_packet(value = 1)]
    Closed,
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// 0x750B — client → server: the gold of sold goods.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ConsignmentSettleRequest {
    #[sro_packet(max = consignment_terms::MOST_GOODS)]
    pub ids: Vec<u32>,
}

/// 0xB50B — server → client: the answer to a [`ConsignmentSettleRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ConsignmentSettleResponse {
    #[sro_packet(value = 1)]
    Settled {
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        ids: Vec<u32>,
    },
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// 0x7506 — client → server: the item of a good, with its bonuses and the like.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ConsignmentItemRequest {
    /// Of [`consignment_page`], and the answer repeats it.
    pub page: u8,
    /// Empty for an own good.
    pub seller: String,
    pub id: u32,
    pub ref_id: u32,
}

/// On which page of the client a good stands.
pub mod consignment_page {
    pub const FOUND: u8 = 0;
    pub const OWN: u8 = 1;
}

/// 0xB506 — server → client: the answer to a [`ConsignmentItemRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ConsignmentItemResponse {
    #[sro_packet(value = 1)]
    Item {
        page: u8,
        seller: String,
        id: u32,
        /// Without the bag slot in front.
        item: ItemRecords,
    },
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// The end of an answer, from its first item on. How wide an item is depends on
/// its class, which only the itemdata tells.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemRecords(Bytes);

impl Serialize for ItemRecords {
    fn serialize_to(&self, buf: &mut BytesMut) {
        buf.put_slice(&self.0);
    }
}

impl ByteSize for ItemRecords {
    fn byte_size(&self) -> usize {
        self.0.len()
    }
}

impl Deserialize for ItemRecords {
    fn read_from<T: Read + ReadBytesExt>(reader: &mut T) -> Result<Self, SerializationError> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        Ok(Self(bytes.into()))
    }
}

/// The item of a good. Its slot is the place it has in the bag now.
#[derive(Clone, Debug, PartialEq)]
pub struct GoodItem {
    pub id: u32,
    pub item: InventoryItem,
}

impl ItemRecords {
    /// `None` when an item's data does not fit its class.
    fn of(goods: &[GoodItem], resolver: &impl ItemClassResolver) -> Option<Self> {
        let mut records = BytesMut::new();
        for good in goods {
            records.put_u32_le(good.id);
            good.item.write_with(&mut records, resolver)?;
        }
        Some(Self(records.freeze()))
    }

    /// `None` when one of the `count` goods does not read.
    fn read(&self, count: u8, resolver: &impl ItemClassResolver) -> Option<Vec<GoodItem>> {
        let mut reader = Cursor::new(&self.0[..]);
        let mut good = || {
            Some(GoodItem {
                id: u32::read_from(&mut reader).ok()?,
                item: InventoryItem::read_with(&mut reader, resolver).ok()?,
            })
        };
        (0..count).map(|_| good()).collect()
    }
}

impl ConsignmentUnregisterResponse {
    /// `None` when an item's data does not fit its class.
    pub fn returned(goods: &[GoodItem], resolver: &impl ItemClassResolver) -> Option<Self> {
        Some(Self::Returned {
            count: goods.len().try_into().ok()?,
            goods: ItemRecords::of(goods, resolver)?,
        })
    }

    /// `None` for a refusal, or when one of the goods does not read.
    pub fn goods(&self, resolver: &impl ItemClassResolver) -> Option<Vec<GoodItem>> {
        match self {
            Self::Returned { count, goods } => goods.read(*count, resolver),
            Self::Refused { .. } => None,
        }
    }
}

impl ConsignmentBuyResponse {
    /// `None` when the item's data does not fit its class.
    pub fn bought(good: GoodItem, resolver: &impl ItemClassResolver) -> Option<Self> {
        let good = ItemRecords::of(&[good], resolver)?;
        Some(Self::Bought { good })
    }

    /// `None` for a refusal, or when the good does not read.
    pub fn good(&self, resolver: &impl ItemClassResolver) -> Option<GoodItem> {
        match self {
            Self::Bought { good } => good.read(1, resolver)?.pop(),
            Self::Refused { .. } => None,
        }
    }
}

impl ConsignmentItemResponse {
    /// The item of a good that is not in the bag, so its slot stays here. `None`
    /// when the item's data does not fit its class.
    pub fn item(
        page: u8,
        seller: String,
        good: &GoodItem,
        resolver: &impl ItemClassResolver,
    ) -> Option<Self> {
        let mut record = BytesMut::new();
        good.item.write_with(&mut record, resolver)?;
        Some(Self::Item {
            page,
            seller,
            id: good.id,
            item: ItemRecords(record.freeze().slice(1..)),
        })
    }

    /// The good, in slot 0 for want of one. `None` for a refusal, or when the item
    /// does not read.
    pub fn good(&self, resolver: &impl ItemClassResolver) -> Option<GoodItem> {
        let Self::Item { id, item, .. } = self else {
            return None;
        };
        let record = [&[0], &item.0[..]].concat();
        let item = InventoryItem::read_with(&mut Cursor::new(&record[..]), resolver).ok()?;
        Some(GoodItem { id: *id, item })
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

    /// Good 7: 40 potions of kind 5, in slot 13.
    fn potions() -> GoodItem {
        GoodItem {
            id: 7,
            item: InventoryItem {
                slot: 13,
                rent: RentInfo::default(),
                ref_id: 5,
                data: ItemTypeData::Expendable {
                    stack_count: 40,
                    assimilation_prob: None,
                    mag_params: vec![],
                },
            },
        }
    }

    /// Below a million nothing, then 1 and 3 of every full hundred of the price.
    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn what_a_sale_costs() {
        use consignment_terms::{deposit, COMMON};
        for (price, both) in [
            (999_999, (0, 0)),
            (1_000_000, (10_000, 30_000)),
            (1_000_099, (10_000, 30_000)),
            (9_999_999_999, (99_999_999, 299_999_997)),
        ] {
            let costs = (deposit(price), COMMON.selling_fee(price));
            assert_eq!(costs, both, "{price}");
        }
    }

    /// Witness: the captured request and its answer without a good; for the rows
    /// OpenVSRO alone, `[F OpenVSRO, e404152d5]`.
    #[test]
    fn the_own_goods() {
        both_ways(ConsignmentListRequest, &[]);
        both_ways(ConsignmentListResponse::Goods { goods: vec![] }, &[1, 0]);
        let good = ConsignedGood {
            id: 7,
            state: consignment_state::SOLD,
            ref_id: 5,
            pieces: 40,
            price: 6,
            deposit: 8,
            selling_fee: 9,
            ends: 10,
        };
        both_ways(
            ConsignmentListResponse::Goods { goods: vec![good] },
            b"\x01\x01\x07\0\0\0\x01\x05\0\0\0\x28\0\0\0\
              \x06\0\0\0\0\0\0\0\x08\0\0\0\0\0\0\0\x09\0\0\0\0\0\0\0\x0A\0\0\0",
        );
        both_ways(ConsignmentListResponse::Refused { code: 2 }, &[2, 2, 0]);
        let change = ConsignmentChange {
            id: 7,
            ref_id: 5,
            state: consignment_state::GONE,
            ends: 10,
        };
        both_ways(
            ConsignmentUpdate {
                goods: vec![change],
            },
            b"\x01\x07\0\0\0\x05\0\0\0\xFF\x0A\0\0\0",
        );
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_good_is_left_for_sale() {
        let offer = ConsignmentOffer {
            slot: 13,
            pieces: 40,
            ref_id: 5,
            kind: 3,
            price: 6,
        };
        both_ways(
            ConsignmentRegisterRequest {
                offers: vec![offer],
            },
            b"\x01\x0D\x28\0\0\0\x05\0\0\0\x03\0\0\0\x06\0\0\0\0\0\0\0",
        );
        let good = RegisteredGood {
            slot: 13,
            state: consignment_state::FOR_SALE,
            id: 7,
            ref_id: 5,
            deposit: 8,
            selling_fee: 9,
            ends: 10,
        };
        both_ways(
            ConsignmentRegisterResponse::Registered { goods: vec![good] },
            b"\x01\x01\x0D\0\x07\0\0\0\x05\0\0\0\
              \x08\0\0\0\0\0\0\0\x09\0\0\0\0\0\0\0\x0A\0\0\0",
        );
        both_ways(
            ConsignmentRegisterResponse::Refused { code: 0x7008 },
            &[2, 0x08, 0x70],
        );
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_good_comes_back() {
        both_ways(ConsignmentUnregisterRequest::AllExpired, &[0]);
        both_ways(
            ConsignmentUnregisterRequest::One { id: 7 },
            &[1, 7, 0, 0, 0],
        );
        let returned = ConsignmentUnregisterResponse::returned(&[potions()], &Potions).unwrap();
        assert_eq!(returned.goods(&Potions), Some(vec![potions()]));
        both_ways(returned, b"\x01\x01\x07\0\0\0\x0D\0\0\0\0\x05\0\0\0\x28\0");
        let refused = ConsignmentUnregisterResponse::Refused { code: 0x701F };
        assert_eq!(refused.goods(&Potions), None);
        both_ways(refused, &[2, 0x1F, 0x70]);
    }

    /// Half a list would leave the bag and the server's apart.
    #[test]
    fn a_list_that_breaks_off_is_none() {
        let one = ConsignmentUnregisterResponse::returned(&[potions()], &Potions).unwrap();
        let ConsignmentUnregisterResponse::Returned { goods, .. } = one else {
            unreachable!("goods came back");
        };
        let two = ConsignmentUnregisterResponse::Returned { count: 2, goods };
        assert_eq!(two.goods(&Potions), None);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_search_finds_a_good() {
        let search = ConsignmentSearchRequest {
            step: consignment_search::AGAIN,
            page: 0,
            kind: 3,
            grade: 4,
            name: "ab".into(),
        };
        both_ways(search, b"\x02\0\x03\0\0\0\x04\x02\0ab");
        let good = FoundGood {
            id: 7,
            seller: "xyz".into(),
            state: consignment_state::FOR_SALE,
            ref_id: 5,
            pieces: 40,
            price: 6,
            ends: 10,
        };
        both_ways(
            ConsignmentSearchResponse::Found {
                count: 1,
                pages: 2,
                goods: vec![good],
            },
            b"\x01\x01\x02\x07\0\0\0\x03\0xyz\0\x05\0\0\0\x28\0\0\0\
              \x06\0\0\0\0\0\0\0\x0A\0\0\0",
        );
        both_ways(
            ConsignmentSearchResponse::Refused { code: 0x701B },
            &[2, 0x1B, 0x70],
        );
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_good_is_bought_and_its_gold_fetched() {
        let buy = ConsignmentBuyRequest {
            seller: "xyz".into(),
            id: 7,
            ref_id: 5,
        };
        both_ways(buy, b"\x03\0xyz\x07\0\0\0\x05\0\0\0");
        let bought = ConsignmentBuyResponse::bought(potions(), &Potions).unwrap();
        assert_eq!(bought.good(&Potions), Some(potions()));
        both_ways(bought, b"\x01\x07\0\0\0\x0D\0\0\0\0\x05\0\0\0\x28\0");
        both_ways(
            ConsignmentBuyResponse::Refused { code: 0x701A },
            &[2, 0x1A, 0x70],
        );
        both_ways(
            ConsignmentSettleRequest { ids: vec![7, 8] },
            &[2, 7, 0, 0, 0, 8, 0, 0, 0],
        );
        both_ways(
            ConsignmentSettleResponse::Settled { ids: vec![7] },
            &[1, 1, 7, 0, 0, 0],
        );
        both_ways(
            ConsignmentSettleResponse::Refused { code: 0x701E },
            &[2, 0x1E, 0x70],
        );
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_ticket_runs() {
        let (ref_id, seconds_left) = (35582, 2_419_200);
        let body = &[0xFE, 0x8A, 0, 0, 0, 0xEA, 0x24, 0];
        both_ways(
            ConsignmentTicketStart {
                ref_id,
                seconds_left,
            },
            body,
        );
        both_ways(
            ConsignmentTicketExtend {
                ref_id,
                seconds_left,
            },
            body,
        );
        both_ways(ConsignmentTicketEnd { ref_id }, &body[..4]);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn the_window_closes() {
        both_ways(ConsignmentCloseRequest, &[]);
        both_ways(ConsignmentCloseResponse::Closed, &[1]);
        both_ways(
            ConsignmentCloseResponse::Refused { code: 0x7009 },
            &[2, 9, 0x70],
        );
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn the_item_of_a_good() {
        let asked = ConsignmentItemRequest {
            page: consignment_page::OWN,
            seller: String::new(),
            id: 7,
            ref_id: 5,
        };
        both_ways(asked, b"\x01\0\0\x07\0\0\0\x05\0\0\0");
        let page = consignment_page::OWN;
        let told = ConsignmentItemResponse::item(page, "xyz".into(), &potions(), &Potions).unwrap();
        let mut good = potions();
        good.item.slot = 0;
        assert_eq!(told.good(&Potions), Some(good));
        both_ways(told, b"\x01\x01\x03\0xyz\x07\0\0\0\0\0\0\0\x05\0\0\0\x28\0");
        both_ways(
            ConsignmentItemResponse::Refused { code: 0x7020 },
            &[2, 0x20, 0x70],
        );
    }
}
