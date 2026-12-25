//! Player-to-player exchange (trade) wire opcodes: the window's lifecycle
//! (0x3085–0x3088), what a side has staged (0x3089 / 0x308C) and the
//! confirm/approve/exit request-response pairs (0x708x / 0xB08x).
//!
//! The layouts were read from the original client's parser and builder, and the
//! trades recorded against vSRO on 2026-08-20 (packet_dump/admin4 and admin6)
//! have every one of these opcodes `[V capture, peer vSRO]`.
//!
//! Two neighbours deliberately live elsewhere:
//! - the **invitation** (0x7081 / 0xB081) is in `agent/ingame.rs`;
//! - **staging** an item or gold is not an exchange opcode: it rides
//!   `0x7034`/`0xB034` as `InventoryToExchange`, `ExchangeToInventory` and
//!   `InventoryGoldToExchange` of
//!   [`InventoryOperationRequest`](crate::agent::inventory::InventoryOperationRequest).

use std::io::Cursor;

use crate::Message;
use bytes::{BufMut, Bytes, BytesMut};

use crate::agent::character_data::{InventoryItem, ItemClassResolver};

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// 0x3085 — server → client: the trade window opened against `partner_unique_id`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ExchangeStarted {
    pub partner_unique_id: u32,
}

/// 0x3086 — server → client: the *partner* pressed confirm. Empty body.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ExchangePlayerConfirmed;

/// 0x3087 — server → client: the trade went through. Empty body.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ExchangeCompleted;

/// 0x3088 — server → client: the trade was called off, for both parties.
///
/// The body is a `u16` reason: the original shows it through its error texts
/// and then "exchange failed" `[V original handler]`. vSRO sent `0x1826` (the
/// original's timeout text) for an unanswered petition, `0x0004` (no text of
/// its own) for traders too far apart, and `0x1828`, `0x182B`, `0x182C` when
/// the target declined, the inviter logged off, or a trader left
/// `[V capture, peer vSRO]` — those three meanings `[S meaning from timing]`.
/// Read leniently: a body without the reason still decodes, as `None`.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct ExchangeCanceled {
    pub code: Option<u16>,
}

impl TryFrom<Bytes> for ExchangeCanceled {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let code = value.get(..2).map(|b| u16::from_le_bytes([b[0], b[1]]));
        Ok(Self { code })
    }
}

impl From<ExchangeCanceled> for Bytes {
    fn from(p: ExchangeCanceled) -> Self {
        p.code
            .map(|code| Bytes::copy_from_slice(&code.to_le_bytes()))
            .unwrap_or_default()
    }
}

/// 0x3089 — server → client: a change to what the *partner* has staged.
///
/// The leading byte selects the body `[V original handler]`: `2` is staged
/// gold (`u64`), `1` a staged item (`u8` slot + the item record, kept raw like
/// 0x308C's, because its width needs itemdata), and anything else carries
/// nothing. Read as one fixed `{u8, u64}`, an item update became garbage gold.
/// vSRO sent gold as `02 8813000000000000`, 5000 (packet_dump/admin6,
/// 2026-08-20) `[V capture, peer vSRO]`.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum ExchangeGoldUpdate {
    Gold(u64),
    Item { slot: u8, record: Bytes },
    Other(u8),
}

impl TryFrom<Bytes> for ExchangeGoldUpdate {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        let short = || {
            SerializationError::IoError(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "0x3089 body too short",
            ))
        };
        Ok(match *value.first().ok_or_else(short)? {
            1 => Self::Item {
                slot: *value.get(1).ok_or_else(short)?,
                record: value.slice(2..),
            },
            2 => Self::Gold(u64::from_le_bytes(
                value.get(1..9).ok_or_else(short)?.try_into().unwrap(),
            )),
            other => Self::Other(other),
        })
    }
}

impl From<ExchangeGoldUpdate> for Bytes {
    fn from(p: ExchangeGoldUpdate) -> Self {
        let mut buf = bytes::BytesMut::new();
        match p {
            ExchangeGoldUpdate::Gold(gold) => {
                bytes::BufMut::put_u8(&mut buf, 2);
                bytes::BufMut::put_u64_le(&mut buf, gold);
            }
            ExchangeGoldUpdate::Item { slot, record } => {
                bytes::BufMut::put_u8(&mut buf, 1);
                bytes::BufMut::put_u8(&mut buf, slot);
                buf.extend_from_slice(&record);
            }
            ExchangeGoldUpdate::Other(selector) => bytes::BufMut::put_u8(&mut buf, selector),
        }
        buf.freeze()
    }
}

/// 0x308C — server → client: everything one side of the trade has staged.
///
/// `player_unique_id` names the side, and its two readers get the entries in
/// two forms: the partner the item's number in the offer and its record
/// ([`Self::items`]), the side's owner the bag slot in front of that
/// ([`Self::own_items`]). vSRO sends the owner its list after every item it
/// stages or takes back, and the list to both when the side locks
/// (packet_dump/admin4 and admin6, 2026-08-20) `[V capture, peer vSRO]`. The
/// original client fills its own side from that list and locks the bag slots it
/// names `[F OpenVSRO, e404152d5]`.
///
/// The list is kept as a raw tail because each entry's body is
/// class-dependent: the width of an item record is only known once its
/// `ref_id` has been resolved through an itemdata lookup, which the wire types
/// cannot do. This mirrors how the 0xB034 pickup payload is handled
/// ([`InventoryOperationResult::pickup_item`](crate::agent::inventory::InventoryOperationResult::pickup_item)).
#[derive(Message, Clone, Debug, PartialEq)]
pub struct ExchangeItemsUpdate {
    pub player_unique_id: u32,
    pub item_count: u8,
    /// The `item_count` entries.
    pub tail: Bytes,
}

/// An item in an offer.
#[derive(Clone, Debug, PartialEq)]
pub struct StagedItem {
    /// Where the item lies in its owner's bag.
    pub bag_slot: u8,
    /// The item as the partner reads it: its `slot` is its number in the offer.
    pub item: InventoryItem,
}

impl ExchangeItemsUpdate {
    /// The partner's list, given an itemdata class resolver. `None` if any
    /// record fails, because a partial list would silently misrepresent what
    /// the partner is offering.
    pub fn items(&self, resolver: &impl ItemClassResolver) -> Option<Vec<InventoryItem>> {
        self.entries(|reader| InventoryItem::read_with(reader, resolver))
    }

    /// The reader's own list, `None` as in [`Self::items`].
    pub fn own_items(&self, resolver: &impl ItemClassResolver) -> Option<Vec<StagedItem>> {
        self.entries(|reader| {
            Ok(StagedItem {
                bag_slot: u8::read_from(reader)?,
                item: InventoryItem::read_with(reader, resolver)?,
            })
        })
    }

    fn entries<T>(
        &self,
        read: impl Fn(&mut Cursor<&[u8]>) -> Result<T, SerializationError>,
    ) -> Option<Vec<T>> {
        let mut cursor = Cursor::new(self.tail.as_ref());
        (0..self.item_count)
            .map(|_| read(&mut cursor).ok())
            .collect()
    }

    /// What `player_unique_id` has staged, for its partner; `None` when an
    /// item's data does not fit its class.
    pub fn for_partner(
        player_unique_id: u32,
        items: &[StagedItem],
        resolver: &impl ItemClassResolver,
    ) -> Option<Self> {
        let mut tail = BytesMut::new();
        for staged in items {
            staged.item.write_with(&mut tail, resolver)?;
        }
        Self::with_entries(player_unique_id, items.len(), tail)
    }

    /// What `player_unique_id` has staged, for itself; `None` as in
    /// [`Self::for_partner`].
    pub fn for_owner(
        player_unique_id: u32,
        items: &[StagedItem],
        resolver: &impl ItemClassResolver,
    ) -> Option<Self> {
        let mut tail = BytesMut::new();
        for staged in items {
            tail.put_u8(staged.bag_slot);
            staged.item.write_with(&mut tail, resolver)?;
        }
        Self::with_entries(player_unique_id, items.len(), tail)
    }

    fn with_entries(player_unique_id: u32, count: usize, tail: BytesMut) -> Option<Self> {
        Some(Self {
            player_unique_id,
            item_count: u8::try_from(count).ok()?,
            tail: tail.freeze(),
        })
    }
}

impl TryFrom<Bytes> for ExchangeItemsUpdate {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        let short = || {
            SerializationError::IoError(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "0x308C body too short",
            ))
        };
        let player_unique_id =
            u32::from_le_bytes(value.get(0..4).ok_or_else(short)?.try_into().unwrap());
        Ok(ExchangeItemsUpdate {
            player_unique_id,
            item_count: *value.get(4).ok_or_else(short)?,
            tail: value.slice(5..),
        })
    }
}

impl From<ExchangeItemsUpdate> for Bytes {
    fn from(p: ExchangeItemsUpdate) -> Self {
        let mut buf = bytes::BytesMut::new();
        bytes::BufMut::put_u32_le(&mut buf, p.player_unique_id);
        bytes::BufMut::put_u8(&mut buf, p.item_count);
        buf.extend_from_slice(&p.tail);
        buf.freeze()
    }
}

/// 0x7082 — client → server: confirm (lock in) my side. Empty body.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ExchangeConfirmRequest;

/// 0x7083 — client → server: approve the trade. Empty body.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ExchangeApproveRequest;

/// 0x7084 — client → server: back out of the window. Empty body, as the
/// original builds it `[V original builder]`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ExchangeExitRequest;

/// 0xB082 — server → client: ack for [`ExchangeConfirmRequest`].
///
/// Result 1 is the whole body; result 2 carries a `u16` error code
/// `[V original handler]`, which vSRO sends as `02 1b18`
/// `[V capture, peer vSRO]`. The same holds for 0xB083 and 0xB084.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ExchangeConfirmResponse {
    pub result: u8,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

/// 0xB083 — server → client: ack for [`ExchangeApproveRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ExchangeApproveResponse {
    pub result: u8,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

/// 0xB084 — server → client: ack for [`ExchangeExitRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ExchangeExitResponse {
    pub result: u8,
    #[sro_packet(when = "result == 2")]
    pub error_code: Option<u16>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::character_data::ItemClass;

    struct MockResolver(ItemClass);
    impl ItemClassResolver for MockResolver {
        fn item_class(&self, _ref_id: u32) -> ItemClass {
            self.0
        }
    }

    /// The window's lifecycle opcodes are empty bodies; they must round-trip to
    /// nothing rather than consuming a byte that is not there.
    #[test]
    fn the_empty_lifecycle_bodies_round_trip() {
        let empty = Bytes::new();
        assert_eq!(
            Bytes::from(ExchangePlayerConfirmed::try_from(empty.clone()).unwrap()),
            empty
        );
        assert_eq!(
            Bytes::from(ExchangeCompleted::try_from(empty.clone()).unwrap()),
            empty
        );
        assert_eq!(
            Bytes::from(ExchangeCanceled::try_from(empty.clone()).unwrap()),
            empty
        );
        assert_eq!(
            Bytes::from(ExchangeConfirmRequest::try_from(empty.clone()).unwrap()),
            empty
        );
    }

    /// 0x3088 carries a u16 reason — `26 18` for a petition nobody answered.
    #[test]
    fn a_cancel_carries_its_reason() {
        let wire = Bytes::from_static(&[0x26, 0x18]);
        let decoded = ExchangeCanceled::try_from(wire.clone()).unwrap();
        assert_eq!(decoded.code, Some(0x1826));
        assert_eq!(Bytes::from(decoded), wire);
    }

    #[test]
    fn the_started_and_gold_bodies_round_trip() {
        let wire = Bytes::from_static(&[0x80, 0xAB, 0x01, 0x00]);
        let decoded = ExchangeStarted::try_from(wire.clone()).unwrap();
        assert_eq!(decoded.partner_unique_id, 0x1AB80);
        assert_eq!(Bytes::from(decoded), wire);

        // vSRO's gold update, packet_dump/admin6/0x3089.log 2026-08-20T13:14:01Z
        let wire = Bytes::from_static(&[0x02, 0x88, 0x13, 0, 0, 0, 0, 0, 0]);
        let decoded = ExchangeGoldUpdate::try_from(wire.clone()).unwrap();
        assert_eq!(decoded, ExchangeGoldUpdate::Gold(5000));
        assert_eq!(Bytes::from(decoded), wire);
    }

    /// Selector 1 is an item, not gold: the old `{u8, u64}` read its slot and
    /// record bytes as an amount.
    #[test]
    fn a_staged_item_is_not_read_as_gold() {
        let wire = Bytes::from_static(&[0x01, 0x03, 0xAA, 0xBB, 0xCC]);
        let decoded = ExchangeGoldUpdate::try_from(wire.clone()).unwrap();
        assert_eq!(
            decoded,
            ExchangeGoldUpdate::Item {
                slot: 3,
                record: Bytes::from_static(&[0xAA, 0xBB, 0xCC]),
            }
        );
        assert_eq!(Bytes::from(decoded), wire);
    }

    /// vSRO's answers (packet_dump/admin6, 2026-08-20): `01`, and the refusal
    /// `02 1b18`, whose code a `success: bool` left unread. A result the
    /// original reads no code for is the whole frame.
    #[test]
    fn the_acks_read_a_code_after_result_2_only() {
        use crate::judge::{judge, Verdict};
        for opcode in [0xB082, 0xB083, 0xB084] {
            for body in [&[0x01][..], &[0x02, 0x1B, 0x18], &[0x03]] {
                assert_eq!(
                    judge(opcode, body),
                    Verdict::Exact,
                    "{opcode:#06X} {body:02x?}"
                );
            }
        }
        let refused = ExchangeExitResponse::try_from(Bytes::from_static(&[0x02, 0x1B, 0x18]));
        assert_eq!(refused.unwrap().error_code, Some(0x181B));
    }

    /// The trade of 2026-08-20 as vSRO sent it: B's stack of one (ref 4) and
    /// +8 equipment (ref 0xFD4), to B with the bag slots 0x18 and 0x19
    /// (packet_dump/admin4, 13:14:01.567) and to A without them (admin6,
    /// 13:14:01.565). Both are read, and written from what was read.
    #[test]
    fn a_staged_list_has_the_bag_slots_for_its_owner_only() {
        struct Captured;
        impl ItemClassResolver for Captured {
            fn item_class(&self, ref_id: u32) -> ItemClass {
                match ref_id {
                    4 => ItemClass::Expendable { tid3: 1, tid4: 1 },
                    _ => ItemClass::Equipment,
                }
            }
        }
        const UID: u32 = 0x0002_990D;
        const OWNER: &[u8] = &[
            0x0D, 0x99, 0x02, 0x00, 2, // whose offer, how many items
            0x18, 0, 0, 0, 0, 0, 4, 0, 0, 0, 1, 0, // bag slot, number, rent, ref, stack
            0x19, 1, 0, 0, 0, 0, 0xD4, 0x0F, 0, 0, // bag slot, number, rent, ref
            8, 0, 0, 0, 0, 0, 0, 0, 0, 0x4F, 0, 0, 0, 0, 1, 0, 2, 0,
        ];
        const PARTNER: &[u8] = &[
            0x0D, 0x99, 0x02, 0x00, 2, // whose offer, how many items
            0, 0, 0, 0, 0, 4, 0, 0, 0, 1, 0, // number, rent, ref, stack
            1, 0, 0, 0, 0, 0xD4, 0x0F, 0, 0, // number, rent, ref
            8, 0, 0, 0, 0, 0, 0, 0, 0, 0x4F, 0, 0, 0, 0, 1, 0, 2, 0,
        ];
        let read = |body| ExchangeItemsUpdate::try_from(Bytes::from_static(body)).unwrap();
        let (owner, partner) = (read(OWNER), read(PARTNER));
        assert_eq!(owner.player_unique_id, UID);

        let staged = owner.own_items(&Captured).expect("both records read");
        let shown: Vec<_> = staged
            .iter()
            .map(|s| (s.bag_slot, s.item.slot, s.item.ref_id))
            .collect();
        assert_eq!(shown, [(0x18, 0, 4), (0x19, 1, 0xFD4)]);
        let seen: Vec<_> = staged.iter().map(|s| s.item.clone()).collect();
        assert_eq!(partner.items(&Captured), Some(seen));

        let for_owner = ExchangeItemsUpdate::for_owner(UID, &staged, &Captured);
        let for_partner = ExchangeItemsUpdate::for_partner(UID, &staged, &Captured);
        assert_eq!(Bytes::from(for_owner.unwrap()), OWNER);
        assert_eq!(Bytes::from(for_partner.unwrap()), PARTNER);
    }

    /// A truncated tail must yield `None` rather than a partial list — half a
    /// roster would misrepresent what the peer is actually offering.
    #[test]
    fn a_truncated_staged_list_is_none_not_partial() {
        let mut body: Vec<u8> = 1u32.to_le_bytes().to_vec();
        body.push(2); // claims two records...
        body.push(13); // ...but only one, and truncated
        body.extend(0u32.to_le_bytes());
        let decoded = ExchangeItemsUpdate::try_from(Bytes::from(body)).unwrap();

        assert!(decoded
            .items(&MockResolver(ItemClass::Expendable { tid3: 0, tid4: 0 }))
            .is_none());
    }
}
