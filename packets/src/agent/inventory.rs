//! Inventory operation packets (0x7034 request / 0xB034 response), the
//! server-pushed equip/unequip notifications (0x3038 / 0x3039), and the
//! pickup-animation broadcast (0x3036).
//!
//! The *move* operation (op byte 0) matches go-sro (also covers equipping:
//! moving between a bag slot 13+ and an equipment slot 0-12). The *pickup*
//! operation (op byte 6, skrillax `PickupItem`) is what the server answers a
//! 0x7074 Pickup action with; its item payload is type-dependent (rent info +
//! ref id + class-dependent content), so it stays a raw tail with best-effort
//! accessors until live captures pin it. Unknown op bytes are preserved
//! raw — never a decode failure.

use std::io::{ErrorKind, Read};

use crate::Message;
use byteorder::ReadBytesExt;
use bytes::{Buf, BufMut, Bytes, BytesMut};

use crate::agent::character_data::{InventoryItem, ItemClassResolver};
use crate::agent::guild_crest::CrestPicture;
use crate::agent::mall::MallBuyRequest;
use crate::SubKind;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// The pseudo inventory slot gold pickups report (skrillax `GOLD_SLOT`).
pub const INVENTORY_SLOT_GOLD: u8 = 0xFE;

/// A sell ack's buy-back number when the sold item cannot be bought back
/// (`docs/re/systems/npc-shop.md` §3).
pub const BUYBACK_SLOT_NONE: u8 = 0xFF;

/// 0x7034 — client → server inventory operation, discriminated on the leading
/// op byte. `amount` is the moved stack size (full stack when not splitting);
/// the server clamps it to what is actually present.
///
/// Buy and sell (ops 8/9) are what the original builds `[V original builder]`:
/// buy is `tab, slot, quantity u16, NPC uid` and sell `slot, quantity u16,
/// NPC uid`, its slot the bag index plus the 13 equipment slots — the
/// inventory slot this enum already carries.
///
/// The storage ops (1/2/3 items, 11/12 gold) come from xBot-WinForms'
/// `SRTypes.InventoryItemMovement` enum and its `MoveItem` builders
/// (2026-08-08). vSRO read a deposit in this form, `02 1d 10 b8000000`
/// (packet_dump, 2026-08-25) `[V capture, peer vSRO]`. The move inside the
/// storage also names an amount, see [`StorageMoveRequest`].
///
/// An op the server refuses is answered `02 <code u16>` on 0xB034.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum InventoryOperationRequest {
    #[sro_packet(value = 0)]
    Move(InventoryMoveRequest),
    #[sro_packet(value = 1)]
    StorageToStorage(StorageMoveRequest),
    #[sro_packet(value = 2)]
    InventoryToStorage(StoragePutRequest),
    #[sro_packet(value = 3)]
    StorageToInventory(StorageTakeRequest),
    #[sro_packet(value = 4)]
    InventoryToExchange(ExchangePutRequest),
    #[sro_packet(value = 5)]
    ExchangeToInventory(ExchangeTakeBackRequest),
    #[sro_packet(value = 8)]
    Buy(StoreBuyRequest),
    #[sro_packet(value = 9)]
    Sell(StoreSellRequest),
    #[sro_packet(value = 7)]
    Drop(ItemDropRequest),
    #[sro_packet(value = 10)]
    DropGold(GoldDropRequest),
    #[sro_packet(value = 16)]
    PetToPet(PetBagMoveRequest),
    #[sro_packet(value = 18)]
    PetToGround(PetBagDropRequest),
    #[sro_packet(value = 19)]
    BuyIntoPet(CargoBuyRequest),
    #[sro_packet(value = 20)]
    SellFromPet(CargoSellRequest),
    #[sro_packet(value = 24)]
    BuyFromMall(MallBuyRequest),
    #[sro_packet(value = 26)]
    PetToInventory(PetBagTakeRequest),
    #[sro_packet(value = 27)]
    InventoryToPet(PetBagPutRequest),
    #[sro_packet(value = 11)]
    StorageGoldToInventory(StorageGoldTakeRequest),
    #[sro_packet(value = 12)]
    InventoryGoldToStorage(StorageGoldPutRequest),
    #[sro_packet(value = 13)]
    InventoryGoldToExchange(ExchangeGoldRequest),
    #[sro_packet(value = 29)]
    GuildStorageToGuildStorage(GuildStorageMoveRequest),
    #[sro_packet(value = 30)]
    InventoryToGuildStorage(GuildStoragePutRequest),
    #[sro_packet(value = 31)]
    GuildStorageToInventory(GuildStorageTakeRequest),
    #[sro_packet(value = 32)]
    InventoryGoldToGuildStorage(GuildStorageGoldPutRequest),
    #[sro_packet(value = 33)]
    GuildStorageGoldToInventory(GuildStorageGoldTakeRequest),
    #[sro_packet(value = 35)]
    AvatarToInventory(CostumeOffRequest),
    #[sro_packet(value = 36)]
    InventoryToAvatar(CostumeOnRequest),
    #[sro_packet(value = 43)]
    BuyForTokens(TokenBuyRequest),
}

/// Op 35 of 0x7034: take off the costume in avatar slot `source`. The server
/// picks the slot of the bag, whatever `target` says
/// `[F OpenVSRO, e404152d5: CGObjPC::DetachAvatarItem]`. No capture holds one.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct CostumeOffRequest {
    pub source: u8,
    pub target: u8,
}

impl SubKind for CostumeOffRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 35;
}

/// Op 36 of 0x7034: put on the costume in inventory `source`. `target` is an
/// avatar slot, 0 to 4, and says nothing of the kind: the original's client
/// names the first free one, and 4 for a devil's spirit
/// `[F OpenVSRO, e404152d5: CIFEquipment::DefaultReject]`. No capture holds one.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct CostumeOnRequest {
    pub source: u8,
    pub target: u8,
}

impl SubKind for CostumeOnRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 36;
}

/// Op 0 of 0x7034: move `amount` of what lies in inventory `source` to
/// `target`. Slots below 13 are worn, so this also puts on and takes off.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct InventoryMoveRequest {
    pub source: u8,
    pub target: u8,
    pub amount: u16,
}

impl SubKind for InventoryMoveRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 0;
}

/// Op 7 of 0x7034: drop the whole of inventory `slot` on the ground. The server
/// picks the place. vSRO took `07 48` and `07 20` (2026-08-26), see
/// [`InventoryOperationResult::Drop`] `[V capture, peer vSRO]`.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ItemDropRequest {
    pub slot: u8,
}

impl SubKind for ItemDropRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 7;
}

/// Op 8 of 0x7034: buy `quantity` of the store good at `tab`/`slot` from the
/// NPC store.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct StoreBuyRequest {
    pub tab: u8,
    pub slot: u8,
    pub quantity: u16,
    pub npc_unique_id: u32,
}

impl SubKind for StoreBuyRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 8;
}

/// Op 43 of 0x7034: [`StoreBuyRequest`] for a good that costs tokens, which are items of the
/// buyer's bag. The client tells the two apart by the good's prices `[F OpenVSRO, e404152d5]`. No
/// capture holds one.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct TokenBuyRequest(pub StoreBuyRequest);

impl SubKind for TokenBuyRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 43;
}

/// Op 9 of 0x7034: sell `quantity` of what lies in inventory `slot` to the NPC
/// store.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct StoreSellRequest {
    pub slot: u8,
    pub quantity: u16,
    pub npc_unique_id: u32,
}

impl SubKind for StoreSellRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 9;
}

/// Op 1 of 0x7034: move the stack in storage `source` to `target`, or onto the
/// stack that lies there, while the storage is open.
///
/// `amount` stands in front of the NPC, as in op 29 for the guild warehouse. The
/// server refuses an amount of 0, and a part of a stack onto an empty slot: a
/// stack is split in the inventory alone `[F OpenVSRO, e404152d5]`. No capture
/// holds one.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct StorageMoveRequest {
    pub source: u8,
    pub target: u8,
    pub amount: u16,
    pub npc_unique_id: u32,
}

impl SubKind for StorageMoveRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 1;
}

/// Op 2 of 0x7034: put what lies in inventory `source` into the storage. The
/// server takes a fee without asking; the gold left arrives via 0x304E.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct StoragePutRequest {
    pub source: u8,
    /// If something lies there, the first free slot is taken
    /// `[F OpenVSRO, e404152d5]`.
    pub target: u8,
    pub npc_unique_id: u32,
}

impl SubKind for StoragePutRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 2;
}

/// Op 3 of 0x7034: take what lies in storage `source` into the inventory, to
/// `target` as in [`StoragePutRequest`].
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct StorageTakeRequest {
    pub source: u8,
    pub target: u8,
    pub npc_unique_id: u32,
}

impl SubKind for StorageTakeRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 3;
}

/// Op 10 of 0x7034: drop `amount` gold on the ground, 100,000,000 at most
/// `[F OpenVSRO, e404152d5]`. No capture holds one.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GoldDropRequest {
    pub amount: u64,
}

impl SubKind for GoldDropRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 10;
}

/// Op 11 of 0x7034: take gold out of the storage.
///
/// **No NPC id.** The gold arm writes the `u64` and returns; the session
/// the server books it against is the one `0x703C` opened. Op 11 itself
/// has no capture, but its two siblings on the same arm do, see
/// [`StorageGoldPutRequest`].
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct StorageGoldTakeRequest {
    pub amount: u64,
}

impl SubKind for StorageGoldTakeRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 11;
}

/// Op 12 of 0x7034: put gold into the storage. No NPC id, same arm as 11/13.
///
/// `[V]`: two captured frames, both nine bytes, `0c 0b00000000000000`
/// (op 12, amount 11). A body with the NPC id this used to declare would be
/// thirteen.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct StorageGoldPutRequest {
    pub amount: u64,
}

impl SubKind for StorageGoldPutRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 12;
}

/// Op 29 of 0x7034: [`StorageMoveRequest`] inside the storage of the guild. The
/// ops 29 to 33 of that storage have the bodies of the ops 1, 2, 3, 12 and 11
/// `[F OpenVSRO, 3fd41c714]`. No capture holds one.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildStorageMoveRequest(pub StorageMoveRequest);

impl SubKind for GuildStorageMoveRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 29;
}

/// Op 30 of 0x7034: [`StoragePutRequest`] for the storage of the guild.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildStoragePutRequest(pub StoragePutRequest);

impl SubKind for GuildStoragePutRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 30;
}

/// Op 31 of 0x7034: [`StorageTakeRequest`] for the storage of the guild.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildStorageTakeRequest(pub StorageTakeRequest);

impl SubKind for GuildStorageTakeRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 31;
}

/// Op 32 of 0x7034: [`StorageGoldPutRequest`] for the storage of the guild.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildStorageGoldPutRequest(pub StorageGoldPutRequest);

impl SubKind for GuildStorageGoldPutRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 32;
}

/// Op 33 of 0x7034: [`StorageGoldTakeRequest`] for the storage of the guild.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildStorageGoldTakeRequest(pub StorageGoldTakeRequest);

impl SubKind for GuildStorageGoldTakeRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 33;
}

/// Op 16 of 0x7034: move the stack in `source` to `target` inside a pet's own
/// bag, by the rules of [`StorageMoveRequest`]. The original has no op 25
/// `[F OpenVSRO, e404152d5]`. No capture holds one.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct PetBagMoveRequest {
    pub cos_unique_id: u32,
    pub source: u8,
    pub target: u8,
    pub amount: u16,
}

impl SubKind for PetBagMoveRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 16;
}

/// Op 18 of 0x7034: drop the whole of `slot` of a transport's bag on the ground
/// `[F OpenVSRO, e404152d5]`. No capture holds one.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct PetBagDropRequest {
    pub cos_unique_id: u32,
    pub slot: u8,
}

impl SubKind for PetBagDropRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 18;
}

/// Op 19 of 0x7034: buy a trade good as [`StoreBuyRequest`] does, into the bag of a
/// transport pet `[F OpenVSRO, e404152d5]`.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct CargoBuyRequest {
    pub cos_unique_id: u32,
    pub tab: u8,
    pub slot: u8,
    pub quantity: u16,
    pub npc_unique_id: u32,
}

impl SubKind for CargoBuyRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 19;
}

/// Op 20 of 0x7034: sell `quantity` of the trade good in `slot` of a transport
/// pet's bag to the NPC `[F OpenVSRO, e404152d5]`.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct CargoSellRequest {
    pub cos_unique_id: u32,
    pub slot: u8,
    pub quantity: u16,
    pub npc_unique_id: u32,
}

impl SubKind for CargoSellRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 20;
}

/// Op 26 of 0x7034: take what lies in `pet_slot` of a pet's bag into the
/// inventory, to `inventory_slot` as in [`StoragePutRequest`]. A whole slot:
/// neither this op nor 27 names a quantity `[F OpenVSRO, e404152d5]`.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct PetBagTakeRequest {
    pub cos_unique_id: u32,
    pub pet_slot: u8,
    pub inventory_slot: u8,
}

impl SubKind for PetBagTakeRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 26;
}

/// Op 27 of 0x7034: put what lies in `inventory_slot` into a pet's bag, to
/// `pet_slot` as in [`StoragePutRequest`] `[F OpenVSRO, e404152d5]`.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct PetBagPutRequest {
    pub cos_unique_id: u32,
    pub inventory_slot: u8,
    pub pet_slot: u8,
}

impl SubKind for PetBagPutRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 27;
}

/// Op 4 of 0x7034: put the item in inventory `source` into our side of a
/// trade. The server numbers the items itself and names the number in its
/// answer.
///
/// The slot is all it reads `[F OpenVSRO, 3fd41c714]`. Our own probe client
/// wrote the number it expected behind the slot, `04 29 00` and `04 19 01`
/// (packet_dump/admin6 and admin4, 2026-08-20), and vSRO took both
/// `[V capture, peer vSRO]`. Which form the original client writes is `[U]`.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ExchangePutRequest {
    pub source: u8,
    pub number: LastByte,
}

impl SubKind for ExchangePutRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 4;
}

/// Op 5 of 0x7034: take the item with this `number` back out of our side of a
/// trade; the numbers behind it move up. vSRO took `05 00` (packet_dump/admin6,
/// 2026-08-20) `[V capture, peer vSRO]`.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ExchangeTakeBackRequest {
    pub number: u8,
}

impl SubKind for ExchangeTakeBackRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 5;
}

/// Op 13 of 0x7034: stage gold on our side of a trade, an absolute amount, not
/// a delta.
///
/// `[V]`: eight captured frames, all nine bytes, e.g. `0d 6400000000000000`
/// (100) and `0d 0100000000000000` (1). The same gold arm as ops 11 and 12.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ExchangeGoldRequest {
    pub amount: u64,
}

impl SubKind for ExchangeGoldRequest {
    type Whole = InventoryOperationRequest;
    const KIND: u8 = 13;
}

/// A body's last byte, which not every sender writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LastByte(pub Option<u8>);

impl Deserialize for LastByte {
    fn read_from<T: Read + ReadBytesExt>(reader: &mut T) -> Result<Self, SerializationError> {
        match reader.read_u8() {
            Ok(byte) => Ok(Self(Some(byte))),
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => Ok(Self(None)),
            Err(e) => Err(e.into()),
        }
    }
}

impl Serialize for LastByte {
    fn serialize_to(&self, buf: &mut BytesMut) {
        buf.extend(self.0);
    }
}

impl ByteSize for LastByte {
    fn byte_size(&self) -> usize {
        usize::from(self.0.is_some())
    }
}

/// 0x703E: an NPC repairs one item, or every one that is worn down. The NPC
/// comes first, then a type byte, 1 with the inventory slot or 2
/// `[V original handler]` `[F OpenVSRO, e404152d5]`. No capture holds one.
/// Hand-written wire impls: the derive writes the enum's tag first.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum ItemRepairRequest {
    /// Repair the single item in inventory `slot`.
    One { slot: u8, npc_unique_id: u32 },
    /// Repair every damaged equipment item.
    All { npc_unique_id: u32 },
}

impl TryFrom<Bytes> for ItemRepairRequest {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        let short = || {
            SerializationError::IoError(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "0x703E body too short",
            ))
        };
        let npc_unique_id =
            u32::from_le_bytes(value.get(0..4).ok_or_else(short)?.try_into().unwrap());
        match value.get(4).ok_or_else(short)? {
            1 => Ok(ItemRepairRequest::One {
                slot: *value.get(5).ok_or_else(short)?,
                npc_unique_id,
            }),
            2 => Ok(ItemRepairRequest::All { npc_unique_id }),
            other => Err(SerializationError::UnknownVariation(
                *other as usize,
                "ItemRepairRequest",
            )),
        }
    }
}

impl From<ItemRepairRequest> for Bytes {
    fn from(p: ItemRepairRequest) -> Self {
        let mut buf = BytesMut::new();
        match p {
            ItemRepairRequest::One {
                slot,
                npc_unique_id,
            } => {
                buf.put_u32_le(npc_unique_id);
                buf.put_u8(1);
                buf.put_u8(slot);
            }
            ItemRepairRequest::All { npc_unique_id } => {
                buf.put_u32_le(npc_unique_id);
                buf.put_u8(2);
            }
        }
        buf.freeze()
    }
}

/// 0xB03E: how the repair ended `[V original handler]`. What it changed was told
/// before, the durability with 0x3052 and the gold with 0x304E
/// `[F OpenVSRO, e404152d5]`. No capture holds one.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ItemRepairResponse {
    /// 1 for success.
    pub result: u8,
    #[sro_packet(when = "result != 1")]
    pub error: Option<u16>,
}

impl ItemRepairResponse {
    pub fn is_success(&self) -> bool {
        self.result == 1
    }
}

/// 0x7168: buy back something this session sold, at the NPC of a shop.
///
/// `index` counts from 0 through the server's list of what was sold, oldest
/// first. The list holds five. The stack comes back as one, into the first free
/// slot, and costs what the server paid for it; the answer is op 34 of 0xB034,
/// [`InventoryOperationResult::BuyBack`] `[F OpenVSRO, e404152d5]`. No capture
/// holds one.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct StoreBuyBackRequest {
    pub npc_unique_id: u32,
    pub index: u8,
}

/// 0xB168: the server refuses a [`StoreBuyBackRequest`], with `result` 2 and the
/// code. It sends no 0xB168 for one that went through
/// `[F OpenVSRO, e404152d5]`. No capture holds one.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct StoreBuyBackResponse {
    pub result: u8,
    #[sro_packet(when = "result == 2")]
    pub error: Option<u16>,
}

/// 0x704C — client → server item use (CLIENT_ITEM_USE per SilkroadDoc).
///
/// **The body is switched on the item's class, not fixed** (#454). The original
/// ships two builders and never sends a bare 3-byte body for a class that wants
/// a tail; a server that reads a fixed-size body past the end of a short payload
/// simply drops the connection, which is the better explanation for #215's reset
/// than "this server does not implement 0x704C".
///
/// Every variant starts with the same head — `slot u8`, `type_id u16 LE` (the
/// packed TypeInfo word, `docs/net-item-use-0x704c.md`) — and differs in the
/// tail:
///
/// | variant | tail | builder |
/// |---|---|---|
/// | [`Self::Simple`] | none | the general builder, no target or extra set |
/// | [`Self::WithTarget`] | `target u32 LE` | the general builder, target set |
/// | [`Self::WithName`] | `len u16 LE` + `len` ASCII bytes | the name builder (TypeID mask `0xf800 == 0x2800`) |
/// | [`Self::WithCrest`] | 256 bytes | the general builder, for the items that register a crest |
/// | [`Self::WithPlace`] | `fortress u32 LE`, `place u32 LE` | [F OpenVSRO, e404152d5] |
/// | [`Self::WithSpot`] | `fortress u32 LE`, `region u16 LE`, 3 x `f32 LE` | [F OpenVSRO, e404152d5] |
/// | [`Self::WithLooks`] | `model u32 LE` + `scale u8` | the window for other looks |
///
/// The name builder writes the string as a `u16` length and then that many
/// bytes; the `type_id` writer emits exactly two bytes `[V original builder]`.
///
/// ## The `+0x0D` slot bias is already in `slot`
///
/// The original's builders add `0x0D` to the slot `[V original builder]` —
/// their index is **bag-relative**, so the bias skips the 13 equipment slots,
/// and the `0xB04C` handler subtracts it again `[V original handler]`. Our
/// slots are the **server's own numbering**, where 0..12 are the equipment
/// slots and the bag starts at 13 (`client/src/plugins/net/inventory.rs`), i.e.
/// the biased number already. So `slot` here is the wire slot and **nothing may
/// add `0x0D` to it** — doing so would land 13 slots past the item.
///
/// ## Parsing (we only ever send this)
///
/// The wire carries no discriminator: the class lives in the sender's item data.
/// [`TryFrom`] therefore decides by length — 3 bytes `Simple`, 4 bytes `WithSlot`,
/// 7 bytes `WithTarget`, otherwise a `WithName` whose `u16` length must account for
/// exactly the rest of the body. Two letters make a name as long as a target: 7 bytes
/// are a name if the type is that of a [`GLOBAL_CHAT`], a target for all others. Three
/// letters make one as long as looks, six as long as a place, 16 as long as a spot, 254 as long
/// as a crest: 8 bytes are looks if the type is that of the item for [`OTHER_LOOKS`], 11 bytes a
/// place if it is one of [`BUILDS`], 21 bytes a spot if it is one of [`SUMMONS`], 259 bytes a
/// crest if it is that of a [`CREST`], and a name for all others.
/// UNVERIFIED by capture — group C still has no `0x704C`/`0xB04C` line.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum ItemUseRequest {
    /// Potions, pills, plain return scrolls — no tail.
    Simple { slot: u8, type_id: u16 },
    /// What heals a COS (TID `3,3,1,{4,5,7}`): its unique id, and nothing behind it.
    /// Both the original's client and its server have it so [F OpenVSRO, e404152d5].
    WithTarget { slot: u8, type_id: u16, target: u32 },
    /// The classes that act on **another inventory item** rather than on the
    /// user or a world entity: COS revive ("Grass of life", TID `3,3,1,6`),
    /// rent extension, reinforce, pet helper, nasrun extension
    /// (`3,3,13,{8,11,12,15,16}`). See
    /// [`ItemDataRow::needs_target_slot`](../../../sro_textdata/src/itemdata.rs).
    ///
    /// The original's server reads one byte behind the type, but for `3,3,13,11`, which
    /// it always refuses: the slot of the other item in its own numbering, 13 and up for
    /// the bag, so nothing may add the `+0x0D` of the equipment to it
    /// [F OpenVSRO, e404152d5]. One byte too few and it drops the connection. No capture
    /// shows it.
    WithSlot {
        slot: u8,
        type_id: u16,
        target_slot: u8,
    },
    /// The `0xf800 == 0x2800` class (return scroll with a destination name,
    /// [`GLOBAL_CHAT`], …): a length-prefixed ASCII string.
    WithName {
        slot: u8,
        type_id: u16,
        name: String,
    },
    /// What gives a guild or a union its crest (TID `3,3,12,2`), with the picture. The items
    /// of this type that take a crest away are `Simple` [F OpenVSRO, e404152d5].
    WithCrest {
        slot: u8,
        type_id: u16,
        picture: Box<CrestPicture>,
    },
    /// What builds a structure in a fortress ([`BUILDS`]): the ids of the fortress and of the
    /// place in it.
    WithPlace {
        slot: u8,
        type_id: u16,
        fortress: u32,
        place: u32,
    },
    /// What puts a guard, a monster or a flag of the guild into a fortress ([`SUMMONS`]): the id
    /// of the fortress and where it is to stand, in units from the corner of its region.
    WithSpot {
        slot: u8,
        type_id: u16,
        fortress: u32,
        region: u16,
        spot: [f32; 3],
    },
    /// The item that gives the character other looks (TID `3,3,13,9`): the characterdata row
    /// of its new model, and its height in the low half of a byte with its volume in the high
    /// one, as the lobby makes one [F OpenVSRO, e404152d5].
    WithLooks {
        slot: u8,
        type_id: u16,
        model: u32,
        scale: u8,
    },
}

/// The TypeInfo word of the item that says something to all players (TID `3,3,3,5`), but for its
/// two lowest bits, which tell the goods of the mall apart.
const GLOBAL_CHAT: u16 = 0x29EC;
/// The same of the item for [`ItemUseRequest::WithLooks`].
const OTHER_LOOKS: u16 = 0x4EEC;

/// The same of the items that build a command post or a barricade (TID `3,3,3,8`).
const BUILDS: u16 = 0x41EC;

/// The same of the items that bring a monster (TID `3,3,3,6`), a guard (`3,3,3,7`) or a flag
/// (`3,3,3,9`) into a fortress.
const SUMMONS: [u16; 3] = [0x31EC, 0x39EC, 0x49EC];

/// The same of the items that register a crest or delete one (TID `3,3,12,2`).
const CREST: u16 = 0x166C;

impl ItemUseRequest {
    /// The wire slot (already `+0x0D`-biased — see the type docs).
    pub fn slot(&self) -> u8 {
        match self {
            ItemUseRequest::Simple { slot, .. }
            | ItemUseRequest::WithTarget { slot, .. }
            | ItemUseRequest::WithSlot { slot, .. }
            | ItemUseRequest::WithName { slot, .. }
            | ItemUseRequest::WithCrest { slot, .. }
            | ItemUseRequest::WithPlace { slot, .. }
            | ItemUseRequest::WithSpot { slot, .. }
            | ItemUseRequest::WithLooks { slot, .. } => *slot,
        }
    }

    /// The packed TypeInfo word.
    pub fn type_id(&self) -> u16 {
        match self {
            ItemUseRequest::Simple { type_id, .. }
            | ItemUseRequest::WithTarget { type_id, .. }
            | ItemUseRequest::WithSlot { type_id, .. }
            | ItemUseRequest::WithName { type_id, .. }
            | ItemUseRequest::WithCrest { type_id, .. }
            | ItemUseRequest::WithPlace { type_id, .. }
            | ItemUseRequest::WithSpot { type_id, .. }
            | ItemUseRequest::WithLooks { type_id, .. } => *type_id,
        }
    }

    /// What it is used on: the slot of another item, or the unique id of a COS.
    pub fn target(&self) -> Option<u32> {
        match self {
            ItemUseRequest::WithSlot { target_slot, .. } => Some(u32::from(*target_slot)),
            ItemUseRequest::WithTarget { target, .. } => Some(*target),
            _ => None,
        }
    }
}

impl TryFrom<Bytes> for ItemUseRequest {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        let bad = |what: &'static str| {
            SerializationError::IoError(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                what,
            ))
        };
        let slot = *value.first().ok_or_else(|| bad("0x704C body too short"))?;
        let type_id = u16::from_le_bytes(
            value
                .get(1..3)
                .ok_or_else(|| bad("0x704C body too short"))?
                .try_into()
                .unwrap(),
        );
        match value.len() {
            3 => Ok(ItemUseRequest::Simple { slot, type_id }),
            // One trailing byte is the `targetSlot` class. Without this arm a
            // 4-byte body falls through to `WithName` and dies reading a `u16`
            // length out of a 1-byte remainder.
            4 => Ok(ItemUseRequest::WithSlot {
                slot,
                type_id,
                target_slot: value[3],
            }),
            7 if type_id & !3 != GLOBAL_CHAT => Ok(ItemUseRequest::WithTarget {
                slot,
                type_id,
                target: u32::from_le_bytes(value[3..7].try_into().unwrap()),
            }),
            259 if type_id & !3 == CREST => Ok(ItemUseRequest::WithCrest {
                slot,
                type_id,
                picture: Box::new(value[3..].try_into().unwrap()),
            }),
            11 if type_id & !3 == BUILDS => Ok(ItemUseRequest::WithPlace {
                slot,
                type_id,
                fortress: u32::from_le_bytes(value[3..7].try_into().unwrap()),
                place: u32::from_le_bytes(value[7..11].try_into().unwrap()),
            }),
            21 if SUMMONS.contains(&(type_id & !3)) => Ok(ItemUseRequest::WithSpot {
                slot,
                type_id,
                fortress: u32::from_le_bytes(value[3..7].try_into().unwrap()),
                region: u16::from_le_bytes(value[7..9].try_into().unwrap()),
                spot: [9, 13, 17]
                    .map(|at| f32::from_le_bytes(value[at..at + 4].try_into().unwrap())),
            }),
            8 if type_id & !3 == OTHER_LOOKS => Ok(ItemUseRequest::WithLooks {
                slot,
                type_id,
                model: u32::from_le_bytes(value[3..7].try_into().unwrap()),
                scale: value[7],
            }),
            _ => {
                let len = u16::from_le_bytes(
                    value
                        .get(3..5)
                        .ok_or_else(|| bad("0x704C body too short"))?
                        .try_into()
                        .unwrap(),
                ) as usize;
                let name = value
                    .get(5..5 + len)
                    .ok_or_else(|| bad("0x704C name runs past the body"))?;
                if 5 + len != value.len() {
                    return Err(bad("0x704C trailing bytes after the name"));
                }
                Ok(ItemUseRequest::WithName {
                    slot,
                    type_id,
                    name: String::from_utf8_lossy(name).into_owned(),
                })
            }
        }
    }
}

impl From<ItemUseRequest> for Bytes {
    fn from(p: ItemUseRequest) -> Self {
        let mut buf = BytesMut::new();
        buf.put_u8(p.slot());
        buf.put_u16_le(p.type_id());
        match p {
            ItemUseRequest::Simple { .. } => {}
            ItemUseRequest::WithPlace {
                fortress, place, ..
            } => {
                buf.put_u32_le(fortress);
                buf.put_u32_le(place);
            }
            ItemUseRequest::WithSpot {
                fortress,
                region,
                spot,
                ..
            } => {
                buf.put_u32_le(fortress);
                buf.put_u16_le(region);
                for at in spot {
                    buf.put_f32_le(at);
                }
            }
            ItemUseRequest::WithTarget { target, .. } => buf.put_u32_le(target),
            ItemUseRequest::WithSlot { target_slot, .. } => buf.put_u8(target_slot),
            ItemUseRequest::WithName { name, .. } => {
                buf.put_u16_le(name.len() as u16);
                buf.extend_from_slice(name.as_bytes());
            }
            ItemUseRequest::WithCrest { picture, .. } => buf.extend_from_slice(&picture[..]),
            ItemUseRequest::WithLooks { model, scale, .. } => {
                buf.put_u32_le(model);
                buf.put_u8(scale);
            }
        }
        buf.freeze()
    }
}

/// 0xB04C error codes that the server names here; what the player reads for a
/// code is the client's table (`error_text::ITEM_OPERATION`).
pub const ITEM_USE_ERROR_REUSE_DELAY: u16 = 0x185B;
pub const ITEM_USE_ERROR_ITEM_GONE: u16 = 0x1809;
/// The quest that the item is for says itself why it cannot be used, with 0x30EC before
/// this answer [F OpenVSRO, e404152d5].
pub const ITEM_USE_ERROR_QUEST: u16 = 2;

/// 0x305C — an entity used an item, and whoever sees it is shown the item's
/// effect: the entity and the item's itemdata row. The vSRO server sends it
/// right after every successful item use, 18 of 18 in `packet_dump/`
/// [V capture, peer vSRO]; the original reads exactly these eight bytes and
/// fails on a ref without an itemdata row [V original handler].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ItemUseEffect {
    pub unique_id: u32,
    pub ref_id: u32,
}

/// 0xB04C — server → client item-use result. `result == 1` is success (the used
/// `slot`, the NEW stack count, and the echoed `type_id`); anything else is a
/// u16 error code (§1.5, e.g. [`ITEM_USE_ERROR_REUSE_DELAY`]). The "else = error"
/// discrimination is not a clean value tag, so the wire impls are hand-written
/// (`docs/re/DRAFT_LAYOUTS.md` §1.6).
///
/// The vSRO server answers in this shape: 18 of 18 successes in
/// `packet_dump/0xb04c.log` echo the slot and the type, and every refusal is
/// three bytes [V capture, peer vSRO].
#[derive(Message, Clone, Debug, PartialEq)]
pub enum ItemUseResponse {
    Success {
        slot: u8,
        remaining: u16,
        type_id: u16,
    },
    Error {
        code: u16,
    },
}

impl TryFrom<Bytes> for ItemUseResponse {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        let short = || {
            SerializationError::IoError(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "0xB04C body too short",
            ))
        };
        let result = *value.first().ok_or_else(short)?;
        if result == 1 {
            Ok(ItemUseResponse::Success {
                slot: *value.get(1).ok_or_else(short)?,
                remaining: u16::from_le_bytes(
                    value.get(2..4).ok_or_else(short)?.try_into().unwrap(),
                ),
                type_id: u16::from_le_bytes(value.get(4..6).ok_or_else(short)?.try_into().unwrap()),
            })
        } else {
            Ok(ItemUseResponse::Error {
                code: u16::from_le_bytes(value.get(1..3).ok_or_else(short)?.try_into().unwrap()),
            })
        }
    }
}

impl From<ItemUseResponse> for Bytes {
    fn from(p: ItemUseResponse) -> Self {
        let mut buf = BytesMut::new();
        match p {
            ItemUseResponse::Success {
                slot,
                remaining,
                type_id,
            } => {
                buf.put_u8(1);
                buf.put_u8(slot);
                buf.put_u16_le(remaining);
                buf.put_u16_le(type_id);
            }
            ItemUseResponse::Error { code } => {
                buf.put_u8(2);
                buf.put_u16_le(code);
            }
        }
        buf.freeze()
    }
}

/// A move the server made on its own, appended to the ack of the move that
/// caused it. See [`InventoryOperationResult::Move::chained`].
///
/// Five bytes: `op u8, source u8, target u8, amount u16`. The leading `op` is
/// `0` (a move) in every observed sample; it is kept rather than assumed so an
/// unexpected value is visible instead of being silently read as a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChainedMove {
    pub op: u8,
    pub source: u8,
    pub target: u8,
    pub amount: u16,
}

/// Width of one [`ChainedMove`] on the wire.
const CHAINED_MOVE_LEN: usize = 5;

/// A count and as many moves. Read are those that `body` holds whole, so that one
/// that ends early costs only the last.
fn read_chained(body: &[u8]) -> Vec<ChainedMove> {
    let (count, records) = body.split_first().map_or((0, body), |(n, rest)| (*n, rest));
    let records = records.chunks_exact(CHAINED_MOVE_LEN).take(count.into());
    let read = |record: &[u8]| ChainedMove {
        op: record[0],
        source: record[1],
        target: record[2],
        amount: u16::from_le_bytes([record[3], record[4]]),
    };
    records.map(read).collect()
}

fn put_chained(buf: &mut BytesMut, chained: &[ChainedMove]) {
    buf.put_u8(chained.len() as u8);
    for record in chained {
        buf.put_slice(&[record.op, record.source, record.target]);
        buf.put_u16_le(record.amount);
    }
}

/// The `body` of op 43 up to its rents, `None` if it is shorter than it says.
fn read_token_buy(body: &[u8]) -> Option<InventoryOperationResult> {
    let [tab, slot, count, rest @ ..] = body else {
        return None;
    };
    let (destinations, rest) = rest.split_at_checked(usize::from(*count))?;
    let [low, high, count, rest @ ..] = rest else {
        return None;
    };
    let stacks = rest.get(..3 * usize::from(*count))?.chunks_exact(3);
    let left = |stack: &[u8]| (stack[0], u16::from_le_bytes([stack[1], stack[2]]));
    Some(InventoryOperationResult::BuyForTokens {
        tab: *tab,
        slot: *slot,
        destinations: destinations.to_vec(),
        quantity: u16::from_le_bytes([*low, *high]),
        left: stacks.map(left).collect(),
    })
}

/// The per-operation payload of a successful [`InventoryOperationResponse`].
#[derive(Clone, Debug, PartialEq)]
pub enum InventoryOperationResult {
    /// Op 0 — echoes a move request.
    ///
    /// `chained` carries the moves the **server** made on its own as a
    /// consequence of this one, appended to the same body. In practice that is
    /// the shield: equipping a two-handed weapon moves it out of the shield
    /// slot, and going back to a one-handed weapon moves it back in.
    ///
    /// The trailing byte after `amount` used to be called `unknown`; it is the
    /// **count** of those extra records. Across the whole capture it is `0` on
    /// every plain move and `1` on exactly five acks — all of them moves into
    /// weapon slot 6, all naming shield slot 7 in the tail:
    ///
    /// ```text
    /// 01 00 20 06 0100 01 | 00 1b 07 0000    32->6, then bag 27 -> shield 7
    /// 01 00 19 06 0100 01 | 00 07 1b 0000    25->6, then shield 7 -> bag 27
    /// 01 00 3d 06 0100 01 | 00 07 2d 0000    61->6, then shield 7 -> bag 45
    /// ```
    ///
    /// The direction is independently corroborated for the third line: a
    /// `0x3039 EntityUnequip` for slot 7 arrives 100 ms earlier, so the tail's
    /// `(source, target)` order is `7 -> bag`, not the reverse.
    ///
    /// Dropping these was why an auto-unequipped shield stayed stuck in its
    /// slot, and why every later move of it drew `0x1809` "item gone".
    Move {
        source: u8,
        target: u8,
        amount: u16,
        /// Server-initiated moves caused by this one, in wire order.
        chained: Vec<ChainedMove>,
    },
    /// Op 7 — the item in `slot` was dropped on the ground.
    ///
    /// **`[V]` capture-confirmed** (2026-08-26): `01 07 48` and `01 07 20`,
    /// each answering a `07 <slot>` request, and in the second case followed by
    /// a `0x3015` ground-item spawn and a successful op-6 pickup of the same
    /// item two seconds later. The ack echoes the slot and nothing else.
    Drop { slot: u8 },
    /// Op 10 — `amount` gold was dropped on the ground. What is left comes in a
    /// 0x304E before it `[F OpenVSRO, e404152d5]`. No capture holds one.
    DropGold { amount: u64 },
    /// Op 6 — an item/gold pickup landed in `slot`. The payload is
    /// type-dependent (skrillax `ItemPickupData`), kept raw with the
    /// best-effort accessors below until live captures pin it.
    Pickup { slot: u8, tail: Bytes },
    /// Op 8 — a store buy succeeded: `tab, slot, count, slot × count,
    /// quantity u16, u32`, read by [`Self::bought`] and built by
    /// [`Self::buy`]. Kept as bytes; three captured vSRO buys show the shape.
    Buy { tail: Bytes },
    /// Op 9 — a store sell succeeded. EXPERIMENTAL: kept raw (shape
    /// `slot u8, quantity u16, npc u32, number u8`, see
    /// [`Self::sold`] / [`Self::sold_buyback`]) until captures pin the rest.
    Sell { tail: Bytes },
    /// Op 34 — a store buyback succeeded: the tray slot `slot_buyback` came
    /// back into inventory `slot` as `quantity` pieces (xBot
    /// `PacketParser.cs:2233-2245`). It answers a [`StoreBuyBackRequest`], which
    /// is no op of 0x7034.
    BuyBack {
        slot: u8,
        slot_buyback: u8,
        quantity: u16,
    },
    /// Op 1 — a within-storage move: `source, target, amount` (xBot
    /// `InventoryItemMovement_StorageToStorage`, same shape as op 0 minus the
    /// trailing byte).
    StorageToStorage { source: u8, target: u8, amount: u16 },
    /// Op 2 — a deposit: `inventory slot, storage slot` (xBot
    /// `InventoryItemMovement_InventoryToStorage`; whole-slot, no quantity).
    InventoryToStorage { source: u8, target: u8 },
    /// Op 3 — a withdraw: `storage slot, inventory slot` (xBot
    /// `InventoryItemMovement_StorageToInventory`).
    StorageToInventory { source: u8, target: u8 },
    /// Op 4 — the item in inventory `source` is in our side of the trade, as
    /// `number` of the offer. vSRO: `01 04 29 00`, `01 04 19 01`
    /// (packet_dump/admin6 and admin4, 2026-08-20) `[V capture, peer vSRO]`.
    InventoryToExchange { source: u8, number: u8 },
    /// Op 5 — the item with this `number` left our side of the trade. vSRO:
    /// `01 05 00` (packet_dump/admin6, 2026-08-20) `[V capture, peer vSRO]`.
    ExchangeToInventory { number: u8 },
    /// Op 13 — our side of the trade offers `amount` gold, in place of what it
    /// offered before. vSRO: `01 0d 6400000000000000`
    /// (packet_dump/admin6, 2026-08-20) `[V capture, peer vSRO]`.
    InventoryGoldToExchange { amount: u64 },
    /// Op 15 — the item in `slot` is gone. vSRO sends it behind the effect of
    /// an item whose last piece was used, seven of seven times with `kind` 2
    /// (`01 0f 19 02`, packet_dump/0xb034.log, 2026-08-17)
    /// `[V capture, peer vSRO]`; `kind` 4 is for what alchemy used up or
    /// destroyed `[F OpenVSRO, 3fd41c714]`.
    Removed { slot: u8, kind: u8 },
    /// Op 14 — the server gave an item, such as the reward of a quest, and it is
    /// in `slot` now. Behind `kind` comes what a pickup has there; `kind` is 0 for
    /// such a reward `[F OpenVSRO, e404152d5]`. What it tells is `[U]`. No capture
    /// holds one.
    Given { slot: u8, kind: u8, tail: Bytes },
    /// Op 11 — gold moved storage → inventory; `amount` is subtracted from
    /// the storage total.
    StorageGoldToInventory { amount: u64 },
    /// Op 29 — a move inside the **guild** warehouse: `source, target,
    /// amount u16` — the same shape as op 1, only the container differs
    /// (xBot `PacketParser.cs:2142-2194`, GPL-3.0, cited).
    GuildStorageToGuildStorage { source: u8, target: u8, amount: u16 },
    /// Op 30 — a deposit into the guild warehouse: inventory slot, guild
    /// slot; whole record, the inventory slot is cleared (`:2195-2207`).
    InventoryToGuildStorage { source: u8, target: u8 },
    /// Op 31 — a withdraw: guild slot, inventory slot (`:2208-2220`).
    GuildStorageToInventory { source: u8, target: u8 },
    /// Op 32 — gold moved inventory → guild account; `amount` is a **delta**
    /// added to the guild total (`:2221-2226`), exactly like op 12.
    InventoryGoldToGuildStorage { amount: u64 },
    /// Op 33 — gold moved guild account → inventory; `amount` is subtracted
    /// from the guild total (`:2227-2232`).
    GuildStorageGoldToInventory { amount: u64 },
    /// Op 12 — gold moved inventory → storage; `amount` is added to the
    /// storage total.
    InventoryGoldToStorage { amount: u64 },
    /// Op 17 — the pick pet grabbed an item off the ground straight into the
    /// **pet's** bag: `cosUid:u32, slot:u8, <item body>`
    /// (`docs/re/systems/pet-pick-cos.md` §3, xBot
    /// `PacketParser.cs:1983-1986`). The item body is the same
    /// type-dependent record op 6 carries, so it is kept raw and decoded
    /// through [`Self::pet_pickup_item`] rather than as a fixed stack read.
    ///
    /// The doc also records a trailing `ownerName` that xBot has commented
    /// out — `[U]`, so nothing here consumes it; whatever follows the item
    /// record stays inside `tail`.
    GroundToPet {
        cos_unique_id: u32,
        slot: u8,
        tail: Bytes,
    },
    /// Op 16 — a move inside the pet's own bag:
    /// `cosUid:u32, slotFrom:u8, slotTo:u8, quantity:u16`, the answer to a
    /// [`PetBagMoveRequest`].
    PetToPet {
        cos_unique_id: u32,
        source: u8,
        target: u8,
        amount: u16,
    },
    /// Op 18 — what lay in `slot` of the pet's bag is on the ground, the answer to a
    /// [`PetBagDropRequest`] `[F OpenVSRO, e404152d5]`.
    PetToGround { cos_unique_id: u32, slot: u8 },
    /// Op 19 — `quantity` of the good at `tab` and `slot` of the store landed in the
    /// `destinations` of the pet's bag. What op 8 has, after the pet's unique id and
    /// without a rent `[F OpenVSRO, e404152d5]`.
    BuyIntoPet {
        cos_unique_id: u32,
        tab: u8,
        slot: u8,
        destinations: Vec<u8>,
        quantity: u16,
    },
    /// Op 24 — `quantity` of the good that a [`MallBuyRequest`] names landed in the
    /// `destinations` of the bag. The rent of the goods behind it is always none here
    /// `[F OpenVSRO, e404152d5]`.
    BuyFromMall {
        group: u16,
        shop: u8,
        tab: u8,
        slot: u8,
        destinations: Vec<u8>,
        quantity: u16,
    },
    /// Op 20 — what op 9 has, after the pet's unique id: `number` is as in
    /// [`Self::sold_buyback`] `[F OpenVSRO, e404152d5]`.
    SellFromPet {
        cos_unique_id: u32,
        slot: u8,
        quantity: u16,
        npc_unique_id: u32,
        number: u8,
    },
    /// Op 26 — pet bag → character inventory: `cosUid:u32, petSlot:u8,
    /// invSlot:u8` (`:2094-2096`). **No quantity**: pet↔inventory moves are
    /// whole-slot only.
    PetToInventory {
        cos_unique_id: u32,
        pet_slot: u8,
        inventory_slot: u8,
    },
    /// Op 27 — character inventory → pet bag: `cosUid:u32, invSlot:u8,
    /// petSlot:u8` (`:2108-2110`). **No quantity**, same rule as op 26.
    InventoryToPet {
        cos_unique_id: u32,
        inventory_slot: u8,
        pet_slot: u8,
    },
    /// Op 35 — the costume in avatar slot `source` lies in slot `target` of the
    /// bag. `chained` is as in [`Self::Move`]: a dress takes its attachment along
    /// `[F OpenVSRO, e404152d5: STORAGE_UPDATE::Write]`. No capture holds one.
    AvatarToInventory {
        source: u8,
        target: u8,
        amount: u16,
        chained: Vec<ChainedMove>,
    },
    /// Op 36 — the item in slot `source` of the bag is worn in avatar slot
    /// `target`. The same form as op 35, `chained` is empty.
    InventoryToAvatar {
        source: u8,
        target: u8,
        amount: u16,
        chained: Vec<ChainedMove>,
    },
    /// Op 43 — what op 8 has, the answer to a [`TokenBuyRequest`]. Before the rents stands what
    /// is `left` of each stack of tokens that paid: its slot and its count, 0 if it is gone
    /// `[F OpenVSRO, e404152d5]`. No capture holds one.
    BuyForTokens {
        tab: u8,
        slot: u8,
        destinations: Vec<u8>,
        quantity: u16,
        left: Vec<(u8, u16)>,
    },
    /// Op 28 — a pet picked something up for the character's inventory:
    /// `cosUid:u32`, then what op 6 has, for gold too (slot 0xFE, amount `u32`)
    /// `[F OpenVSRO, e404152d5]`. xBot reads nothing behind slot 0xFE.
    GroundToPetToInventory {
        cos_unique_id: u32,
        slot: u8,
        tail: Bytes,
    },
    /// Any other op byte — kept raw, log-only.
    Unknown { op: u8, tail: Bytes },
}

impl InventoryOperationResult {
    /// The slot and the payload of what came into the bag, from the ground or
    /// from the server.
    fn gained(&self) -> Option<(u8, &Bytes)> {
        match self {
            InventoryOperationResult::Pickup { slot, tail }
            | InventoryOperationResult::GroundToPetToInventory { slot, tail, .. }
            | InventoryOperationResult::Given { slot, tail, .. } => Some((*slot, tail)),
            _ => None,
        }
    }

    /// Pickup of a gold pile: the amount (slot is the gold pseudo-slot,
    /// payload leads with the u32 amount).
    pub fn pickup_gold(&self) -> Option<u32> {
        let (slot, tail) = self.gained()?;
        let amount = tail.get(0..4)?.try_into().unwrap();
        (slot == INVENTORY_SLOT_GOLD).then(|| u32::from_le_bytes(amount))
    }

    /// A store buy's destination slots + stack size. Tail shape
    /// capture-VERIFIED on vSRO 1.188 (2026-08-06, two live buys):
    /// `tab u8, slot u8, dest_count u8, dest_slot u8 × count,
    /// quantity u16, unk u32 (0)` — e.g. `02 00 01 33 fa00 00000000` =
    /// store tab 2 slot 0 landed as 250 pieces in bag slot 0x33.
    pub fn bought(&self) -> Option<(Vec<u8>, u16)> {
        let tail = match self {
            InventoryOperationResult::Buy { tail } => tail,
            InventoryOperationResult::BuyForTokens {
                destinations,
                quantity,
                ..
            } => return Some((destinations.clone(), *quantity)),
            _ => return None,
        };
        let count = *tail.get(2)? as usize;
        let slots = tail.get(3..3 + count)?.to_vec();
        let quantity_at = 3 + count;
        let quantity =
            u16::from_le_bytes(tail.get(quantity_at..quantity_at + 2)?.try_into().unwrap());
        Some((slots, quantity))
    }

    /// A store buy's answer in the shape [`Self::bought`] reads: the store `tab`
    /// and `slot`, the inventory slots the goods landed in, the quantity, then
    /// one rent block per slot, rent type 0. The original reads one such block
    /// for a stack that lands in one slot and one per piece otherwise, each
    /// for its slot [V original handler]; the u32 is 0 in every captured buy.
    /// `packet_dump/0xb034.log` of 2026-08-18 holds
    /// `01 08 00 00 01 17 0300 00000000`, three pieces from tab 0, slot 0 into
    /// slot 0x17, which is `buy(0, 0, &[0x17], 3)` [V capture, peer vSRO].
    pub fn buy(tab: u8, slot: u8, destinations: &[u8], quantity: u16) -> Self {
        let mut tail = BytesMut::with_capacity(5 + 5 * destinations.len());
        tail.put_u8(tab);
        tail.put_u8(slot);
        tail.put_u8(destinations.len() as u8);
        tail.put_slice(destinations);
        tail.put_u16_le(quantity);
        for _ in destinations {
            tail.put_u32_le(0);
        }
        Self::Buy {
            tail: tail.freeze(),
        }
    }

    /// A store sell's answer in the shape [`Self::sold`] and
    /// [`Self::sold_buyback`] read: `number` is how many stacks can be bought
    /// back now.
    pub fn sell(slot: u8, quantity: u16, npc_unique_id: u32, number: u8) -> Self {
        let mut tail = BytesMut::with_capacity(8);
        tail.put_u8(slot);
        tail.put_u16_le(quantity);
        tail.put_u32_le(npc_unique_id);
        tail.put_u8(number);
        Self::Sell {
            tail: tail.freeze(),
        }
    }

    /// A store sell's source slot + stack size (`slot u8, quantity u16`);
    /// the identified tail behind it is read by [`Self::sold_buyback`].
    pub fn sold(&self) -> Option<(u8, u16)> {
        let InventoryOperationResult::Sell { tail } = self else {
            return None;
        };
        if tail.len() < 3 {
            return None;
        }
        Some((tail[0], u16::from_le_bytes(tail[1..3].try_into().unwrap())))
    }

    /// The sell ack's trailing `npc u32, number u8`: the shop the item went to,
    /// and how many stacks can be bought back now, this one the last of them.
    /// The first sale of a session was answered with 1
    /// (`packet_dump/0xb034.log`, `01091b0100d700000001`)
    /// `[V capture, peer vSRO]`; the number stays at 5 once the list is full
    /// `[F OpenVSRO, e404152d5]`. [`BUYBACK_SLOT_NONE`] means the item cannot be
    /// bought back. `None` when the tail is absent (older/shorter acks stay
    /// tolerated).
    pub fn sold_buyback(&self) -> Option<(u32, u8)> {
        let InventoryOperationResult::Sell { tail } = self else {
            return None;
        };
        if tail.len() < 8 {
            return None;
        }
        Some((u32::from_le_bytes(tail[3..7].try_into().unwrap()), tail[7]))
    }

    /// The item a pet took into its bag (op 17), parsed exactly like
    /// [`Self::pickup_item`] — slot byte + the type-dependent record.
    pub fn pet_pickup_item(&self, resolver: &impl ItemClassResolver) -> Option<InventoryItem> {
        let InventoryOperationResult::GroundToPet { slot, tail, .. } = self else {
            return None;
        };
        read_record(*slot, tail, resolver)
    }

    /// The answer to a pickup into the bag of the pet `cos_unique_id`, as
    /// [`Self::pickup`] is that into the inventory.
    pub fn pet_pickup(
        cos_unique_id: u32,
        item: &InventoryItem,
        resolver: &impl ItemClassResolver,
    ) -> Option<Self> {
        let (slot, tail) = record(item, resolver)?;
        Some(InventoryOperationResult::GroundToPet {
            cos_unique_id,
            slot,
            tail,
        })
    }

    /// A pickup into the inventory (op 6) as the one that the pet
    /// `cos_unique_id` does for its owner (op 28).
    pub fn by_pet(self, cos_unique_id: u32) -> Self {
        match self {
            InventoryOperationResult::Pickup { slot, tail } => {
                InventoryOperationResult::GroundToPetToInventory {
                    cos_unique_id,
                    slot,
                    tail,
                }
            }
            other => other,
        }
    }

    /// The answer to the pickup of `item`, in the shape [`Self::pickup_item`]
    /// reads; its slot is where the item is now. `None` when its data does not
    /// fit its class.
    pub fn pickup(item: &InventoryItem, resolver: &impl ItemClassResolver) -> Option<Self> {
        let (slot, tail) = record(item, resolver)?;
        Some(InventoryOperationResult::Pickup { slot, tail })
    }

    /// [`Self::pickup`] for an item that nobody picked up: the server gives it.
    pub fn given(item: &InventoryItem, resolver: &impl ItemClassResolver) -> Option<Self> {
        let (slot, tail) = record(item, resolver)?;
        let kind = 0;
        Some(InventoryOperationResult::Given { slot, kind, tail })
    }

    /// Pickup of a (non-gold) item, parsed into a full [`InventoryItem`], or
    /// an item that the server gave.
    ///
    /// The payload after the slot is `rent, ref_id, content` — the exact tail
    /// of an item record (skrillax `ItemPickupData::Item`), where `content` is
    /// class-dependent (a bare stack for expendables, but opt-level / variance
    /// / durability / sockets for equipment). Parsing it as a fixed stack read
    /// the wrong bytes for equipment (huge bogus counts), so it is decoded via
    /// the same resolver-driven [`InventoryItem`] parser as CHARACTER_DATA by
    /// prepending the slot byte.
    pub fn pickup_item(&self, resolver: &impl ItemClassResolver) -> Option<InventoryItem> {
        let (slot, tail) = self.gained()?;
        if slot == INVENTORY_SLOT_GOLD {
            return None;
        }
        read_record(slot, tail, resolver)
    }
}

/// An item from its slot and the rest of its record, as [`record`] splits it.
pub(super) fn read_record(
    slot: u8,
    tail: &Bytes,
    resolver: &impl ItemClassResolver,
) -> Option<InventoryItem> {
    let mut buf = Vec::with_capacity(tail.len() + 1);
    buf.push(slot);
    buf.extend_from_slice(tail);
    InventoryItem::read_with(&mut std::io::Cursor::new(buf.as_slice()), resolver).ok()
}

/// The slot of `item` and the rest of its record. `None` when its data does not
/// fit its class.
pub(super) fn record(
    item: &InventoryItem,
    resolver: &impl ItemClassResolver,
) -> Option<(u8, Bytes)> {
    let mut record = BytesMut::new();
    item.write_with(&mut record, resolver)?;
    let slot = record.get_u8();
    Some((slot, record.freeze()))
}

/// 0xB034 — server → client result of an inventory operation (a 0x7034 move
/// or a 0x7074 pickup action). `result == 1` is success; anything else
/// carries an error code.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct InventoryOperationResponse {
    pub result: u8,
    pub operation: Option<InventoryOperationResult>,
    pub error: Option<u16>,
}

impl TryFrom<Bytes> for InventoryOperationResponse {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        let short = || {
            SerializationError::IoError(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "packet too short",
            ))
        };
        let result = *value.first().ok_or_else(short)?;
        if result != 1 {
            let error = value
                .get(1..3)
                .map(|b| u16::from_le_bytes(b.try_into().unwrap()));
            return Ok(InventoryOperationResponse {
                result,
                operation: None,
                error,
            });
        }
        let op = *value.get(1).ok_or_else(short)?;
        let unknown = || InventoryOperationResult::Unknown {
            op,
            tail: value.slice(2..),
        };
        let operation = match op {
            0 | 35 | 36 if value.len() >= 7 => {
                let (source, target) = (value[2], value[3]);
                let amount = u16::from_le_bytes([value[4], value[5]]);
                let chained = read_chained(&value[6..]);
                match op {
                    0 => InventoryOperationResult::Move {
                        source,
                        target,
                        amount,
                        chained,
                    },
                    35 => InventoryOperationResult::AvatarToInventory {
                        source,
                        target,
                        amount,
                        chained,
                    },
                    _ => InventoryOperationResult::InventoryToAvatar {
                        source,
                        target,
                        amount,
                        chained,
                    },
                }
            }
            7 if value.len() >= 3 => InventoryOperationResult::Drop { slot: value[2] },
            10 if value.len() >= 10 => InventoryOperationResult::DropGold {
                amount: u64::from_le_bytes(value[2..10].try_into().unwrap()),
            },
            6 if value.len() >= 3 => InventoryOperationResult::Pickup {
                slot: value[2],
                tail: value.slice(3..),
            },
            8 => InventoryOperationResult::Buy {
                tail: value.slice(2..),
            },
            9 => InventoryOperationResult::Sell {
                tail: value.slice(2..),
            },
            34 if value.len() >= 6 => InventoryOperationResult::BuyBack {
                slot: value[2],
                slot_buyback: value[3],
                quantity: u16::from_le_bytes(value[4..6].try_into().unwrap()),
            },
            1 if value.len() >= 6 => InventoryOperationResult::StorageToStorage {
                source: value[2],
                target: value[3],
                amount: u16::from_le_bytes(value[4..6].try_into().unwrap()),
            },
            2 if value.len() >= 4 => InventoryOperationResult::InventoryToStorage {
                source: value[2],
                target: value[3],
            },
            3 if value.len() >= 4 => InventoryOperationResult::StorageToInventory {
                source: value[2],
                target: value[3],
            },
            4 if value.len() >= 4 => InventoryOperationResult::InventoryToExchange {
                source: value[2],
                number: value[3],
            },
            5 if value.len() >= 3 => {
                InventoryOperationResult::ExchangeToInventory { number: value[2] }
            }
            13 if value.len() >= 10 => InventoryOperationResult::InventoryGoldToExchange {
                amount: u64::from_le_bytes(value[2..10].try_into().unwrap()),
            },
            15 if value.len() >= 4 => InventoryOperationResult::Removed {
                slot: value[2],
                kind: value[3],
            },
            14 if value.len() >= 4 => InventoryOperationResult::Given {
                slot: value[2],
                kind: value[3],
                tail: value.slice(4..),
            },
            11 if value.len() >= 10 => InventoryOperationResult::StorageGoldToInventory {
                amount: u64::from_le_bytes(value[2..10].try_into().unwrap()),
            },
            12 if value.len() >= 10 => InventoryOperationResult::InventoryGoldToStorage {
                amount: u64::from_le_bytes(value[2..10].try_into().unwrap()),
            },
            // --- guild warehouse (ops 29..=33). Same four shapes as the NPC
            // storage ops above, only the container differs; the ack bodies
            // are xBot's reading (`PacketParser.cs:2142-2232`, GPL-3.0, cited)
            // and the server's [F OpenVSRO, 3fd41c714]; no capture holds one.
            29 if value.len() >= 6 => InventoryOperationResult::GuildStorageToGuildStorage {
                source: value[2],
                target: value[3],
                amount: u16::from_le_bytes(value[4..6].try_into().unwrap()),
            },
            30 if value.len() >= 4 => InventoryOperationResult::InventoryToGuildStorage {
                source: value[2],
                target: value[3],
            },
            31 if value.len() >= 4 => InventoryOperationResult::GuildStorageToInventory {
                source: value[2],
                target: value[3],
            },
            32 if value.len() >= 10 => InventoryOperationResult::InventoryGoldToGuildStorage {
                amount: u64::from_le_bytes(value[2..10].try_into().unwrap()),
            },
            33 if value.len() >= 10 => InventoryOperationResult::GuildStorageGoldToInventory {
                amount: u64::from_le_bytes(value[2..10].try_into().unwrap()),
            },
            // --- pick-pet / COS bag ops (`docs/re/systems/pet-pick-cos.md` §3)
            17 if value.len() >= 7 => InventoryOperationResult::GroundToPet {
                cos_unique_id: u32::from_le_bytes(value[2..6].try_into().unwrap()),
                slot: value[6],
                tail: value.slice(7..),
            },
            16 if value.len() >= 10 => InventoryOperationResult::PetToPet {
                cos_unique_id: u32::from_le_bytes(value[2..6].try_into().unwrap()),
                source: value[6],
                target: value[7],
                amount: u16::from_le_bytes(value[8..10].try_into().unwrap()),
            },
            18 if value.len() >= 7 => InventoryOperationResult::PetToGround {
                cos_unique_id: u32::from_le_bytes(value[2..6].try_into().unwrap()),
                slot: value[6],
            },
            19 if value.len() >= 9 && value.len() >= 11 + usize::from(value[8]) => {
                let quantity = 9 + usize::from(value[8]);
                InventoryOperationResult::BuyIntoPet {
                    cos_unique_id: u32::from_le_bytes(value[2..6].try_into().unwrap()),
                    tab: value[6],
                    slot: value[7],
                    destinations: value[9..quantity].to_vec(),
                    quantity: u16::from_le_bytes([value[quantity], value[quantity + 1]]),
                }
            }
            24 if value.len() >= 8 && value.len() >= 10 + usize::from(value[7]) => {
                let quantity = 8 + usize::from(value[7]);
                InventoryOperationResult::BuyFromMall {
                    group: u16::from_le_bytes([value[2], value[3]]),
                    shop: value[4],
                    tab: value[5],
                    slot: value[6],
                    destinations: value[8..quantity].to_vec(),
                    quantity: u16::from_le_bytes([value[quantity], value[quantity + 1]]),
                }
            }
            20 if value.len() >= 14 => InventoryOperationResult::SellFromPet {
                cos_unique_id: u32::from_le_bytes(value[2..6].try_into().unwrap()),
                slot: value[6],
                quantity: u16::from_le_bytes([value[7], value[8]]),
                npc_unique_id: u32::from_le_bytes(value[9..13].try_into().unwrap()),
                number: value[13],
            },
            26 if value.len() >= 8 => InventoryOperationResult::PetToInventory {
                cos_unique_id: u32::from_le_bytes(value[2..6].try_into().unwrap()),
                pet_slot: value[6],
                inventory_slot: value[7],
            },
            27 if value.len() >= 8 => InventoryOperationResult::InventoryToPet {
                cos_unique_id: u32::from_le_bytes(value[2..6].try_into().unwrap()),
                inventory_slot: value[6],
                pet_slot: value[7],
            },
            28 if value.len() >= 7 => InventoryOperationResult::GroundToPetToInventory {
                cos_unique_id: u32::from_le_bytes(value[2..6].try_into().unwrap()),
                slot: value[6],
                tail: value.slice(7..),
            },
            43 => read_token_buy(&value[2..]).unwrap_or_else(unknown),
            _ => unknown(),
        };
        Ok(InventoryOperationResponse {
            result,
            operation: Some(operation),
            error: None,
        })
    }
}

impl From<InventoryOperationResponse> for Bytes {
    fn from(p: InventoryOperationResponse) -> Self {
        let mut buf = BytesMut::new();
        buf.put_u8(p.result);
        match p.operation {
            Some(InventoryOperationResult::Move {
                source,
                target,
                amount,
                chained,
            }) => {
                buf.put_slice(&[0, source, target]);
                buf.put_u16_le(amount);
                put_chained(&mut buf, &chained);
            }
            Some(InventoryOperationResult::Drop { slot }) => {
                buf.put_u8(7);
                buf.put_u8(slot);
            }
            Some(InventoryOperationResult::DropGold { amount }) => {
                buf.put_u8(10);
                buf.put_u64_le(amount);
            }
            Some(InventoryOperationResult::Pickup { slot, tail }) => {
                buf.put_u8(6);
                buf.put_u8(slot);
                buf.extend_from_slice(&tail);
            }
            Some(InventoryOperationResult::Buy { tail }) => {
                buf.put_u8(8);
                buf.extend_from_slice(&tail);
            }
            Some(InventoryOperationResult::Sell { tail }) => {
                buf.put_u8(9);
                buf.extend_from_slice(&tail);
            }
            Some(InventoryOperationResult::BuyBack {
                slot,
                slot_buyback,
                quantity,
            }) => {
                buf.put_u8(34);
                buf.put_u8(slot);
                buf.put_u8(slot_buyback);
                buf.put_u16_le(quantity);
            }
            Some(InventoryOperationResult::StorageToStorage {
                source,
                target,
                amount,
            }) => {
                buf.put_u8(1);
                buf.put_u8(source);
                buf.put_u8(target);
                buf.put_u16_le(amount);
            }
            Some(InventoryOperationResult::InventoryToStorage { source, target }) => {
                buf.put_u8(2);
                buf.put_u8(source);
                buf.put_u8(target);
            }
            Some(InventoryOperationResult::StorageToInventory { source, target }) => {
                buf.put_u8(3);
                buf.put_u8(source);
                buf.put_u8(target);
            }
            Some(InventoryOperationResult::InventoryToExchange { source, number }) => {
                buf.put_u8(4);
                buf.put_u8(source);
                buf.put_u8(number);
            }
            Some(InventoryOperationResult::ExchangeToInventory { number }) => {
                buf.put_u8(5);
                buf.put_u8(number);
            }
            Some(InventoryOperationResult::InventoryGoldToExchange { amount }) => {
                buf.put_u8(13);
                buf.put_u64_le(amount);
            }
            Some(InventoryOperationResult::Removed { slot, kind }) => {
                buf.put_u8(15);
                buf.put_u8(slot);
                buf.put_u8(kind);
            }
            Some(InventoryOperationResult::Given { slot, kind, tail }) => {
                buf.put_u8(14);
                buf.put_u8(slot);
                buf.put_u8(kind);
                buf.extend_from_slice(&tail);
            }
            Some(InventoryOperationResult::StorageGoldToInventory { amount }) => {
                buf.put_u8(11);
                buf.put_u64_le(amount);
            }
            Some(InventoryOperationResult::InventoryGoldToStorage { amount }) => {
                buf.put_u8(12);
                buf.put_u64_le(amount);
            }
            // The guild warehouse mirrors the four NPC-storage shapes above;
            // only the op byte and the container differ.
            Some(InventoryOperationResult::GuildStorageToGuildStorage {
                source,
                target,
                amount,
            }) => {
                buf.put_u8(29);
                buf.put_u8(source);
                buf.put_u8(target);
                buf.put_u16_le(amount);
            }
            Some(InventoryOperationResult::InventoryToGuildStorage { source, target }) => {
                buf.put_u8(30);
                buf.put_u8(source);
                buf.put_u8(target);
            }
            Some(InventoryOperationResult::GuildStorageToInventory { source, target }) => {
                buf.put_u8(31);
                buf.put_u8(source);
                buf.put_u8(target);
            }
            Some(InventoryOperationResult::InventoryGoldToGuildStorage { amount }) => {
                buf.put_u8(32);
                buf.put_u64_le(amount);
            }
            Some(InventoryOperationResult::GuildStorageGoldToInventory { amount }) => {
                buf.put_u8(33);
                buf.put_u64_le(amount);
            }
            Some(InventoryOperationResult::GroundToPet {
                cos_unique_id,
                slot,
                tail,
            }) => {
                buf.put_u8(17);
                buf.put_u32_le(cos_unique_id);
                buf.put_u8(slot);
                buf.extend_from_slice(&tail);
            }
            Some(InventoryOperationResult::PetToPet {
                cos_unique_id,
                source,
                target,
                amount,
            }) => {
                buf.put_u8(16);
                buf.put_u32_le(cos_unique_id);
                buf.put_u8(source);
                buf.put_u8(target);
                buf.put_u16_le(amount);
            }
            Some(InventoryOperationResult::PetToGround {
                cos_unique_id,
                slot,
            }) => {
                buf.put_u8(18);
                buf.put_u32_le(cos_unique_id);
                buf.put_u8(slot);
            }
            Some(InventoryOperationResult::BuyIntoPet {
                cos_unique_id,
                tab,
                slot,
                destinations,
                quantity,
            }) => {
                buf.put_u8(19);
                buf.put_u32_le(cos_unique_id);
                buf.put_u8(tab);
                buf.put_u8(slot);
                buf.put_u8(destinations.len() as u8);
                buf.put_slice(&destinations);
                buf.put_u16_le(quantity);
            }
            Some(InventoryOperationResult::BuyFromMall {
                group,
                shop,
                tab,
                slot,
                destinations,
                quantity,
            }) => {
                buf.put_u8(24);
                buf.put_u16_le(group);
                buf.put_slice(&[shop, tab, slot, destinations.len() as u8]);
                buf.put_slice(&destinations);
                buf.put_u16_le(quantity);
                buf.put_bytes(0, 4 * destinations.len());
            }
            Some(InventoryOperationResult::BuyForTokens {
                tab,
                slot,
                destinations,
                quantity,
                left,
            }) => {
                buf.put_slice(&[43, tab, slot, destinations.len() as u8]);
                buf.put_slice(&destinations);
                buf.put_u16_le(quantity);
                buf.put_u8(left.len() as u8);
                for (slot, count) in left {
                    buf.put_u8(slot);
                    buf.put_u16_le(count);
                }
                buf.put_bytes(0, 4 * destinations.len());
            }
            Some(InventoryOperationResult::SellFromPet {
                cos_unique_id,
                slot,
                quantity,
                npc_unique_id,
                number,
            }) => {
                buf.put_u8(20);
                buf.put_u32_le(cos_unique_id);
                buf.put_u8(slot);
                buf.put_u16_le(quantity);
                buf.put_u32_le(npc_unique_id);
                buf.put_u8(number);
            }
            Some(InventoryOperationResult::PetToInventory {
                cos_unique_id,
                pet_slot,
                inventory_slot,
            }) => {
                buf.put_u8(26);
                buf.put_u32_le(cos_unique_id);
                buf.put_u8(pet_slot);
                buf.put_u8(inventory_slot);
            }
            Some(InventoryOperationResult::InventoryToPet {
                cos_unique_id,
                inventory_slot,
                pet_slot,
            }) => {
                buf.put_u8(27);
                buf.put_u32_le(cos_unique_id);
                buf.put_u8(inventory_slot);
                buf.put_u8(pet_slot);
            }
            Some(InventoryOperationResult::AvatarToInventory {
                source,
                target,
                amount,
                chained,
            }) => {
                buf.put_slice(&[35, source, target]);
                buf.put_u16_le(amount);
                put_chained(&mut buf, &chained);
            }
            Some(InventoryOperationResult::InventoryToAvatar {
                source,
                target,
                amount,
                chained,
            }) => {
                buf.put_slice(&[36, source, target]);
                buf.put_u16_le(amount);
                put_chained(&mut buf, &chained);
            }
            Some(InventoryOperationResult::GroundToPetToInventory {
                cos_unique_id,
                slot,
                tail,
            }) => {
                buf.put_u8(28);
                buf.put_u32_le(cos_unique_id);
                buf.put_u8(slot);
                buf.extend_from_slice(&tail);
            }
            Some(InventoryOperationResult::Unknown { op, tail }) => {
                buf.put_u8(op);
                buf.extend_from_slice(&tail);
            }
            None => {
                if let Some(error) = p.error {
                    buf.put_u16_le(error);
                }
            }
        }
        buf.freeze()
    }
}

/// 0x3036 — server → client: the entity bends down to pick something up
/// (broadcast to everyone in range; the animation is implied by the opcode).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct PlayerPickupAnimation {
    pub unique_id: u32,
    pub rotation: u8,
}

/// 0x3038 — server → client: an entity equipped an item into `slot`. The
/// original reads a last byte only when the item is equipment, TypeID 3/1
/// [V original handler]. A frame shows that by its length alone, so the byte
/// is read when one is left.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct EntityEquip {
    pub unique_id: u32,
    pub slot: u8,
    pub ref_id: u32,
    /// The item's enhancement (+N), equipment only. The 24 captured frames
    /// carry 0, 1, 2, 3 and 5. For 13 of them that character's inventory or
    /// spawn record holds the same item, each time with the same level
    /// `[V capture, peer vSRO]`.
    pub opt_level: Option<u8>,
}

impl TryFrom<Bytes> for EntityEquip {
    type Error = SerializationError;
    fn try_from(mut value: Bytes) -> Result<Self, SerializationError> {
        if value.remaining() < 9 {
            return Err(SerializationError::IoError(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "0x3038 body too short",
            )));
        }
        Ok(Self {
            unique_id: value.get_u32_le(),
            slot: value.get_u8(),
            ref_id: value.get_u32_le(),
            opt_level: value.has_remaining().then(|| value.get_u8()),
        })
    }
}

impl From<EntityEquip> for Bytes {
    fn from(p: EntityEquip) -> Self {
        let mut buf = BytesMut::with_capacity(10);
        buf.put_u32_le(p.unique_id);
        buf.put_u8(p.slot);
        buf.put_u32_le(p.ref_id);
        if let Some(opt_level) = p.opt_level {
            buf.put_u8(opt_level);
        }
        buf.freeze()
    }
}

/// 0x3039 — server → client: an entity removed the item from `slot`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct EntityUnequip {
    pub unique_id: u32,
    pub slot: u8,
    pub ref_id: u32,
}

/// 0x3052 — server → client: the authoritative durability of one slot's
/// equipment. Dump-verified against `packet_dump/0x3052.log` (five samples,
/// all exactly 5 bytes; slots 1 and 6, values falling 49→47→46 as the gear
/// wears). See `docs/net-inventory-events-0x3040.md`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct InventoryItemDurabilityUpdate {
    pub slot: u8,
    pub durability: u32,
}

/// Largest magic-param list the original accepts: its `0x20` sub-parser asserts
/// the count is at most this `[V original handler]`.
pub const MAX_MAGPARAM_PER_ITEM: usize = 12;

/// 0x3040 — server → client: a delta on one inventory slot. It does **not**
/// re-embed the item block; only the named fields change.
///
/// **The second byte is a bitmask, not a discriminator.** The original client
/// checks it with eight independent bit tests and reads
/// one block per set bit in a fixed order (`[V original handler]`; see
/// `docs/net-inventory-events-0x3040.md` in the local RE
/// store). xBot reads it as a `switch` and gets away with it only because the
/// two cases it handles happen to be single-bit — and this type followed xBot:
/// a combined push such as `0x18` (durability + quantity) decoded to "unknown
/// type, no fields" and dropped both. Six of the eight bits were unmodelled,
/// **durability among them**, so `0x3040` could carry exactly what `0x3052`
/// carries and we ignored it.
///
/// Block order and widths, with the tag each one carries:
///
/// | bit | field | width | tag |
/// |---|---|---|---|
/// | `0x01` | `unknown01` (`item+0x34`) | u32 | semantics [U] |
/// | `0x02` | `plus` | u8 | [U] |
/// | `0x04` | `variance` | u64 | [U] |
/// | `0x08` | `quantity` | u16 | [V] |
/// | `0x10` | `durability` | u32 | [V] |
/// | `0x20` | `magic_options` | u8 count + count × u64 | [V] |
/// | `0x40` | `cos_state` | u8 | [V] |
/// | `0x80` | `duration_seconds` | u32 | [V] |
///
/// The magic-param records stay `u64`: the original splits each into a lookup
/// key in the low `u16` and a value, but what the halves *mean* is [U], and a
/// named struct would be an invention.
///
/// A body that stops early is a decode error rather than a silent zero — the
/// mask says what must follow. Trailing bytes beyond the masked blocks are
/// ignored, as the original's handler also stops after its eight tests.
#[derive(Message, Clone, Debug, PartialEq, Default)]
pub struct InventoryItemUpdate {
    pub slot: u8,
    /// The raw mask, kept so a consumer can log a bit we do not read.
    pub mask: u8,
    pub unknown01: Option<u32>,
    pub plus: Option<u8>,
    pub variance: Option<u64>,
    pub quantity: Option<u16>,
    pub durability: Option<u32>,
    pub magic_options: Option<Vec<u64>>,
    pub cos_state: Option<u8>,
    pub duration_seconds: Option<u32>,
}

impl InventoryItemUpdate {
    pub const UNKNOWN01: u8 = 0x01;
    pub const PLUS: u8 = 0x02;
    pub const VARIANCE: u8 = 0x04;
    pub const QUANTITY: u8 = 0x08;
    pub const DURABILITY: u8 = 0x10;
    pub const MAGIC_OPTIONS: u8 = 0x20;
    pub const COS_STATE: u8 = 0x40;
    pub const DURATION: u8 = 0x80;
}

impl TryFrom<Bytes> for InventoryItemUpdate {
    type Error = SerializationError;

    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut buf = value;
        let need = |buf: &Bytes, bytes: usize| -> Result<(), SerializationError> {
            if buf.len() < bytes {
                return Err(SerializationError::from(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "0x3040: body ends inside a block its mask announced",
                )));
            }
            Ok(())
        };
        need(&buf, 2)?;
        let slot = buf.get_u8();
        let mask = buf.get_u8();
        let mut out = InventoryItemUpdate {
            slot,
            mask,
            ..Default::default()
        };
        if mask & Self::UNKNOWN01 != 0 {
            need(&buf, 4)?;
            out.unknown01 = Some(buf.get_u32_le());
        }
        if mask & Self::PLUS != 0 {
            need(&buf, 1)?;
            out.plus = Some(buf.get_u8());
        }
        if mask & Self::VARIANCE != 0 {
            need(&buf, 8)?;
            out.variance = Some(buf.get_u64_le());
        }
        if mask & Self::QUANTITY != 0 {
            need(&buf, 2)?;
            out.quantity = Some(buf.get_u16_le());
        }
        if mask & Self::DURABILITY != 0 {
            need(&buf, 4)?;
            out.durability = Some(buf.get_u32_le());
        }
        if mask & Self::MAGIC_OPTIONS != 0 {
            need(&buf, 1)?;
            let count = buf.get_u8() as usize;
            if count > MAX_MAGPARAM_PER_ITEM {
                return Err(SerializationError::from(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "0x3040: magic-param count above MAX_MAGPARAM_PER_ITEM",
                )));
            }
            need(&buf, count * 8)?;
            out.magic_options = Some((0..count).map(|_| buf.get_u64_le()).collect());
        }
        if mask & Self::COS_STATE != 0 {
            need(&buf, 1)?;
            out.cos_state = Some(buf.get_u8());
        }
        if mask & Self::DURATION != 0 {
            need(&buf, 4)?;
            out.duration_seconds = Some(buf.get_u32_le());
        }
        Ok(out)
    }
}

impl From<InventoryItemUpdate> for Bytes {
    fn from(p: InventoryItemUpdate) -> Self {
        let mut buf = BytesMut::new();
        buf.put_u8(p.slot);
        buf.put_u8(p.mask);
        if let Some(value) = p.unknown01 {
            buf.put_u32_le(value);
        }
        if let Some(value) = p.plus {
            buf.put_u8(value);
        }
        if let Some(value) = p.variance {
            buf.put_u64_le(value);
        }
        if let Some(value) = p.quantity {
            buf.put_u16_le(value);
        }
        if let Some(value) = p.durability {
            buf.put_u32_le(value);
        }
        if let Some(options) = &p.magic_options {
            buf.put_u8(options.len() as u8);
            for option in options {
                buf.put_u64_le(*option);
            }
        }
        if let Some(value) = p.cos_state {
            buf.put_u8(value);
        }
        if let Some(value) = p.duration_seconds {
            buf.put_u32_le(value);
        }
        buf.freeze()
    }
}

impl ByteSize for InventoryItemUpdate {
    fn byte_size(&self) -> usize {
        2 + self.unknown01.map_or(0, |_| 4)
            + self.plus.map_or(0, |_| 1)
            + self.variance.map_or(0, |_| 8)
            + self.quantity.map_or(0, |_| 2)
            + self.durability.map_or(0, |_| 4)
            + self
                .magic_options
                .as_ref()
                .map_or(0, |options| 1 + options.len() * 8)
            + self.cos_state.map_or(0, |_| 1)
            + self.duration_seconds.map_or(0, |_| 4)
    }
}

/// 0x3092 — server → client: a bag grew. Always two bytes: the bag, then its
/// new slot count. The original takes 13 off bag 1's count, applies bag 2's
/// to the storage window, and does nothing for any other bag
/// `[V original handler]`. So bag 1 is the inventory, counted with its 13
/// equipment slots, and bag 2 the storage.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct InventoryCapacityUpdate {
    pub bag: u8,
    pub new_capacity: u8,
}

/// [`InventoryCapacityUpdate::bag`] of the inventory.
pub const CAPACITY_BAG_INVENTORY: u8 = 1;
/// The same of the storage.
pub const CAPACITY_BAG_STORAGE: u8 = 2;

#[cfg(test)]
mod tests {
    use bytes::Bytes;

    use super::*;
    use crate::agent::character_data::{ItemClass, ItemTypeData, RentInfo};

    /// The last byte is the item's level, read only when it is there: the
    /// original reads it for equipment alone. Witness: capture
    /// (`packet_dump/0x3038.log`, 2026-08-27, vSRO). Another player takes up a
    /// +5 weapon, and that player's spawn record says +5 too. The same frame
    /// without the byte is a whole body as well. Each writes back as read.
    #[test]
    fn entity_equip_ends_with_the_items_level() {
        let equipment = Bytes::from_static(&[0x6E, 0x21, 0x03, 0x00, 6, 0xD9, 0x0F, 0, 0, 5]);
        let other = equipment.slice(..9);
        for (body, opt_level) in [(equipment, Some(5)), (other, None)] {
            let read = EntityEquip::try_from(body.clone()).unwrap();
            assert_eq!(
                read,
                EntityEquip {
                    unique_id: 0x0003_216E,
                    slot: 6,
                    ref_id: 4057,
                    opt_level,
                }
            );
            let back: Bytes = read.into();
            assert_eq!(back, body);
        }
        assert!(EntityEquip::try_from(Bytes::from_static(&[0; 8])).is_err());
    }

    /// The revive class's body is **four** bytes. Without a 4-byte arm in the
    /// length switch it falls through to `WithName` and dies reading a `u16`
    /// length out of one remaining byte — and the whole reason this variant
    /// exists is that a body of the wrong length makes the server drop the
    /// connection.
    #[test]
    fn with_slot_is_four_bytes_and_round_trips() {
        let req = ItemUseRequest::WithSlot {
            slot: 13,
            type_id: 0x30CC,
            target_slot: 14,
        };
        let wire: Bytes = req.clone().into();

        assert_eq!(&wire[..], &[13, 0xCC, 0x30, 14]);
        assert_eq!(wire.len(), 4);
        assert_eq!(ItemUseRequest::try_from(wire).unwrap(), req);
        // ...and the neighbouring lengths still resolve to their own classes.
        assert!(matches!(
            ItemUseRequest::try_from(Bytes::from_static(&[13, 0, 0])).unwrap(),
            ItemUseRequest::Simple { .. }
        ));
        assert!(matches!(
            ItemUseRequest::try_from(Bytes::from_static(&[13, 0, 0, 1, 0, 0, 0])).unwrap(),
            ItemUseRequest::WithTarget { .. }
        ));
    }

    /// `cos_is_dead` gates both the inventory tint and the tooltip line, so it
    /// must be true for exactly one of the four `SRCoS.State` values.
    #[test]
    fn only_state_four_reads_as_a_dead_pet() {
        use crate::agent::character_data::{
            COS_STATE_DEAD, COS_STATE_NEVER_SUMMONED, COS_STATE_SUMMONED, COS_STATE_UNSUMMONED,
        };
        let pet = |state| ItemTypeData::CosPet {
            state,
            cos_ref_id: None,
            name: None,
            rent_seconds: None,
            extras: None,
        };

        assert!(pet(COS_STATE_DEAD).cos_is_dead());
        for alive in [
            COS_STATE_NEVER_SUMMONED,
            COS_STATE_SUMMONED,
            COS_STATE_UNSUMMONED,
        ] {
            assert!(!pet(alive).cos_is_dead(), "state {alive}");
            assert_eq!(pet(alive).cos_state(), Some(alive));
        }
        // A non-COS item has no state at all, and is never "dead".
        let potion = ItemTypeData::Expendable {
            stack_count: 1,
            assimilation_prob: None,
            mag_params: Vec::new(),
        };
        assert_eq!(potion.cos_state(), None);
        assert!(!potion.cos_is_dead());
    }

    #[test]
    fn move_request_roundtrips() {
        let request = InventoryOperationRequest::Move(InventoryMoveRequest {
            source: 13,
            target: 6,
            amount: 1,
        });
        assert_eq!(request.byte_size(), 5);
        let bytes: Bytes = request.clone().into();
        assert_eq!(bytes.as_ref(), &[0x00, 13, 6, 0x01, 0x00]);
        assert_eq!(InventoryOperationRequest::try_from(bytes).unwrap(), request);
    }

    #[test]
    fn buy_and_sell_requests_roundtrip() {
        let buy = InventoryOperationRequest::Buy(StoreBuyRequest {
            tab: 0,
            slot: 3,
            quantity: 5,
            npc_unique_id: 0x539,
        });
        let bytes: Bytes = buy.clone().into();
        assert_eq!(bytes.as_ref(), &[0x08, 0, 3, 5, 0, 0x39, 0x05, 0, 0]);
        assert_eq!(bytes[0], StoreBuyRequest::KIND);
        assert_eq!(InventoryOperationRequest::try_from(bytes).unwrap(), buy);

        let sell = InventoryOperationRequest::Sell(StoreSellRequest {
            slot: 14,
            quantity: 2,
            npc_unique_id: 0x539,
        });
        let bytes: Bytes = sell.clone().into();
        assert_eq!(bytes.as_ref(), &[0x09, 14, 2, 0, 0x39, 0x05, 0, 0]);
        assert_eq!(InventoryOperationRequest::try_from(bytes).unwrap(), sell);
    }

    #[test]
    fn buy_and_sell_responses_parse_best_effort() {
        // live capture (vSRO 1.188): 01 08 <tab 2> <slot 0> <count 1>
        // <dest 0x33> <quantity 250 LE> <unk u32 0>
        let bytes = Bytes::from_static(&[
            0x01, 0x08, 0x02, 0x00, 0x01, 0x33, 0xFA, 0x00, 0x00, 0x00, 0x00, 0x00,
        ]);
        let response = InventoryOperationResponse::try_from(bytes.clone()).unwrap();
        let op = response.operation.clone().unwrap();
        assert_eq!(op.bought(), Some((vec![0x33], 250)));
        let back: Bytes = response.into();
        assert_eq!(back, bytes);

        // a truncated tail stays raw and returns None
        let bytes = Bytes::from_static(&[0x01, 0x08, 9, 9]);
        let response = InventoryOperationResponse::try_from(bytes).unwrap();
        assert_eq!(response.operation.unwrap().bought(), None);

        // assumed sell ack: 01 09 <slot 14> <quantity u16 2> (+ tolerated tail)
        let bytes = Bytes::from_static(&[0x01, 0x09, 14, 2, 0, 7]);
        let response = InventoryOperationResponse::try_from(bytes).unwrap();
        assert_eq!(response.operation.unwrap().sold(), Some((14, 2)));
    }

    #[test]
    fn sell_ack_tail_is_npc_and_buyback_number() {
        // real capture, packet_dump/0xb034.log: 01 09 1b 0100 d7000000 01
        let bytes =
            Bytes::from_static(&[0x01, 0x09, 0x1b, 0x01, 0x00, 0xd7, 0x00, 0x00, 0x00, 0x01]);
        let response = InventoryOperationResponse::try_from(bytes.clone()).unwrap();
        let op = response.operation.clone().unwrap();
        assert_eq!(op.sold(), Some((0x1b, 1)));
        assert_eq!(op.sold_buyback(), Some((0xd7, 1)));
        assert_eq!(op, InventoryOperationResult::sell(0x1b, 1, 0xd7, 1));
        let back: Bytes = response.into();
        assert_eq!(back, bytes);

        // short (pre-tail) acks keep working and report no buyback number
        let short = Bytes::from_static(&[0x01, 0x09, 14, 2, 0]);
        let op = InventoryOperationResponse::try_from(short)
            .unwrap()
            .operation
            .unwrap();
        assert_eq!(op.sold(), Some((14, 2)));
        assert_eq!(op.sold_buyback(), None);
    }

    #[test]
    fn buyback_ack_roundtrips() {
        // xBot PacketParser.cs:2233-2245 — 01 22 <slot> <slot_buyback> <qty u16>
        let bytes = Bytes::from_static(&[0x01, 34, 0x0d, 0x02, 0x03, 0x00]);
        let response = InventoryOperationResponse::try_from(bytes.clone()).unwrap();
        assert_eq!(
            response.operation,
            Some(InventoryOperationResult::BuyBack {
                slot: 0x0d,
                slot_buyback: 2,
                quantity: 3,
            })
        );
        let back: Bytes = response.into();
        assert_eq!(back, bytes);
    }

    #[test]
    fn move_response_success_roundtrips() {
        // bool(1), op(0), source, target, amount u16, chained-record count
        let bytes = Bytes::from_static(&[0x01, 0x00, 13, 6, 0x01, 0x00, 0x00]);
        let response = InventoryOperationResponse::try_from(bytes).unwrap();
        assert_eq!(
            response,
            InventoryOperationResponse {
                result: 1,
                operation: Some(InventoryOperationResult::Move {
                    source: 13,
                    target: 6,
                    amount: 1,
                    chained: Vec::new(),
                }),
                error: None,
            }
        );
    }

    /// A two-handed equip: the server moves the weapon in and, in the same
    /// body, moves the shield out of slot 7 on its own.
    ///
    /// **These are the real captured bytes** (2026-08-26T20:50:32.313Z), so
    /// this pins the parser against the wire rather than against a reading of
    /// it. Dropping the tail is what left the shield stuck in its slot and made
    /// every later move of it fail with `0x1809` "item gone".
    #[test]
    fn a_move_ack_carries_the_servers_own_follow_up_moves() {
        let bytes = Bytes::from_static(&[
            0x01, 0x00, 0x3d, 0x06, 0x01, 0x00, 0x01, 0x00, 0x07, 0x2d, 0x00, 0x00,
        ]);
        let response = InventoryOperationResponse::try_from(bytes.clone()).unwrap();
        let Some(InventoryOperationResult::Move {
            source,
            target,
            ref chained,
            ..
        }) = response.operation
        else {
            panic!("not parsed as a move: {response:?}");
        };
        let chained = chained.clone();
        assert_eq!((source, target), (0x3d, 6), "the glaive, bag 61 -> weapon");
        assert_eq!(
            chained,
            vec![ChainedMove {
                op: 0,
                source: 7,
                target: 0x2d,
                amount: 0,
            }],
            "the shield's own move, 7 -> bag 45, must survive the parse"
        );
        // and it re-encodes to exactly what came in
        assert_eq!(Bytes::from(response), bytes);
    }

    /// A truncated tail must degrade, not panic: the count byte is the
    /// server's, and a body that does not actually carry that many records
    /// would otherwise index past the end.
    #[test]
    fn a_lying_chain_count_does_not_panic() {
        // claims 4 chained records, carries one and a half
        let bytes = Bytes::from_static(&[
            0x01, 0x00, 0x3d, 0x06, 0x01, 0x00, 0x04, 0x00, 0x07, 0x2d, 0x00, 0x00, 0x00, 0x07,
        ]);
        let response = InventoryOperationResponse::try_from(bytes).unwrap();
        let Some(InventoryOperationResult::Move { chained, .. }) = response.operation else {
            panic!("not a move");
        };
        assert_eq!(chained.len(), 1, "only the complete record is read");
    }

    /// Op 7 — `[V]`, the real bytes of a drop ack (2026-08-26T20:52:07.778Z).
    /// It echoes the slot and nothing else.
    #[test]
    fn a_drop_ack_names_the_emptied_slot() {
        let bytes = Bytes::from_static(&[0x01, 0x07, 0x20]);
        let response = InventoryOperationResponse::try_from(bytes.clone()).unwrap();
        assert_eq!(
            response.operation,
            Some(InventoryOperationResult::Drop { slot: 0x20 })
        );
        assert_eq!(Bytes::from(response), bytes);
    }

    /// Op 10, both ways: the amount as a u64, like the other gold ops
    /// `[F OpenVSRO, e404152d5]`.
    #[test]
    fn a_gold_drop_and_its_ack_name_the_amount() {
        let request = InventoryOperationRequest::DropGold(GoldDropRequest { amount: 1000 });
        let bytes: Bytes = request.clone().into();
        assert_eq!(bytes[..], [0x0A, 0xE8, 0x03, 0, 0, 0, 0, 0, 0]);
        assert_eq!(InventoryOperationRequest::try_from(bytes).unwrap(), request);

        let bytes = Bytes::from_static(&[0x01, 0x0A, 0xE8, 0x03, 0, 0, 0, 0, 0, 0]);
        let response = InventoryOperationResponse::try_from(bytes.clone()).unwrap();
        let dropped = InventoryOperationResult::DropGold { amount: 1000 };
        assert_eq!(response.operation, Some(dropped));
        assert_eq!(Bytes::from(response), bytes);
    }

    #[test]
    fn move_response_failure_carries_error_code() {
        let bytes = Bytes::from_static(&[0x02, 0x07, 0x00]);
        let response = InventoryOperationResponse::try_from(bytes).unwrap();
        assert_eq!(response.result, 2);
        assert_eq!(response.operation, None);
        assert_eq!(response.error, Some(7));
    }

    struct MockResolver(ItemClass);
    impl ItemClassResolver for MockResolver {
        fn item_class(&self, _ref_id: u32) -> ItemClass {
            self.0
        }
    }

    /// Four COS-bag ops of `docs/re/systems/pet-pick-cos.md` §3, each with
    /// the exact body the doc records — and each round-tripping, which is what
    /// proves no field was invented or dropped. The fifth is
    /// [`a_move_inside_a_pets_bag_is_op_16`].
    #[test]
    fn pick_pet_bag_ops_decode_the_documented_bodies() {
        // op 26 PetToInventory — pet slot then inventory slot (:2094-2096)
        let bytes = Bytes::from_static(&[0x01, 26, 0x39, 0x05, 0, 0, 4, 13]);
        let response = InventoryOperationResponse::try_from(bytes.clone()).unwrap();
        assert_eq!(
            response.operation,
            Some(InventoryOperationResult::PetToInventory {
                cos_unique_id: 0x539,
                pet_slot: 4,
                inventory_slot: 13,
            })
        );
        let back: Bytes = response.into();
        assert_eq!(back, bytes);

        // op 27 InventoryToPet — the two slots the other way round (:2108-2110)
        let bytes = Bytes::from_static(&[0x01, 27, 0x39, 0x05, 0, 0, 13, 4]);
        let response = InventoryOperationResponse::try_from(bytes.clone()).unwrap();
        assert_eq!(
            response.operation,
            Some(InventoryOperationResult::InventoryToPet {
                cos_unique_id: 0x539,
                inventory_slot: 13,
                pet_slot: 4,
            })
        );
        let back: Bytes = response.into();
        assert_eq!(back, bytes);
    }

    /// Ops 35 and 36 have what op 0 has: here a dress goes off to slot 13, and its
    /// attachment to slot 14.
    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_dress_takes_its_attachment_along() {
        let chained = vec![ChainedMove {
            op: 35,
            source: 2,
            target: 14,
            amount: 0,
        }];
        let off = InventoryOperationResult::AvatarToInventory {
            source: 1,
            target: 13,
            amount: 0,
            chained,
        };
        let on = InventoryOperationResult::InventoryToAvatar {
            source: 13,
            target: 0,
            amount: 0,
            chained: Vec::new(),
        };
        let off_wire = Bytes::from_static(&[1, 35, 1, 13, 0, 0, 1, 35, 2, 14, 0, 0]);
        let on_wire = Bytes::from_static(&[1, 36, 13, 0, 0, 0, 0]);
        for (wire, operation) in [(off_wire, off), (on_wire, on)] {
            let answer = InventoryOperationResponse::try_from(wire.clone()).unwrap();
            assert_eq!(answer.operation, Some(operation));
            assert_eq!(Bytes::from(answer), wire);
        }
    }

    /// Ops 26/27 carry **no** quantity, so a pet<->inventory move is
    /// whole-slot only; the move inside the bag (op 16) names one
    /// (`pet-pick-cos.md` §3, second trap). Pinned on the byte lengths so a
    /// later "helpful" quantity field cannot be added silently.
    #[test]
    fn pet_inventory_moves_carry_no_quantity() {
        let whole_slot = Bytes::from_static(&[0x01, 26, 0x39, 0x05, 0, 0, 4, 13]);
        let split = Bytes::from_static(&[0x01, 25, 0x39, 0x05, 0, 0, 3, 7, 0x05, 0x00]);
        assert_eq!(whole_slot.len(), 8);
        assert_eq!(split.len(), 10);
        for bytes in [whole_slot, split] {
            let back: Bytes = InventoryOperationResponse::try_from(bytes.clone())
                .unwrap()
                .into();
            assert_eq!(back, bytes, "op body length changed");
        }
    }

    /// Op 17 grabs straight into the pet's bag and carries a full item record
    /// behind the slot (:1983-1986), decoded through the same resolver-driven
    /// parser as op 6. Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no
    /// capture.
    #[test]
    fn ground_to_pet_carries_an_item_record() {
        // 01 11 <cosUid u32> <slot> | rent 0, ref 4, stack 2
        let bytes = Bytes::from_static(&[
            0x01, 17, 0x39, 0x05, 0, 0, 5, 0, 0, 0, 0, 0x04, 0, 0, 0, 0x02, 0,
        ]);
        let response = InventoryOperationResponse::try_from(bytes.clone()).unwrap();
        let op = response.operation.clone().unwrap();
        assert!(matches!(
            op,
            InventoryOperationResult::GroundToPet {
                cos_unique_id: 0x539,
                slot: 5,
                ..
            }
        ));
        let resolver = MockResolver(ItemClass::Expendable { tid3: 0, tid4: 0 });
        let item = op.pet_pickup_item(&resolver).unwrap();
        assert_eq!(item.slot, 5);
        assert_eq!(item.ref_id, 4);
        let written = InventoryOperationResult::pet_pickup(0x539, &item, &resolver);
        assert_eq!(written, Some(op));
        let back: Bytes = response.into();
        assert_eq!(back, bytes);
    }

    /// A pet picks up for its owner what that one would get itself (op 6), gold
    /// under the gold slot as well. Witness: OpenVSRO alone,
    /// `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_pet_picks_up_for_its_owner() {
        let resolver = MockResolver(ItemClass::Expendable { tid3: 0, tid4: 0 });
        let read = |bytes: &'static [u8]| {
            let response = InventoryOperationResponse::try_from(Bytes::from_static(bytes)).unwrap();
            let op = response.operation.clone().unwrap();
            let back: Bytes = response.into();
            assert_eq!(back, bytes);
            op
        };
        let gold = read(&[0x01, 28, 0x39, 0x05, 0, 0, 0xFE, 0x2C, 0, 0, 0]);
        assert_eq!(gold.pickup_gold(), Some(44));
        assert_eq!(gold.pickup_item(&resolver), None);

        let grabbed = read(&[
            0x01, 28, 0x39, 0x05, 0, 0, 13, 0, 0, 0, 0, 0x04, 0, 0, 0, 0x02, 0,
        ]);
        assert_eq!(grabbed.pickup_gold(), None);
        let item = grabbed.pickup_item(&resolver).unwrap();
        assert_eq!((item.slot, item.ref_id), (13, 4));
        let own = InventoryOperationResult::pickup(&item, &resolver).unwrap();
        assert_eq!(own.by_pet(0x539), grabbed);
    }

    /// An item that changes its bag goes whole, so none of the two names a
    /// quantity. Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_slot_goes_into_a_pets_bag_and_out_of_it() {
        let put = InventoryOperationRequest::InventoryToPet(PetBagPutRequest {
            cos_unique_id: 0x539,
            inventory_slot: 13,
            pet_slot: 4,
        });
        let bytes: Bytes = put.clone().into();
        assert_eq!(bytes.as_ref(), &[27, 0x39, 0x05, 0, 0, 13, 4]);
        assert_eq!(InventoryOperationRequest::try_from(bytes).unwrap(), put);

        let take = InventoryOperationRequest::PetToInventory(PetBagTakeRequest {
            cos_unique_id: 0x539,
            pet_slot: 4,
            inventory_slot: 13,
        });
        let bytes: Bytes = take.clone().into();
        assert_eq!(bytes.as_ref(), &[26, 0x39, 0x05, 0, 0, 4, 13]);
        assert_eq!(InventoryOperationRequest::try_from(bytes).unwrap(), take);
    }

    #[test]
    fn pickup_response_accessors() {
        // gold pile: op 6, gold pseudo-slot, u32 amount
        let bytes = Bytes::from_static(&[0x01, 0x06, 0xFE, 0x2C, 0, 0, 0]);
        let response = InventoryOperationResponse::try_from(bytes.clone()).unwrap();
        let op = response.operation.clone().unwrap();
        assert_eq!(op.pickup_gold(), Some(44));
        assert!(op
            .pickup_item(&MockResolver(ItemClass::Equipment))
            .is_none());
        let back: Bytes = response.into();
        assert_eq!(back, bytes);

        // expendable item: op 6, slot, rent 0, ref id, stack u16
        let bytes = Bytes::from_static(&[0x01, 0x06, 13, 0, 0, 0, 0, 0x04, 0, 0, 0, 0x02, 0]);
        let response = InventoryOperationResponse::try_from(bytes).unwrap();
        let op = response.operation.unwrap();
        let item = op
            .pickup_item(&MockResolver(ItemClass::Expendable { tid3: 0, tid4: 0 }))
            .unwrap();
        assert_eq!(item.slot, 13);
        assert_eq!(item.ref_id, 4);
        assert_eq!(
            item.data,
            ItemTypeData::Expendable {
                stack_count: 2,
                assimilation_prob: None,
                mag_params: Vec::new()
            }
        );
        assert_eq!(op.pickup_gold(), None);

        // equipment item (live capture): opt_level, variance, durability,
        // sockets — must NOT be misread as a giant stack
        let bytes = Bytes::from_static(&[
            0x01, 0x06, 24, 0, 0, 0, 0, 0xC3, 0x05, 0, 0, // rent 0, ref 1475
            0x00, 0xC3, 0x84, 0x47, 0x12, 0, 0, 0, 0, // opt 0, variance
            0x2C, 0, 0, 0, // durability 44
            0x00, 0x01, 0x00, 0x02, 0x00, // magparams 0, socket tag/count, elixir tag/count
        ]);
        let response = InventoryOperationResponse::try_from(bytes).unwrap();
        let op = response.operation.unwrap();
        let item = op.pickup_item(&MockResolver(ItemClass::Equipment)).unwrap();
        assert_eq!(item.ref_id, 1475);
        assert!(
            matches!(item.data, ItemTypeData::Equipment(ref eq) if eq.opt_level == 0 && eq.durability == 44)
        );

        // unknown op stays raw and round-trips
        let bytes = Bytes::from_static(&[0x01, 0x0A, 1, 2, 3]);
        let response = InventoryOperationResponse::try_from(bytes.clone()).unwrap();
        assert!(matches!(
            response.operation,
            Some(InventoryOperationResult::Unknown { op: 0x0A, .. })
        ));
        let back: Bytes = response.into();
        assert_eq!(back, bytes);
    }

    #[test]
    fn equip_and_unequip_parse() {
        let equip = EntityEquip::try_from(Bytes::from_static(&[
            0x39, 0x05, 0, 0, 6, 0x81, 0x0E, 0, 0, 1,
        ]))
        .unwrap();
        assert_eq!(equip.unique_id, 0x539);
        assert_eq!(equip.slot, 6);
        assert_eq!(equip.ref_id, 3713);
        assert_eq!(equip.opt_level, Some(1));

        let unequip =
            EntityUnequip::try_from(Bytes::from_static(&[0x39, 0x05, 0, 0, 6, 0x81, 0x0E, 0, 0]))
                .unwrap();
        assert_eq!(unequip.unique_id, 0x539);
        assert_eq!(unequip.slot, 6);
        assert_eq!(unequip.ref_id, 3713);
    }

    #[test]
    fn storage_requests_roundtrip() {
        // layouts from xBot's MoveItem(..., uint uniqueID) overload:
        // type, slotInitial, slotFinal, npc u32
        let deposit = InventoryOperationRequest::InventoryToStorage(StoragePutRequest {
            source: 14,
            target: 3,
            npc_unique_id: 0x539,
        });
        let bytes: Bytes = deposit.clone().into();
        assert_eq!(bytes.as_ref(), &[0x02, 14, 3, 0x39, 0x05, 0, 0]);
        assert_eq!(InventoryOperationRequest::try_from(bytes).unwrap(), deposit);

        let withdraw = InventoryOperationRequest::StorageToInventory(StorageTakeRequest {
            source: 3,
            target: 14,
            npc_unique_id: 0x539,
        });
        let bytes: Bytes = withdraw.clone().into();
        assert_eq!(bytes.as_ref(), &[0x03, 3, 14, 0x39, 0x05, 0, 0]);
        assert_eq!(
            InventoryOperationRequest::try_from(bytes).unwrap(),
            withdraw
        );

        // gold DEPOSIT is op 12 (inventory -> storage); op 11 is the withdraw.
        // Nine bytes, not thirteen: the gold arm carries no NPC id — two
        // captured frames say so (`0c 0b00000000000000`), and the session the
        // server books against is the one 0x703C opened.
        let gold = StorageGoldPutRequest { amount: 1000 };
        let gold = InventoryOperationRequest::InventoryGoldToStorage(gold);
        let bytes: Bytes = gold.clone().into();
        assert_eq!(bytes.as_ref(), &[0x0C, 0xE8, 0x03, 0, 0, 0, 0, 0, 0]);
        assert_eq!(InventoryOperationRequest::try_from(bytes).unwrap(), gold);
    }

    #[test]
    fn storage_responses_roundtrip() {
        // deposit ack: 01 02 <inventory slot 14> <storage slot 3>
        let bytes = Bytes::from_static(&[0x01, 0x02, 14, 3]);
        let response = InventoryOperationResponse::try_from(bytes.clone()).unwrap();
        assert_eq!(
            response.operation,
            Some(InventoryOperationResult::InventoryToStorage {
                source: 14,
                target: 3
            })
        );
        let back: Bytes = response.into();
        assert_eq!(back, bytes);

        // withdraw ack: 01 03 <storage slot 3> <inventory slot 14>
        let bytes = Bytes::from_static(&[0x01, 0x03, 3, 14]);
        let response = InventoryOperationResponse::try_from(bytes).unwrap();
        assert_eq!(
            response.operation,
            Some(InventoryOperationResult::StorageToInventory {
                source: 3,
                target: 14
            })
        );

        // within-storage move ack: 01 01 <source> <target> <amount u16>
        let bytes = Bytes::from_static(&[0x01, 0x01, 2, 7, 5, 0]);
        let response = InventoryOperationResponse::try_from(bytes.clone()).unwrap();
        assert_eq!(
            response.operation,
            Some(InventoryOperationResult::StorageToStorage {
                source: 2,
                target: 7,
                amount: 5
            })
        );
        let back: Bytes = response.into();
        assert_eq!(back, bytes);

        // gold acks carry only the amount; 11 = out of storage, 12 = into it
        let bytes = Bytes::from_static(&[0x01, 0x0B, 0xE8, 0x03, 0, 0, 0, 0, 0, 0]);
        let response = InventoryOperationResponse::try_from(bytes).unwrap();
        assert_eq!(
            response.operation,
            Some(InventoryOperationResult::StorageGoldToInventory { amount: 1000 })
        );
        let bytes = Bytes::from_static(&[0x01, 0x0C, 0xE8, 0x03, 0, 0, 0, 0, 0, 0]);
        let response = InventoryOperationResponse::try_from(bytes).unwrap();
        assert_eq!(
            response.operation,
            Some(InventoryOperationResult::InventoryGoldToStorage { amount: 1000 })
        );

        // a truncated storage ack degrades to Unknown instead of erroring
        let bytes = Bytes::from_static(&[0x01, 0x02, 14]);
        let response = InventoryOperationResponse::try_from(bytes).unwrap();
        assert!(matches!(
            response.operation,
            Some(InventoryOperationResult::Unknown { op: 2, .. })
        ));
    }

    #[test]
    fn repair_request_and_response_roundtrip() {
        let one = ItemRepairRequest::One {
            slot: 3,
            npc_unique_id: 343,
        };
        let bytes: Bytes = one.clone().into();
        assert_eq!(&bytes[..], &[0x57, 0x01, 0, 0, 1, 3]);
        let decoded: ItemRepairRequest = bytes.try_into().unwrap();
        assert_eq!(decoded, one);

        let all = ItemRepairRequest::All { npc_unique_id: 343 };
        let bytes: Bytes = all.clone().into();
        assert_eq!(&bytes[..], &[0x57, 0x01, 0, 0, 2]);
        let decoded: ItemRepairRequest = bytes.try_into().unwrap();
        assert_eq!(decoded, all);

        for (wire, error) in [(&[1][..], None), (&[2, 7, 0x1C], Some(0x1C07))] {
            let wire = Bytes::from_static(wire);
            let response = ItemRepairResponse::try_from(wire.clone()).unwrap();
            assert_eq!(response.is_success(), error.is_none());
            assert_eq!(response.error, error);
            let back: Bytes = response.into();
            assert_eq!(back, wire);
        }
    }

    /// #454: the body is switched on item class. One wire vector per builder,
    /// slot 13 = the first bag slot (already the `+0x0D`-biased wire number).
    #[test]
    fn item_use_request_roundtrips_per_variant() {
        // General builder with no target set — HP potion (type_id 0x08EC).
        let simple = ItemUseRequest::Simple {
            slot: 13,
            type_id: 0x08EC,
        };
        let bytes: Bytes = simple.clone().into();
        assert_eq!(bytes.as_ref(), &[13, 0xEC, 0x08]);
        assert_eq!(ItemUseRequest::try_from(bytes).unwrap(), simple);

        // General builder with a target — slot, type_id, target u32 LE.
        let targeted = ItemUseRequest::WithTarget {
            slot: 14,
            type_id: 0x08EC,
            target: 0x0000_2A1F,
        };
        let bytes: Bytes = targeted.clone().into();
        assert_eq!(bytes.as_ref(), &[14, 0xEC, 0x08, 0x1F, 0x2A, 0x00, 0x00]);
        assert_eq!(ItemUseRequest::try_from(bytes).unwrap(), targeted);

        // Name builder — slot, type_id, then a u16 length + ASCII.
        let named = ItemUseRequest::WithName {
            slot: 15,
            type_id: 0x09EC,
            name: "Jangan".to_string(),
        };
        let bytes: Bytes = named.clone().into();
        assert_eq!(
            bytes.as_ref(),
            &[15, 0xEC, 0x09, 0x06, 0x00, b'J', b'a', b'n', b'g', b'a', b'n']
        );
        assert_eq!(ItemUseRequest::try_from(bytes).unwrap(), named);
    }

    /// Two letters are as long as a target. The lowest bit is set for the goods of the mall.
    #[test]
    fn two_letters_to_all_players_are_no_target() {
        for type_id in [GLOBAL_CHAT, GLOBAL_CHAT | 1] {
            let said = ItemUseRequest::WithName {
                slot: 15,
                type_id,
                name: "Hi".to_string(),
            };
            let bytes = Bytes::from(said.clone());
            assert_eq!(ItemUseRequest::try_from(bytes).unwrap(), said);
        }
    }

    /// Nor are 254 letters the picture of a crest.
    #[test]
    fn a_crest_is_as_long_as_a_long_line_to_all_players() {
        let crest = ItemUseRequest::WithCrest {
            slot: 15,
            type_id: CREST,
            picture: Box::new([9; 256]),
        };
        let said = ItemUseRequest::WithName {
            slot: 15,
            type_id: GLOBAL_CHAT,
            name: "a".repeat(254),
        };
        for request in [crest, said] {
            let bytes = Bytes::from(request.clone());
            assert_eq!(bytes.len(), 259);
            assert_eq!(ItemUseRequest::try_from(bytes).unwrap(), request);
        }
    }

    /// Witness: the original's server reads these two behind the type [F OpenVSRO, e404152d5].
    /// With the fortress 6 the body is as long as that of a name of six letters.
    #[test]
    fn an_item_that_builds_names_a_place() {
        let request = ItemUseRequest::WithPlace {
            slot: 14,
            type_id: 0x41EC,
            fortress: 6,
            place: 0x0102,
        };
        let body = Bytes::from(request.clone());
        let wire = [14, 0xEC, 0x41, 6, 0, 0, 0, 2, 1, 0, 0];
        assert_eq!(body.as_ref(), wire);
        assert_eq!(ItemUseRequest::try_from(body).unwrap(), request);
    }

    /// Witness: the original's server reads these behind the type [F OpenVSRO, e404152d5]. With
    /// the fortress 16 the body is as long as that of a name of 16 letters.
    #[test]
    fn an_item_that_brings_a_guard_names_a_spot() {
        for type_id in SUMMONS {
            let request = ItemUseRequest::WithSpot {
                slot: 14,
                type_id,
                fortress: 16,
                region: 0x60A8,
                spot: [1.0, -2.0, 0.5],
            };
            let body = Bytes::from(request.clone());
            let [low, high] = type_id.to_le_bytes();
            let mut wire = vec![14, low, high, 16, 0, 0, 0, 0xA8, 0x60];
            wire.extend([0, 0, 0x80, 0x3F, 0, 0, 0, 0xC0, 0, 0, 0, 0x3F]);
            assert_eq!(body.as_ref(), wire);
            assert_eq!(ItemUseRequest::try_from(body).unwrap(), request);
        }
    }

    /// Three letters behind another type are still a name.
    ///
    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn other_looks_are_a_model_and_a_shape() {
        let looks = ItemUseRequest::WithLooks {
            slot: 15,
            type_id: OTHER_LOOKS | 1,
            model: 1907,
            scale: 0x31,
        };
        let bytes = Bytes::from(looks.clone());
        assert_eq!(bytes.as_ref(), &[15, 0xED, 0x4E, 0x73, 0x07, 0, 0, 0x31]);
        assert_eq!(ItemUseRequest::try_from(bytes).unwrap(), looks);
        let named = Bytes::from_static(b"\x0F\xEC\x09\x03\0Jan");
        assert!(matches!(
            ItemUseRequest::try_from(named).unwrap(),
            ItemUseRequest::WithName { .. }
        ));
    }

    /// A truncated or over-long name must not silently become a short packet —
    /// sending a body the server reads past is exactly the #215 failure mode.
    #[test]
    fn item_use_request_rejects_a_malformed_name_body() {
        // len says 6, only 3 bytes follow.
        let wire = Bytes::from_static(&[15, 0xEC, 0x09, 0x06, 0x00, b'J', b'a', b'n', b'g']);
        assert!(ItemUseRequest::try_from(wire).is_err());
        // len says 2, but 4 bytes follow. (Deliberately 9 bytes long: at
        // exactly 7 the length rule reads the body as `WithTarget`, which is
        // the documented ambiguity, not a malformed body.)
        let wire = Bytes::from_static(&[15, 0xEC, 0x09, 0x02, 0x00, b'J', b'a', b'n', b'g']);
        assert!(ItemUseRequest::try_from(wire).is_err());
    }

    #[test]
    fn item_use_response_success_and_error_roundtrip() {
        // success: 01 <slot> <remaining u16> <type_id u16>
        let bytes = Bytes::from_static(&[0x01, 13, 0x04, 0x00, 0xEC, 0x08]);
        let response = ItemUseResponse::try_from(bytes.clone()).unwrap();
        assert_eq!(
            response,
            ItemUseResponse::Success {
                slot: 13,
                remaining: 4,
                type_id: 0x08EC,
            }
        );
        let back: Bytes = response.into();
        assert_eq!(back, bytes);

        // failure: 02 <code u16> — reuse-delay (on cooldown)
        let bytes = Bytes::from_static(&[0x02, 0x5B, 0x18]);
        let response = ItemUseResponse::try_from(bytes.clone()).unwrap();
        assert_eq!(
            response,
            ItemUseResponse::Error {
                code: ITEM_USE_ERROR_REUSE_DELAY
            }
        );
        let back: Bytes = response.into();
        assert_eq!(back, bytes);
    }

    /// All five `packet_dump/0x3052.log` bodies: 5 bytes each, slot 6 is the
    /// weapon and slot 1 the chest, both wearing down over the session.
    #[test]
    fn inventory_durability_update_decodes_live_captures() {
        for (wire, slot, durability) in [
            ([0x06u8, 0x31, 0, 0, 0], 6u8, 49u32),
            ([0x01, 0x2F, 0, 0, 0], 1, 47),
            ([0x01, 0x2E, 0, 0, 0], 1, 46),
            ([0x06, 0x44, 0, 0, 0], 6, 68),
            ([0x06, 0x43, 0, 0, 0], 6, 67),
        ] {
            let bytes = Bytes::copy_from_slice(&wire);
            let decoded = InventoryItemDurabilityUpdate::try_from(bytes.clone()).unwrap();
            assert_eq!((decoded.slot, decoded.durability), (slot, durability));
            let back: Bytes = decoded.into();
            assert_eq!(back, bytes);
        }
    }

    /// The second byte is a mask, so the single-bit forms must still decode and
    /// re-encode byte-exactly — including the one real capture of this opcode
    /// in the workspace, a 3-byte COS push.
    #[test]
    fn single_bit_masks_round_trip() {
        // quantity u16 (0x08)
        let bytes = Bytes::from_static(&[0x0D, 0x08, 0x09, 0x00]);
        let decoded = InventoryItemUpdate::try_from(bytes.clone()).unwrap();
        assert_eq!(decoded.slot, 13);
        assert_eq!((decoded.quantity, decoded.cos_state), (Some(9), None));
        assert_eq!(Bytes::from(decoded), bytes);

        // COS state u8 (0x40), 4 = dead — the body of `packet_dump/0x3040.log`
        let bytes = Bytes::from_static(&[0x17, 0x40, 0x04]);
        let decoded = InventoryItemUpdate::try_from(bytes.clone()).unwrap();
        assert_eq!((decoded.slot, decoded.cos_state), (0x17, Some(4)));
        assert_eq!(Bytes::from(decoded), bytes);
    }

    /// The reason this type was rewritten: a combined mask used to decode to
    /// "unknown type, no fields" and drop everything it carried. `0x18` is
    /// durability **and** quantity, in the original's block order.
    #[test]
    fn a_combined_mask_yields_every_block_it_announces() {
        let bytes = Bytes::from_static(&[
            0x0D, 0x18, // slot 13, mask = QUANTITY | DURABILITY
            0x09, 0x00, // quantity 9   (0x08 comes first)
            0x2E, 0x00, 0x00, 0x00, // durability 46
        ]);
        let decoded = InventoryItemUpdate::try_from(bytes.clone()).unwrap();
        assert_eq!(decoded.quantity, Some(9));
        assert_eq!(decoded.durability, Some(46));
        assert_eq!(Bytes::from(decoded), bytes);
    }

    /// All eight blocks at once, in the order the original reads them. This is
    /// the test that pins the order: swap any two and the round trip breaks.
    #[test]
    fn every_block_in_the_original_s_order() {
        let bytes = Bytes::from_static(&[
            0x0D, 0xFF, // every bit
            0x01, 0x02, 0x03, 0x04, // 0x01 u32
            0x07, // 0x02 plus
            0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, // 0x04 variance
            0x09, 0x00, // 0x08 quantity
            0x2E, 0x00, 0x00, 0x00, // 0x10 durability
            0x02, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, // 0x20 count + 2 records
            0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, //
            0x02, // 0x40 cos state
            0x3C, 0x00, 0x00, 0x00, // 0x80 duration seconds
        ]);
        let decoded = InventoryItemUpdate::try_from(bytes.clone()).unwrap();
        assert_eq!(decoded.unknown01, Some(0x04030201));
        assert_eq!(decoded.plus, Some(7));
        assert_eq!(decoded.variance, Some(0x1817161514131211));
        assert_eq!(decoded.quantity, Some(9));
        assert_eq!(decoded.durability, Some(46));
        assert_eq!(decoded.magic_options.as_deref().map(<[u64]>::len), Some(2));
        assert_eq!(decoded.cos_state, Some(2));
        assert_eq!(decoded.duration_seconds, Some(60));
        assert_eq!(decoded.byte_size(), bytes.len());
        assert_eq!(Bytes::from(decoded), bytes);
    }

    /// A body that stops inside a block the mask announced is an error, not a
    /// silent zero — and a magic-param count above the original's own assert
    /// (`m_btMagicParamNum <= MAX_MAGPARAM_PER_ITEM`) is refused.
    #[test]
    fn a_truncated_or_overlong_body_is_refused() {
        // mask says durability, body has two of the four bytes
        assert!(
            InventoryItemUpdate::try_from(Bytes::from_static(&[0x0D, 0x10, 0x2E, 0x00])).is_err()
        );
        // count 13 > MAX_MAGPARAM_PER_ITEM
        assert!(InventoryItemUpdate::try_from(Bytes::from_static(&[0x0D, 0x20, 0x0D])).is_err());
        // mask 0 is a legal "nothing changed" push and keeps the mask readable
        let decoded = InventoryItemUpdate::try_from(Bytes::from_static(&[0x0F, 0x00])).unwrap();
        assert_eq!((decoded.slot, decoded.mask), (0x0F, 0));
    }

    /// 0x3092 is always the bag and its new slot count, the storage's too.
    #[test]
    fn inventory_capacity_update_is_a_bag_and_its_count() {
        for bytes in [[0x01, 0x6D], [0x02, 0x96]] {
            assert_eq!(
                crate::judge::judge(0x3092, &bytes),
                crate::judge::Verdict::Exact,
                "{bytes:02x?}"
            );
        }
    }

    /// The gold arm carries no NPC id. Two captured op-12 frames and eight
    /// op-13 frames are all nine bytes — `op + u64` — and a body with the NPC
    /// id this type used to declare would be thirteen.
    #[test]
    fn the_gold_ops_are_nine_bytes_like_the_capture() {
        for (req, want) in [
            (
                InventoryOperationRequest::InventoryGoldToStorage(StorageGoldPutRequest {
                    amount: 11,
                }),
                &[0x0c, 0x0b, 0, 0, 0, 0, 0, 0, 0][..],
            ),
            (
                InventoryOperationRequest::InventoryGoldToExchange(ExchangeGoldRequest {
                    amount: 100,
                }),
                &[0x0d, 0x64, 0, 0, 0, 0, 0, 0, 0][..],
            ),
        ] {
            let wire: Bytes = req.clone().into();
            assert_eq!(&wire[..], want);
            assert_eq!(wire.len(), 9);
            assert_eq!(InventoryOperationRequest::try_from(wire).unwrap(), req);
        }
    }

    /// Our side of a trade in the bytes vSRO took and answered
    /// (packet_dump/admin6 and admin4, 2026-08-20), and op 4 without the number,
    /// which the server does not read. The sub-kinds stand for their op bytes.
    #[test]
    fn the_exchange_ops_read_as_captured() {
        use crate::judge::decode_exact_as;
        type Request = InventoryOperationRequest;
        let put = |source, number| {
            Request::InventoryToExchange(ExchangePutRequest {
                source,
                number: LastByte(number),
            })
        };
        let take_back = Request::ExchangeToInventory(ExchangeTakeBackRequest { number: 0 });
        let gold = Request::InventoryGoldToExchange(ExchangeGoldRequest { amount: 5000 });
        const PUT: u8 = ExchangePutRequest::KIND;
        const TAKE_BACK: u8 = ExchangeTakeBackRequest::KIND;
        const GOLD: u8 = ExchangeGoldRequest::KIND;
        for (body, request) in [
            (&[PUT, 0x29, 0][..], put(0x29, Some(0))),
            (&[PUT, 0x19, 1], put(0x19, Some(1))),
            (&[PUT, 0x29], put(0x29, None)),
            (&[TAKE_BACK, 0], take_back),
            (&[GOLD, 0x88, 0x13, 0, 0, 0, 0, 0, 0], gold),
        ] {
            assert_eq!(decode_exact_as(body), Ok(request), "{body:02x?}");
        }
        assert_eq!((PUT, TAKE_BACK, GOLD), (4, 5, 13));

        use InventoryOperationResult::*;
        for (body, operation) in [
            (
                &[1, 4, 0x29, 0][..],
                InventoryToExchange {
                    source: 0x29,
                    number: 0,
                },
            ),
            (
                &[1, 4, 0x19, 1],
                InventoryToExchange {
                    source: 0x19,
                    number: 1,
                },
            ),
            (&[1, 5, 0], ExchangeToInventory { number: 0 }),
            (
                &[1, 13, 0x88, 0x13, 0, 0, 0, 0, 0, 0],
                InventoryGoldToExchange { amount: 5000 },
            ),
        ] {
            let wire = Bytes::from_static(body);
            let answer = InventoryOperationResponse::try_from(wire.clone()).unwrap();
            assert_eq!(answer.operation, Some(operation));
            assert_eq!(Bytes::from(answer), wire);
        }
    }

    /// The last piece of a stack is used: packet_dump/0xb034.log, 2026-08-17.
    #[test]
    fn a_removed_item_names_its_slot() {
        let wire = Bytes::from_static(&[1, 15, 0x19, 2]);
        let answer = InventoryOperationResponse::try_from(wire.clone()).unwrap();
        assert_eq!(
            answer.operation,
            Some(InventoryOperationResult::Removed {
                slot: 0x19,
                kind: 2
            })
        );
        assert_eq!(Bytes::from(answer), wire);
    }

    /// An item that the server gives is read like one from the ground. Here it
    /// gives 50 pieces of item 4, which are in slot 13 now.
    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture has one.
    #[test]
    fn a_given_item_is_read_like_a_pickup() {
        let resolver = MockResolver(ItemClass::Expendable { tid3: 0, tid4: 0 });
        let potions = InventoryItem {
            slot: 13,
            rent: RentInfo::default(),
            ref_id: 4,
            data: ItemTypeData::Expendable {
                stack_count: 50,
                assimilation_prob: None,
                mag_params: Vec::new(),
            },
        };
        let wire = Bytes::from_static(&[1, 14, 13, 0, 0, 0, 0, 0, 4, 0, 0, 0, 50, 0]);
        let answer = InventoryOperationResponse::try_from(wire.clone()).unwrap();
        let given = InventoryOperationResult::given(&potions, &resolver).unwrap();
        assert_eq!(given.pickup_item(&resolver), Some(potions));
        assert_eq!(answer.operation, Some(given));
        assert_eq!(Bytes::from(answer), wire);
    }

    /// The five guild-warehouse ops, as the server reads them
    /// `[F OpenVSRO, 3fd41c714]`. No capture holds one: none of the 99 captured
    /// 0x7034 frames carries op 29..=33.
    #[test]
    fn the_guild_warehouse_ops_roundtrip_their_claimed_shapes() {
        let cases: Vec<(InventoryOperationRequest, Vec<u8>)> = vec![
            (
                InventoryOperationRequest::GuildStorageToGuildStorage(GuildStorageMoveRequest(
                    StorageMoveRequest {
                        source: 0x0d,
                        target: 0x0e,
                        amount: 1,
                        npc_unique_id: 0x0001_60AA,
                    },
                )),
                vec![29, 0x0d, 0x0e, 0x01, 0x00, 0xAA, 0x60, 0x01, 0x00],
            ),
            (
                InventoryOperationRequest::InventoryToGuildStorage(GuildStoragePutRequest(
                    StoragePutRequest {
                        source: 0x0d,
                        target: 0x00,
                        npc_unique_id: 0x0001_60AA,
                    },
                )),
                vec![30, 0x0d, 0x00, 0xAA, 0x60, 0x01, 0x00],
            ),
            (
                InventoryOperationRequest::GuildStorageToInventory(GuildStorageTakeRequest(
                    StorageTakeRequest {
                        source: 0x00,
                        target: 0x0d,
                        npc_unique_id: 0x0001_60AA,
                    },
                )),
                vec![31, 0x00, 0x0d, 0xAA, 0x60, 0x01, 0x00],
            ),
            (
                InventoryOperationRequest::InventoryGoldToGuildStorage(GuildStorageGoldPutRequest(
                    StorageGoldPutRequest { amount: 500 },
                )),
                vec![32, 0xf4, 0x01, 0, 0, 0, 0, 0, 0],
            ),
            (
                InventoryOperationRequest::GuildStorageGoldToInventory(
                    GuildStorageGoldTakeRequest(StorageGoldTakeRequest { amount: 500 }),
                ),
                vec![33, 0xf4, 0x01, 0, 0, 0, 0, 0, 0],
            ),
        ];
        for (req, want) in cases {
            let wire: Bytes = req.clone().into();
            assert_eq!(&wire[..], &want[..], "{req:?}");
            assert_eq!(InventoryOperationRequest::try_from(wire).unwrap(), req);
        }
    }

    /// The acks for the same five ops, read the way xBot reads them.
    #[test]
    fn the_guild_warehouse_acks_decode_their_claimed_shapes() {
        let ok = |body: &[u8]| {
            let mut v = vec![0x01u8];
            v.extend_from_slice(body);
            InventoryOperationResponse::try_from(Bytes::from(v)).unwrap()
        };
        let success = |r: InventoryOperationResponse| {
            assert_eq!(r.result, 1, "the fixture builds a success ack");
            r.operation.expect("a success ack carries its operation")
        };
        assert_eq!(
            success(ok(&[29, 0x0d, 0x0e, 0x01, 0x00])),
            InventoryOperationResult::GuildStorageToGuildStorage {
                source: 0x0d,
                target: 0x0e,
                amount: 1,
            }
        );
        assert_eq!(
            success(ok(&[30, 0x0d, 0x00])),
            InventoryOperationResult::InventoryToGuildStorage {
                source: 0x0d,
                target: 0x00,
            }
        );
        assert_eq!(
            success(ok(&[31, 0x00, 0x0d])),
            InventoryOperationResult::GuildStorageToInventory {
                source: 0x00,
                target: 0x0d,
            }
        );
        assert_eq!(
            success(ok(&[32, 0xf4, 0x01, 0, 0, 0, 0, 0, 0])),
            InventoryOperationResult::InventoryGoldToGuildStorage { amount: 500 }
        );
        assert_eq!(
            success(ok(&[33, 0xf4, 0x01, 0, 0, 0, 0, 0, 0])),
            InventoryOperationResult::GuildStorageGoldToInventory { amount: 500 }
        );
    }

    #[test]
    fn a_buy_answer_is_built_in_the_captured_shape() {
        // packet_dump/0xb034.log, 2026-08-18 (vSRO)
        let captured = Bytes::from_static(&[
            0x01, 0x08, 0x00, 0x00, 0x01, 0x17, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00,
        ]);
        let built: Bytes = InventoryOperationResponse {
            result: 1,
            operation: Some(InventoryOperationResult::buy(0, 0, &[0x17], 3)),
            error: None,
        }
        .into();
        assert_eq!(built, captured);
        let read = InventoryOperationResponse::try_from(captured).unwrap();
        assert_eq!(read.operation.unwrap().bought(), Some((vec![0x17], 3)));

        // two pieces in two slots: a block for each
        let InventoryOperationResult::Buy { tail } =
            InventoryOperationResult::buy(0, 6, &[0x0E, 0x0F], 2)
        else {
            unreachable!("buy builds a Buy");
        };
        assert_eq!(
            &tail[..],
            &[0, 6, 2, 0x0E, 0x0F, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn an_item_use_effect_is_eight_bytes() {
        // packet_dump/0x305c.log, 2026-08-17 (vSRO): HP potion ref 4
        let captured = Bytes::from_static(&[0x1C, 0xEB, 0x01, 0x00, 0x04, 0x00, 0x00, 0x00]);
        let effect = ItemUseEffect::try_from(captured.clone()).unwrap();
        assert_eq!(
            effect,
            ItemUseEffect {
                unique_id: 0x0001_EB1C,
                ref_id: 4
            }
        );
        let back: Bytes = effect.into();
        assert_eq!(back, captured);
    }

    /// `body` through the opcode table: read to its end, then written back.
    fn written_back(opcode: u16, body: &[u8]) -> Bytes {
        let packet = crate::judge::decode_exact(opcode, body).expect("read to its end");
        packet.into_serialize().1
    }

    /// Op 1 names the amount in front of the NPC `[F OpenVSRO, e404152d5]`; no
    /// capture holds one.
    #[test]
    fn a_move_inside_the_storage_names_its_amount() {
        let body = [1, 2, 7, 5, 0, 0x39, 0x05, 0, 0];
        assert_eq!(written_back(0x7034, &body)[..], body);
    }

    /// A move inside a pet's bag is op 16, in the request and in its answer
    /// `[F OpenVSRO, e404152d5]`; no capture holds one.
    #[test]
    fn a_move_inside_a_pets_bag_is_op_16() {
        let body = [16, 0x39, 0x05, 0, 0, 3, 7, 5, 0];
        assert_eq!(written_back(0x7034, &body)[..], body);

        let answer = [&[1], &body[..]].concat();
        let response = InventoryOperationResponse::try_from(Bytes::from(answer)).unwrap();
        assert_eq!(
            response.operation,
            Some(InventoryOperationResult::PetToPet {
                cos_unique_id: 0x539,
                source: 3,
                target: 7,
                amount: 5,
            })
        );
    }

    /// What a transport throws away is named alike in the request and in its answer.
    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_transport_throws_away_with_op_18() {
        let body = [18, 0x39, 0x05, 0, 0, 3];
        assert_eq!(written_back(0x7034, &body)[..], body);

        let answer = [&[1], &body[..]].concat();
        let response = InventoryOperationResponse::try_from(Bytes::from(answer.clone())).unwrap();
        let dropped = InventoryOperationResult::PetToGround {
            cos_unique_id: 0x539,
            slot: 3,
        };
        assert_eq!(response.operation, Some(dropped));
        assert_eq!(written_back(0xB034, &answer)[..], answer);
    }

    /// A buy-back names the NPC and the place in the list. Only a refusal is
    /// answered with 0xB168 `[F OpenVSRO, e404152d5]`; no capture holds either.
    #[test]
    fn a_buy_back_has_a_request_of_its_own() {
        let body = [0xD7, 0, 0, 0, 2];
        assert_eq!(written_back(0x7168, &body)[..], body);
        let refused = [2, 0xD3, 0x18];
        assert_eq!(written_back(0xB168, &refused)[..], refused);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_trade_good_is_bought_into_a_pet_and_sold_from_it() {
        use crate::agent::both_ways;
        let (cos_unique_id, npc_unique_id) = (0x0102, 0x0304);
        let answer = |operation| InventoryOperationResponse {
            result: 1,
            operation: Some(operation),
            error: None,
        };

        let buy = InventoryOperationRequest::BuyIntoPet(CargoBuyRequest {
            cos_unique_id,
            tab: 0,
            slot: 3,
            quantity: 200,
            npc_unique_id,
        });
        both_ways(buy, &[19, 2, 1, 0, 0, 0, 3, 200, 0, 4, 3, 0, 0]);
        let bought = InventoryOperationResult::BuyIntoPet {
            cos_unique_id,
            tab: 0,
            slot: 3,
            destinations: vec![7],
            quantity: 200,
        };
        both_ways(answer(bought), &[1, 19, 2, 1, 0, 0, 0, 3, 1, 7, 200, 0]);

        let sell = InventoryOperationRequest::SellFromPet(CargoSellRequest {
            cos_unique_id,
            slot: 7,
            quantity: 200,
            npc_unique_id,
        });
        both_ways(sell, &[20, 2, 1, 0, 0, 7, 200, 0, 4, 3, 0, 0]);
        let sold = InventoryOperationResult::SellFromPet {
            cos_unique_id,
            slot: 7,
            quantity: 200,
            npc_unique_id,
            number: 1,
        };
        both_ways(answer(sold), &[1, 20, 2, 1, 0, 0, 7, 200, 0, 4, 3, 0, 0, 1]);
    }

    /// Two goods land in two slots, and of two stacks of tokens one is gone. Witness: OpenVSRO
    /// alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_good_is_bought_for_tokens() {
        use crate::agent::both_ways;
        let (tab, slot, quantity) = (1, 3, 2);
        let buy = InventoryOperationRequest::BuyForTokens(TokenBuyRequest(StoreBuyRequest {
            tab,
            slot,
            quantity,
            npc_unique_id: 0x0304,
        }));
        both_ways(buy, &[43, 1, 3, 2, 0, 4, 3, 0, 0]);

        let bought = InventoryOperationResult::BuyForTokens {
            tab,
            slot,
            destinations: vec![20, 21],
            quantity,
            left: vec![(14, 0), (17, 0x0102)],
        };
        assert_eq!(bought.bought(), Some((vec![20, 21], 2)));
        let answer = InventoryOperationResponse {
            result: 1,
            operation: Some(bought),
            error: None,
        };
        let tokens_and_rents = &[
            1, 43, 1, 3, 2, 20, 21, 2, 0, 2, 14, 0, 0, 17, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        both_ways(answer, tokens_and_rents);
    }
}
