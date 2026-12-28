//! Alchemy (elixir / stone / manufacture / dismantle / socket) wire family.
//!
//! Idea: of the twenty opcodes in this block exactly **one** has a published
//! body — dismantle. `docs/re/systems/alchemy.md:44` states it plainly ("the
//! one published layout", `AGENT_ALCHEMY_DISMANTLE.md:1-18`), and the rest of
//! the family is named by two independent opcode catalogs but has **no**
//! recorded field layout anywhere: no `packet_dump/*.log`, no xBot parser
//! ("xBot implements none of these — zero ALCHEMY hits in `Network/Agent.cs`",
//! `alchemy.md:47`), and only call-site byte *counts* in the RE ledger. So this
//! module models dismantle plus the three requests the original client is seen
//! to send: the alchemy box's two **fuse requests** (`0x7150` elixir, `0x7151`
//! stone) and the four-tab window's `0x7155`, whose three bodies all end on
//! their last slot. The rest is listed with the reason it stays unwired in the
//! `packets!` block's own comment (`lib.rs`). Inventing a missing body is the
//! one defect this whole effort exists to avoid, so the requests below carry
//! their byte layout in a test. The two fuse requests have their answers here
//! ([`AlchemyReinforceResponse`], [`AlchemyStoneResponse`]); those to `0x7155`
//! ([`Alchemy7155Response`], [`Alchemy7155Stopped`]) are known from the server's
//! source alone.
//!
//! `character_data::EquipmentData` is byte-for-byte the original's item blob,
//! and every `0xB15x` ack re-emits the mutated item (`alchemy.md:135-137`) —
//! reuse that type rather than adding a second one.

use crate::Message;
use bytes::{BufMut, Bytes, BytesMut};

use crate::agent::character_data::{InventoryItem, ItemClassResolver};

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// The most slots an alchemy request names. It takes items from the bag alone:
/// the original refuses a slot outside 13 to 111 `[F OpenVSRO, e404152d5]`,
/// which leaves 99, and a request names each once.
pub const ALCHEMY_MAX_SLOTS: usize = 99;

/// 0x7157 — client → server "dismantle these inventory slots".
///
/// `{u8 SlotCount, u8[] Slots}` (`AGENT_ALCHEMY_DISMANTLE.md:1-18`, the
/// family's only published body; builders `sro_client.exe@00820ff0`,
/// `@008259a0`). The slots are inventory slot indices, one byte each.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AlchemyDismantleRequest {
    pub slot_count: u8,
    #[sro_packet(list_type = "by-size-field", size_field = "slot_count")]
    #[sro_packet(max = ALCHEMY_MAX_SLOTS)]
    pub slots: Vec<u8>,
}

impl AlchemyDismantleRequest {
    /// Builds the request from the slots, keeping the count in step with them.
    pub fn new(slots: Vec<u8>) -> Self {
        Self {
            slot_count: slots.len() as u8,
            slots,
        }
    }
}

/// 0x7155 — client → server: run an alchemy operation on the slots laid out in
/// the window, or drop one that is open.
///
/// **Named after the opcode, not after a verb, because it carries two.** The
/// four-tab window's buttons are *Disjoint*, *Dismantle*, *Manufacture* and
/// *Strengthen*; two of them reach this opcode, which is `[V]` from the
/// builders writing their type byte as a literal — `1` in
/// `sro_client.exe@00821250`, `2` in `@008213b0`. A verb in the name would
/// have to be wrong for one of those two, so the opcode is the name. *Fuse* is
/// not in that window at all — it is the alchemy box's button, and that one
/// sends `0x7150`/`0x7151` with its own type byte.
///
/// `[U]` on the wire: no frame of this opcode has been captured. A one-slot
/// *Disjoint* is 4 bytes by the grammar (`02 01 01 <slot>`), but neither
/// button could be triggered on the original client (the manufacture page
/// takes neither armour nor recipe for the test character), and `packet_dump/`
/// holds no `0x7155.log`. The clarifying measurement is one real frame.
///
/// The body is the family's one grammar (`lib.rs`): a leading action byte —
/// [`ALCHEMY_REQUEST_TAG`] runs the operation, [`ALCHEMY_ACTION_CANCEL`] drops
/// it — then the `AlchemyType` that tells this opcode's two verbs apart, then
/// the slot count and the slots. A body that does not end on the last slot,
/// and an action this type does not know, are kept whole rather than
/// half-read.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum Alchemy7155Request {
    /// The slots the operation works on, as inventory slot indices.
    Slots {
        /// The `AlchemyType` in the grammar's second byte:
        /// [`ALCHEMY_TYPE_DISJOIN`] or [`ALCHEMY_TYPE_MANUFACTURE`]. Kept as a
        /// `u8` because the value is data, not a variant — a type this client
        /// has not seen must still round-trip.
        alchemy_type: u8,
        slots: Vec<u8>,
    },
    /// Sent when the window closes while an operation is still open.
    Close,
    /// Kept as it arrived, so nothing downstream reads a slot that is not there.
    Unknown { raw: Bytes },
}

impl TryFrom<Bytes> for Alchemy7155Request {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        // Without the leading byte there is no operation to keep.
        let op = *value.first().ok_or_else(|| {
            SerializationError::IoError(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "packet too short",
            ))
        })?;
        let body = &value[1..];
        match (op, body) {
            (ALCHEMY_ACTION_CANCEL, []) => Ok(Alchemy7155Request::Close),
            (ALCHEMY_REQUEST_TAG, [alchemy_type, count, slots @ ..])
                if slots.len() == *count as usize =>
            {
                Ok(Alchemy7155Request::Slots {
                    alchemy_type: *alchemy_type,
                    slots: bounded_slots(slots)?,
                })
            }
            _ => Ok(Alchemy7155Request::Unknown { raw: value }),
        }
    }
}

impl From<Alchemy7155Request> for Bytes {
    fn from(p: Alchemy7155Request) -> Self {
        let mut buf = BytesMut::new();
        match p {
            Alchemy7155Request::Slots {
                alchemy_type,
                slots,
            } => {
                buf.put_u8(ALCHEMY_REQUEST_TAG);
                buf.put_u8(alchemy_type);
                buf.put_u8(slots.len() as u8);
                buf.put_slice(&slots);
            }
            Alchemy7155Request::Close => buf.put_u8(ALCHEMY_ACTION_CANCEL),
            Alchemy7155Request::Unknown { raw } => return raw,
        }
        buf.freeze()
    }
}

/// 0xB155 — server → client: what came of an [`Alchemy7155Request`]
/// `[F OpenVSRO, e404152d5]`.
///
/// `[U]` on the wire, as the request is.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum Alchemy7155Response {
    #[sro_packet(value = 1)]
    Accepted(Alchemy7155Step),
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// What an accepted [`Alchemy7155Request`] did.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum Alchemy7155Step {
    /// No operation is open any more.
    #[sro_packet(value = 1)]
    Closed,
    /// `count` pieces of what lay in `slot`, the material or the recipe, were used
    /// up. What came of them was told before. *Disjoint* sends one for each slot.
    #[sro_packet(value = 2)]
    Ran { slot: u8, count: u32 },
}

/// 0x3156 — server → client: a *Disjoint* of more than one slot ended before its
/// last, and nobody asked for that `[F OpenVSRO, e404152d5]`: the next slot could
/// not be taken apart for the reason `code`, or, without one, the character died.
///
/// `[U]` on the wire, as the request is.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct Alchemy7155Stopped {
    pub code: Option<u16>,
}

impl TryFrom<Bytes> for Alchemy7155Stopped {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let code = if value.is_empty() {
            None
        } else {
            AlchemyDismantleResponse::try_from(value)?.error_code
        };
        Ok(Self { code })
    }
}

impl From<Alchemy7155Stopped> for Bytes {
    fn from(stopped: Alchemy7155Stopped) -> Self {
        let mut body = BytesMut::new();
        if let Some(code) = stopped.code {
            body.put_u8(ALCHEMY_RESULT_ERROR);
            body.put_u16_le(code);
        }
        body.freeze()
    }
}

/// The `result` value that means "refused, an error code follows".
///
/// The published dismantle ack is `{u8 result, if result == 2 u16 errorCode}`,
/// the same `result == 2 → u16` idiom the storage and guild-storage acks use
/// (`agent::storage::StorageDataResponse`). `alchemy.md:45` notes it is the
/// *presumed* shape of every `0xB15x` ack — presumed for the siblings, but
/// published for this one, which is why only this one is modelled here.
pub const ALCHEMY_RESULT_ERROR: u8 = 2;

/// 0xB157 — server → client ack for [`AlchemyDismantleRequest`]
/// (handler `sro_client.exe@00872940`).
///
/// The `AlchemyErrorCode` table the published doc links is a dead page, so the
/// code is carried as a raw `u16` and named nowhere — an UNKNOWN kept as data
/// rather than guessed at (`alchemy.md` §9.7).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AlchemyDismantleResponse {
    pub result: u8,
    #[sro_packet(when = "result == ALCHEMY_RESULT_ERROR")]
    pub error_code: Option<u16>,
}

impl AlchemyDismantleResponse {
    pub fn is_success(&self) -> bool {
        self.result != ALCHEMY_RESULT_ERROR
    }
}

/// First byte of **both** fuse request bodies: `AlchemyAction::Fuse`. It is not
/// a count and not a free action id — every builder in the family gates its
/// whole body on this byte being `2` and writes nothing after it otherwise.
///
/// `[V]`: written as a literal `2` by `sro_client.exe@00825c50` (0x7150) and
/// `@00825dc0` (0x7151), and checked against `2` by the 0x7155 builders
/// `@00821250`, `@008213b0` and `@00825830`. The action byte is shared across
/// the whole family; the opcode is picked by the type byte below.
pub const ALCHEMY_REQUEST_TAG: u8 = 2;

/// The one-byte body that aborts a running fuse, on either opcode.
///
/// `[V]`: `sro_client.exe@008210f0` is one function serving both opcodes — it
/// picks 0x7150 or 0x7151 from its kind argument and writes the bare literal
/// `1` on either.
pub const ALCHEMY_ACTION_CANCEL: u8 = 1;

/// Second byte of `0x7150`: the `AlchemyType`. No builder we hold writes this
/// value as a literal — `sro_client.exe@00825c50` takes it from its caller, and
/// no caller of that function is in the corpus — so `3` was
/// `AlchemyType::Elixir` read off the enum. **`[V]` since the frames**:
/// `packet_dump/admin6/c2s/0x7150.log` carries it three times
/// (`02 03 00`, `02 03 01 0c`, `02 03 01 46`).
///
/// **The opcode does not decide this byte, and the same four frames show it**:
/// the fourth is `02 06 01 46` — type `6` on this very opcode. Advanced elixir
/// is type `8` here too, and `0x7151` likewise carries two kinds (4 and 5). So
/// the type is the finer discriminator and the request opcode groups types
/// rather than fixing one — which is the direction the cancel builder shows
/// from the other side: `@008210f0` is one function that picks 0x7150 or
/// 0x7151 **from its kind argument**.
pub const ALCHEMY_TYPE_ELIXIR: u8 = 3;
/// Second byte of `0x7150`: an advanced elixir (TypeID 3/3/10/4)
/// `[F OpenVSRO, 3fd41c714]`.
pub const ALCHEMY_TYPE_ADVANCED_ELIXIR: u8 = 8;

/// Second byte of `0x7151`: a magic stone. Which of the two kinds the player is
/// holding is a **client-side classification of the item in the slot**, read off
/// its itemdata type ids — not a choice the window offers.
///
/// `[V]`: `sro_client.exe@00825dc0` maps its own kind argument onto these two
/// literals (`1 -> 4`, `2 -> 5`) right before writing the byte.
pub const ALCHEMY_TYPE_MAGIC_STONE: u8 = 4;
/// Second byte of `0x7151`: an attribute stone. Same builder, same `[V]`.
pub const ALCHEMY_TYPE_ATTRIBUTE_STONE: u8 = 5;

/// Second byte of `0x7155`: the four-tab window's *Disjoint*.
///
/// `[V]`: `sro_client.exe@00821250` writes the literal `1` here and
/// `@008213b0` — the same builder shape, same opcode — writes `2`. The pair
/// differs in this byte alone, which is what pins the byte to `AlchemyType`
/// instead of leaving it unexplained.
pub const ALCHEMY_TYPE_DISJOIN: u8 = 1;
/// Second byte of `0x7155`: the four-tab window's *Manufacture*. Same pair,
/// same `[V]` (`sro_client.exe@008213b0`).
pub const ALCHEMY_TYPE_MANUFACTURE: u8 = 2;

/// Smallest fuse the box can express: the equipment plus one material.
///
/// This is a **send-side limit, not just a comment**. On `0x7151` a one-slot
/// body would differ from a bare *cancel* only in length, and the box cannot
/// express such a fuse anyway — the page needs the equipment plus at least one
/// material. Both constructors therefore refuse below this count instead of
/// relying on the caller.
pub const ALCHEMY_MIN_FUSE_SLOTS: usize = 2;

/// The body both fuse requests share: `{u8 tag, u8 AlchemyType, u8 count,
/// count × u8 inventory slot}`. The type is the only difference between the
/// two opcodes.
///
/// The slot list leads with the **equipment** slot and continues with the
/// materials in the window's own `CommandID` order. The slots are ordinary
/// inventory slots, the same numbering `character_data::InventoryItem::slot`
/// uses; the bag starts at 13, and the server refuses anything below that.
fn write_fuse_body(alchemy_type: u8, slots: &[u8]) -> Bytes {
    let mut out = Vec::with_capacity(slots.len() + 3);
    out.push(ALCHEMY_REQUEST_TAG);
    out.push(alchemy_type);
    out.push(slots.len() as u8);
    out.extend_from_slice(slots);
    Bytes::from(out)
}

/// Reads [`write_fuse_body`] back in the server's order: tag, type, count,
/// slots. Reading the tag as a count is what makes a three-field body
/// unreadable — `02 03 00` then parses "successfully" as a two-slot fuse.
fn read_fuse_body(value: &Bytes) -> Result<(u8, Vec<u8>), SerializationError> {
    let [ALCHEMY_REQUEST_TAG, alchemy_type, count, slots @ ..] = &value[..] else {
        return Err(short_packet());
    };
    if usize::from(*count) != slots.len() {
        return Err(short_packet());
    }
    Ok((*alchemy_type, bounded_slots(slots)?))
}

/// The slots of a request, refused above [`ALCHEMY_MAX_SLOTS`].
fn bounded_slots(slots: &[u8]) -> Result<Vec<u8>, SerializationError> {
    if slots.len() > ALCHEMY_MAX_SLOTS {
        return Err(SerializationError::TooManyEntries {
            list: "slots",
            max: ALCHEMY_MAX_SLOTS,
        });
    }
    Ok(slots.to_vec())
}

/// Anything whose first byte is not the tag is a cancel to the server, and the
/// only cancel this client builds is the bare one-byte form.
fn read_cancel(value: &Bytes) -> Option<()> {
    (value.len() == 1 && value[0] == ALCHEMY_ACTION_CANCEL).then_some(())
}

fn short_packet() -> SerializationError {
    SerializationError::IoError(std::io::Error::new(
        std::io::ErrorKind::UnexpectedEof,
        "packet too short",
    ))
}

/// 0x7150 — client → server "fuse what is in the Equip Enhance page", or
/// "cancel the fusing".
///
/// Body `{u8 tag = 2, u8 AlchemyType, u8 count, count × u8 inventory slot}` for
/// a fuse, and a lone `{u8 1}` for a cancel. The cancel form is not a shorter
/// fuse: it is *anything whose first byte is not the tag*.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum AlchemyReinforceRequest {
    /// Fuse these inventory slots, equipment first.
    Fuse {
        /// [`ALCHEMY_TYPE_ELIXIR`] or [`ALCHEMY_TYPE_ADVANCED_ELIXIR`]. Kept as
        /// it arrived: which types there are is the server's to say.
        alchemy_type: u8,
        slots: Vec<u8>,
    },
    /// Abort a running fuse — the one-byte form.
    Cancel,
}

impl AlchemyReinforceRequest {
    /// A fuse of `slots` with an elixir, or `None` below
    /// [`ALCHEMY_MIN_FUSE_SLOTS`].
    pub fn fuse(slots: Vec<u8>) -> Option<Self> {
        (slots.len() >= ALCHEMY_MIN_FUSE_SLOTS).then_some(Self::Fuse {
            alchemy_type: ALCHEMY_TYPE_ELIXIR,
            slots,
        })
    }
}

impl From<AlchemyReinforceRequest> for Bytes {
    fn from(value: AlchemyReinforceRequest) -> Self {
        match value {
            AlchemyReinforceRequest::Cancel => Bytes::from_static(&[ALCHEMY_ACTION_CANCEL]),
            AlchemyReinforceRequest::Fuse {
                alchemy_type,
                slots,
            } => write_fuse_body(alchemy_type, &slots),
        }
    }
}

impl TryFrom<Bytes> for AlchemyReinforceRequest {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        if read_cancel(&value).is_some() {
            return Ok(Self::Cancel);
        }
        let (alchemy_type, slots) = read_fuse_body(&value)?;
        Ok(Self::Fuse {
            alchemy_type,
            slots,
        })
    }
}

/// 0x7151 — client → server "fuse the stone that is in the Att.Grant page", or
/// "cancel".
///
/// Body `{u8 tag = 2, u8 AlchemyType, u8 count, count × u8 inventory slot}` —
/// the same four fields `0x7150` has, with the stone kind in the selector's
/// place. The kind comes from the material's itemdata row, so a page holding a
/// magic stone and a page holding an attribute stone differ in exactly that one
/// byte.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum AlchemyStoneRequest {
    /// Fuse these inventory slots, equipment first.
    Fuse { stone_type: u8, slots: Vec<u8> },
    /// Abort a running fuse — the one-byte form.
    Cancel,
}

impl AlchemyStoneRequest {
    /// Same refusal as [`AlchemyReinforceRequest::fuse`], for the same reason.
    pub fn fuse(stone_type: u8, slots: Vec<u8>) -> Option<Self> {
        (slots.len() >= ALCHEMY_MIN_FUSE_SLOTS).then_some(Self::Fuse { stone_type, slots })
    }
}

impl From<AlchemyStoneRequest> for Bytes {
    fn from(value: AlchemyStoneRequest) -> Self {
        match value {
            AlchemyStoneRequest::Cancel => Bytes::from_static(&[ALCHEMY_ACTION_CANCEL]),
            AlchemyStoneRequest::Fuse { stone_type, slots } => write_fuse_body(stone_type, &slots),
        }
    }
}

impl TryFrom<Bytes> for AlchemyStoneRequest {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        if read_cancel(&value).is_some() {
            return Ok(Self::Cancel);
        }
        let (stone_type, slots) = read_fuse_body(&value)?;
        Ok(Self::Fuse { stone_type, slots })
    }
}

/// What the ack says happened to the item, off its two discriminator bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlchemyOutcome {
    /// `A != 0`: the record that follows *replaces* the item — success.
    Success,
    /// `A == 0`, `C != 0`: no item follows, the item is gone.
    Breakdown,
    /// `A == 0`, `C == 0`: the record that follows is the *same* item, mutated —
    /// the fuse failed.
    Failure,
}

/// `AlchemyAction` in the ack's second byte: the fuse was cancelled, or it ran.
/// Any other value ends the packet.
pub const ALCHEMY_ACTION_CANCEL_ACK: u8 = 1;
/// … or it ran, and only then does an item-delivery block follow.
pub const ALCHEMY_ACTION_FUSE_ACK: u8 = 2;

/// 0xB150 — server → client ack for [`AlchemyReinforceRequest`].
///
/// ```text
/// u8 result (1 ok / 2 error)
///   result == 2 : u16 errorCode
///   result == 1 : u8 action (1 cancel / 2 fuse)
///     action == 2 : u8 A, u8 slot
///       A == 0 : u8 C ; C == 0 -> <ITEM RECORD>
///       A != 0 :          <ITEM RECORD>
/// ```
/// The refusal, the success and the failure have been seen on the wire; the
/// breakdown and the cancel are read off the client that answers them, and the
/// server's source writes them alike `[F OpenVSRO, 3fd41c714]`. The ack carries
/// **no** level delta and **no** durability delta — a caller recomputes both by
/// diffing against the item that was in the slot.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct AlchemyReinforceResponse {
    pub result: u8,
    /// Only on `result == 2`. Unnamed on purpose: the error-code table is not in
    /// our data, so the number stays a number. One value is known — see
    /// [`ALCHEMY_ERROR_STONE_FAILED`].
    pub error_code: Option<u16>,
    /// Only on `result == 1`.
    pub action: Option<u8>,
    /// Only on a fuse: what happened, and which bag slot it happened to.
    pub outcome: Option<(AlchemyOutcome, u8)>,
    /// The unparsed item record, if one follows. Decode with [`Self::item`].
    pub item_tail: Bytes,
}

/// The one error code with a known meaning: "the stone did not take", which the
/// original answers with the ordinary failure line rather than a code.
pub const ALCHEMY_ERROR_STONE_FAILED: u16 = 0x5423;

impl AlchemyReinforceResponse {
    /// The request is refused with `code`, or the fuse was when its time came.
    pub fn refused(code: u16) -> Self {
        Self {
            result: ALCHEMY_RESULT_ERROR,
            error_code: Some(code),
            action: None,
            outcome: None,
            item_tail: Bytes::new(),
        }
    }

    /// The fuse was dropped before it ran.
    pub fn cancelled() -> Self {
        Self {
            result: 1,
            error_code: None,
            action: Some(ALCHEMY_ACTION_CANCEL_ACK),
            outcome: None,
            item_tail: Bytes::new(),
        }
    }

    /// The fuse ran and destroyed the item in `slot`.
    pub fn broken(slot: u8) -> Self {
        Self::ran(AlchemyOutcome::Breakdown, slot, Bytes::new())
    }

    /// The fuse ran, and `item` is what it made of the equipment. `None` when
    /// the item's data does not fit its class.
    pub fn fused(
        succeeded: bool,
        item: &InventoryItem,
        resolver: &impl ItemClassResolver,
    ) -> Option<Self> {
        let mut record = BytesMut::new();
        item.write_with(&mut record, resolver)?;
        let outcome = if succeeded {
            AlchemyOutcome::Success
        } else {
            AlchemyOutcome::Failure
        };
        // The slot leads the record, and the ack has named it already.
        Some(Self::ran(outcome, item.slot, record.freeze().slice(1..)))
    }

    fn ran(outcome: AlchemyOutcome, slot: u8, item_tail: Bytes) -> Self {
        Self {
            result: 1,
            error_code: None,
            action: Some(ALCHEMY_ACTION_FUSE_ACK),
            outcome: Some((outcome, slot)),
            item_tail,
        }
    }

    pub fn is_success(&self) -> bool {
        self.result != ALCHEMY_RESULT_ERROR
    }

    /// The mutated item, parsed by the one item parser this workspace has. The
    /// record's own leading byte is the inventory slot the ack already named, so
    /// it is prepended the way the pickup path does it.
    pub fn item(&self, resolver: &impl ItemClassResolver) -> Option<InventoryItem> {
        let (_, slot) = self.outcome?;
        if self.item_tail.is_empty() {
            return None;
        }
        let mut buf = Vec::with_capacity(self.item_tail.len() + 1);
        buf.push(slot);
        buf.extend_from_slice(&self.item_tail);
        InventoryItem::read_with(&mut std::io::Cursor::new(buf.as_slice()), resolver).ok()
    }
}

/// Shared body reader for the two fuse acks. `has_breakdown_flag` is the one
/// difference between them: `0xB150` reads a "no item follows" byte on the
/// `A == 0` branch, `0xB151` does not — it always has a record, so a stone
/// attach cannot destroy the item.
fn read_fuse_ack(
    value: Bytes,
    has_breakdown_flag: bool,
) -> Result<AlchemyReinforceResponse, SerializationError> {
    let mut out = AlchemyReinforceResponse {
        result: *value.first().ok_or_else(short_packet)?,
        error_code: None,
        action: None,
        outcome: None,
        item_tail: Bytes::new(),
    };
    if out.result == ALCHEMY_RESULT_ERROR {
        if value.len() < 3 {
            return Err(short_packet());
        }
        out.error_code = Some(u16::from_le_bytes([value[1], value[2]]));
        return Ok(out);
    }
    let Some(&action) = value.get(1) else {
        return Ok(out);
    };
    out.action = Some(action);
    if action != ALCHEMY_ACTION_FUSE_ACK {
        // cancel, and every unknown action, end the packet
        return Ok(out);
    }
    if value.len() < 4 {
        return Err(short_packet());
    }
    let delivery = value[2];
    let slot = value[3];
    let mut rest = value.slice(4..);
    let outcome = if delivery != 0 {
        AlchemyOutcome::Success
    } else if has_breakdown_flag {
        let (&flag, _) = rest.split_first().ok_or_else(short_packet)?;
        rest = rest.slice(1..);
        if flag != 0 {
            AlchemyOutcome::Breakdown
        } else {
            AlchemyOutcome::Failure
        }
    } else {
        AlchemyOutcome::Failure
    };
    out.outcome = Some((outcome, slot));
    out.item_tail = if outcome == AlchemyOutcome::Breakdown {
        Bytes::new()
    } else {
        rest
    };
    Ok(out)
}

/// Writes what [`read_fuse_ack`] reads.
fn write_fuse_ack(ack: AlchemyReinforceResponse, has_breakdown_flag: bool) -> Bytes {
    let mut buf = BytesMut::new();
    buf.put_u8(ack.result);
    if let Some(code) = ack.error_code {
        buf.put_u16_le(code);
    }
    if let Some(action) = ack.action {
        buf.put_u8(action);
    }
    if let Some((outcome, slot)) = ack.outcome {
        buf.put_u8((outcome == AlchemyOutcome::Success).into());
        buf.put_u8(slot);
        if has_breakdown_flag && outcome != AlchemyOutcome::Success {
            buf.put_u8((outcome == AlchemyOutcome::Breakdown).into());
        }
        buf.put_slice(&ack.item_tail);
    }
    buf.freeze()
}

impl TryFrom<Bytes> for AlchemyReinforceResponse {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        read_fuse_ack(value, true)
    }
}

impl From<AlchemyReinforceResponse> for Bytes {
    fn from(ack: AlchemyReinforceResponse) -> Self {
        write_fuse_ack(ack, true)
    }
}

/// 0xB151 — server → client ack for [`AlchemyStoneRequest`]. Same body as
/// [`AlchemyReinforceResponse`] minus the breakdown flag.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct AlchemyStoneResponse(pub AlchemyReinforceResponse);

impl TryFrom<Bytes> for AlchemyStoneResponse {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        read_fuse_ack(value, false).map(Self)
    }
}

impl From<AlchemyStoneResponse> for Bytes {
    fn from(ack: AlchemyStoneResponse) -> Self {
        write_fuse_ack(ack.0, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::character_data::{EquipmentData, ItemClass, ItemTypeData, RentInfo};
    use crate::judge::{judge, Verdict};
    use bytes::Bytes;

    /// The acks of the two frames below, up to the shield's plus: a failure,
    /// and the success of the retry.
    const CAPTURED_FAILURE: [u8; 14] = [
        0x01, 0x02, 0x00, 0x32, 0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0x01, 0x00, 0x00, 0x00,
    ];
    const CAPTURED_SUCCESS: [u8; 13] = [
        0x01, 0x02, 0x01, 0x32, 0x00, 0x00, 0x00, 0x00, 0x06, 0x01, 0x00, 0x00, 0x01,
    ];

    /// Two frames of a real 1.188 elixir fuse, recorded on a proxy between an
    /// original client and a private 1.188 server (source and licence class in
    /// the commit): a failed attempt without Lucky Powder and the retry with
    /// it. They are the first wire evidence this family has had, and they are
    /// pinned here byte for byte because every layout below used to be read
    /// off the client's own builders instead.
    ///
    /// Request side, what they settle:
    /// * the third byte is a **count**, not a slot — two factors send five
    ///   bytes, three send six;
    /// * Lucky Powder is not an optional trailing field, it is the third entry
    ///   of that counted list;
    /// * the type byte really is `3` on this opcode, which had no literal in
    ///   any builder we hold and was inferred from the enum until now.
    #[test]
    fn the_captured_elixir_fuse_is_byte_for_byte_what_we_send() {
        let without_powder: Bytes = AlchemyReinforceRequest::fuse(vec![0x32, 0x34])
            .expect("two factors")
            .into();
        assert_eq!(
            without_powder,
            Bytes::from_static(&[0x02, 0x03, 0x02, 0x32, 0x34])
        );

        let with_powder: Bytes = AlchemyReinforceRequest::fuse(vec![0x32, 0x35, 0x34])
            .expect("three factors")
            .into();
        assert_eq!(
            with_powder,
            Bytes::from_static(&[0x02, 0x03, 0x03, 0x32, 0x35, 0x34])
        );
    }

    /// The ack arms of the same two frames — and the byte that was only ever a
    /// client-side reading.
    ///
    /// The failed frame carries **one byte more** than the successful one, and
    /// it sits exactly where `read_fuse_ack` expects the breakdown flag: after
    /// the slot, before the item record. Both frames then describe the same
    /// shield (`ref_id` 262, `owner` 0), which is what makes the extra byte
    /// visible at all — the capture's own annotation leaves it unnamed.
    #[test]
    fn the_captured_acks_put_the_record_where_the_breakdown_flag_says() {
        // failure: delivery 0, flag 0, record follows
        let failed =
            AlchemyReinforceResponse::try_from(Bytes::from_static(&CAPTURED_FAILURE)).unwrap();
        assert_eq!(failed.outcome, Some((AlchemyOutcome::Failure, 0x32)));
        assert_eq!(
            failed.item_tail.as_ref(),
            // owner u32 = 0, ref_id u32 = 262, opt_level = 0
            &[0x00, 0x00, 0x00, 0x00, 0x06, 0x01, 0x00, 0x00, 0x00]
        );

        // success: delivery 1, no flag, the same record one byte earlier
        let succeeded =
            AlchemyReinforceResponse::try_from(Bytes::from_static(&CAPTURED_SUCCESS)).unwrap();
        assert_eq!(succeeded.outcome, Some((AlchemyOutcome::Success, 0x32)));
        assert_eq!(
            succeeded.item_tail.as_ref(),
            &[0x00, 0x00, 0x00, 0x00, 0x06, 0x01, 0x00, 0x00, 0x01]
        );
    }

    /// What the server builds is what the capture shows, as far as that goes:
    /// the shield came back at +0 and at +1. The client reads the item whole,
    /// and the arms without one are nothing but their codes.
    ///
    /// Witness: the two captured acks above, for the arms with an item; for the
    /// others OpenVSRO alone, `[F OpenVSRO, 3fd41c714]`.
    #[test]
    fn the_acks_the_server_builds_are_the_captured_ones() {
        struct Equipment;
        impl ItemClassResolver for Equipment {
            fn item_class(&self, _ref_id: u32) -> ItemClass {
                ItemClass::Equipment
            }
        }
        for (succeeded, captured) in [(false, &CAPTURED_FAILURE[..]), (true, &CAPTURED_SUCCESS)] {
            let shield = InventoryItem {
                slot: 0x32,
                rent: RentInfo::default(),
                ref_id: 262,
                data: ItemTypeData::Equipment(EquipmentData {
                    opt_level: succeeded.into(),
                    variance: 0,
                    durability: 40,
                    mag_params: Vec::new(),
                    socket_tag: 1,
                    sockets: Vec::new(),
                    elixir_tag: 2,
                    adv_elixirs: Vec::new(),
                }),
            };
            let ack = AlchemyReinforceResponse::fused(succeeded, &shield, &Equipment);
            let wire = Bytes::from(ack.expect("a shield is equipment"));
            assert!(wire.starts_with(captured), "{wire:02X?}");
            let read = AlchemyReinforceResponse::try_from(wire).unwrap();
            assert_eq!(read.item(&Equipment), Some(shield));
        }
        let wire = |ack: AlchemyReinforceResponse| Bytes::from(ack).to_vec();
        assert_eq!(
            wire(AlchemyReinforceResponse::refused(0x5413)),
            [2, 0x13, 0x54]
        );
        assert_eq!(wire(AlchemyReinforceResponse::cancelled()), [1, 1]);
        assert_eq!(
            wire(AlchemyReinforceResponse::broken(0x32)),
            [1, 2, 0, 0x32, 1]
        );
    }

    /// Every arm of both acks is written as it is read.
    ///
    /// Witness: the two captured acks above; for the other arms OpenVSRO alone,
    /// `[F OpenVSRO, 3fd41c714]`.
    #[test]
    fn both_acks_are_written_as_they_are_read() {
        for arm in [
            &CAPTURED_FAILURE[..],
            &CAPTURED_SUCCESS,
            &[0x01, 0x02, 0x00, 0x0D, 0x01],
            &[0x01, 0x01],
            &[0x02, 0x13, 0x54],
        ] {
            assert_eq!(judge(0xB150, arm), Verdict::Exact, "{arm:02X?}");
            assert_eq!(judge(0xB151, arm), Verdict::Exact, "{arm:02X?}");
        }
    }

    /// The ack classifies by its two discriminators, not by the item that
    /// follows.
    #[test]
    fn the_reinforce_ack_classifies_by_a_and_c_not_by_the_item() {
        // A != 0 -> success, and a record follows
        let ok = AlchemyReinforceResponse::try_from(Bytes::from_static(&[
            0x01, 0x02, 0x01, 0x0D, 0xAA, 0xBB,
        ]))
        .unwrap();
        assert_eq!(ok.outcome, Some((AlchemyOutcome::Success, 0x0D)));
        assert_eq!(ok.item_tail.as_ref(), &[0xAA, 0xBB]);

        // A == 0, C != 0 -> breakdown, and NO record follows
        let gone =
            AlchemyReinforceResponse::try_from(Bytes::from_static(&[0x01, 0x02, 0x00, 0x0D, 0x01]))
                .unwrap();
        assert_eq!(gone.outcome, Some((AlchemyOutcome::Breakdown, 0x0D)));
        assert!(gone.item_tail.is_empty());

        // A == 0, C == 0 -> failure, the same item comes back mutated
        let failed = AlchemyReinforceResponse::try_from(Bytes::from_static(&[
            0x01, 0x02, 0x00, 0x0D, 0x00, 0xAA,
        ]))
        .unwrap();
        assert_eq!(failed.outcome, Some((AlchemyOutcome::Failure, 0x0D)));
        assert_eq!(failed.item_tail.as_ref(), &[0xAA]);
    }

    /// The refusal arm is the only one with wire evidence: `result == 2` then a
    /// little-endian code, and nothing after it.
    #[test]
    fn the_refusal_arm_carries_a_code_and_stops() {
        let refused =
            AlchemyReinforceResponse::try_from(Bytes::from_static(&[0x02, 0x13, 0x54])).unwrap();
        assert!(!refused.is_success());
        assert_eq!(refused.error_code, Some(0x5413));
        assert_eq!(refused.action, None);
        assert_eq!(refused.outcome, None);
        // the one code with a known meaning
        let stone =
            AlchemyReinforceResponse::try_from(Bytes::from_static(&[0x02, 0x23, 0x54])).unwrap();
        assert_eq!(stone.error_code, Some(ALCHEMY_ERROR_STONE_FAILED));
        // a refusal without its code is not a refusal we can read
        assert!(AlchemyReinforceResponse::try_from(Bytes::from_static(&[0x02, 0x13])).is_err());
    }

    /// A cancel ack ends after the action byte, and carries no outcome at all.
    #[test]
    fn the_cancel_ack_stops_after_its_action_byte() {
        let cancelled =
            AlchemyReinforceResponse::try_from(Bytes::from_static(&[0x01, 0x01])).unwrap();
        assert!(cancelled.is_success());
        assert_eq!(cancelled.action, Some(ALCHEMY_ACTION_CANCEL_ACK));
        assert_eq!(cancelled.outcome, None);
        assert!(cancelled.item_tail.is_empty());
        // an unknown action is read as "ends here" rather than guessed at
        let unknown =
            AlchemyReinforceResponse::try_from(Bytes::from_static(&[0x01, 0x09])).unwrap();
        assert_eq!(unknown.outcome, None);
    }

    /// The stone ack has no breakdown flag: on `A == 0` the record starts
    /// immediately, so the same bytes mean different things on the two opcodes.
    #[test]
    fn the_stone_ack_has_no_breakdown_flag() {
        let bytes = &[0x01, 0x02, 0x00, 0x0D, 0x01, 0xAA];
        let stone = AlchemyStoneResponse::try_from(Bytes::from_static(bytes)).unwrap();
        assert_eq!(stone.0.outcome, Some((AlchemyOutcome::Failure, 0x0D)));
        assert_eq!(
            stone.0.item_tail.as_ref(),
            &[0x01, 0xAA],
            "no flag is eaten"
        );

        let reinforce = AlchemyReinforceResponse::try_from(Bytes::from_static(bytes)).unwrap();
        assert_eq!(reinforce.outcome, Some((AlchemyOutcome::Breakdown, 0x0D)));
        assert_ne!(stone.0.outcome, reinforce.outcome);
    }

    /// The stone fuse is the **five-byte** form: tag, the stone kind, the count,
    /// then the slots with the equipment leading. Four bytes without the tag
    /// would reach the server as a *cancel*, because the server takes anything
    /// whose first byte is not the tag as an abort.
    #[test]
    fn the_stone_fuse_leads_with_the_tag_then_the_kind() {
        let request = AlchemyStoneRequest::fuse(ALCHEMY_TYPE_MAGIC_STONE, vec![19, 15]).unwrap();
        let bytes: Bytes = request.clone().into();
        assert_eq!(bytes.as_ref(), &[0x02, 0x04, 0x02, 0x13, 0x0F]);
        assert_eq!(AlchemyStoneRequest::try_from(bytes).unwrap(), request);

        // the attribute stone differs in exactly one byte
        let attribute =
            AlchemyStoneRequest::fuse(ALCHEMY_TYPE_ATTRIBUTE_STONE, vec![19, 15]).unwrap();
        let bytes: Bytes = attribute.into();
        assert_eq!(bytes.as_ref(), &[0x02, 0x05, 0x02, 0x13, 0x0F]);
    }

    /// The elixir fuse has the same four fields, with its own type.
    #[test]
    fn the_elixir_fuse_has_the_same_shape_with_its_own_type() {
        let request = AlchemyReinforceRequest::fuse(vec![19, 15, 16]).unwrap();
        let bytes: Bytes = request.clone().into();
        assert_eq!(bytes.as_ref(), &[0x02, 0x03, 0x03, 0x13, 0x0F, 0x10]);
        assert_eq!(AlchemyReinforceRequest::try_from(bytes).unwrap(), request);
    }

    /// Both bodies are byte-identical apart from the type — the structural
    /// fact that lets one writer serve both opcodes.
    #[test]
    fn both_fuse_bodies_differ_only_in_the_type() {
        let slots = vec![19, 15];
        let elixir: Bytes = AlchemyReinforceRequest::fuse(slots.clone()).unwrap().into();
        let stone: Bytes = AlchemyStoneRequest::fuse(ALCHEMY_TYPE_MAGIC_STONE, slots)
            .unwrap()
            .into();
        assert_eq!(elixir.len(), stone.len());
        assert_eq!(elixir[0], stone[0], "the same tag leads both");
        assert_ne!(elixir[1], stone[1], "only the type differs");
        assert_eq!(elixir[2..], stone[2..], "count and slots are the same");
    }

    /// The cancel form is the bare one byte on both opcodes, and it is not a
    /// truncated fuse: a longer body that is not tagged is refused rather than
    /// read as an abort.
    #[test]
    fn the_cancel_form_is_the_bare_one_byte() {
        let bytes: Bytes = AlchemyReinforceRequest::Cancel.into();
        assert_eq!(bytes.as_ref(), &[0x01]);
        assert_eq!(
            AlchemyReinforceRequest::try_from(bytes).unwrap(),
            AlchemyReinforceRequest::Cancel
        );
        let bytes: Bytes = AlchemyStoneRequest::Cancel.into();
        assert_eq!(bytes.as_ref(), &[0x01]);
        assert_eq!(
            AlchemyStoneRequest::try_from(bytes).unwrap(),
            AlchemyStoneRequest::Cancel
        );
        // untagged and longer than the cancel: not ours
        assert!(AlchemyReinforceRequest::try_from(Bytes::from_static(&[0x01, 0x00])).is_err());
    }

    /// A one-slot fuse never becomes a packet: the page cannot express it, and
    /// on the stone opcode it would sit one byte away from a cancel.
    #[test]
    fn a_one_slot_fuse_is_refused_before_it_is_built() {
        assert!(AlchemyReinforceRequest::fuse(vec![19]).is_none());
        assert!(AlchemyReinforceRequest::fuse(Vec::new()).is_none());
        assert!(AlchemyStoneRequest::fuse(ALCHEMY_TYPE_MAGIC_STONE, vec![19]).is_none());
        assert!(AlchemyReinforceRequest::fuse(vec![19, 15]).is_some());
    }

    /// A count that does not match the slots that follow is refused, so a
    /// truncated frame cannot become a shorter fuse.
    #[test]
    fn a_count_that_disagrees_with_the_body_is_refused() {
        // says three slots, carries two
        assert!(AlchemyReinforceRequest::try_from(Bytes::from_static(&[
            0x02, 0x03, 0x03, 0x13, 0x0F
        ]))
        .is_err());
    }

    /// No `packet_dump/0xb157.log` exists — the server in reach never answered
    /// a dismantle — so both directions are asserted against the published
    /// byte layout instead of a capture, and the test says so.
    #[test]
    fn dismantle_request_is_a_count_prefixed_slot_list() {
        let request = AlchemyDismantleRequest::new(vec![13, 14, 42]);
        assert_eq!(request.slot_count, 3);
        let bytes: Bytes = request.clone().into();
        assert_eq!(bytes.as_ref(), &[0x03, 0x0D, 0x0E, 0x2A]);
        assert_eq!(AlchemyDismantleRequest::try_from(bytes).unwrap(), request);

        // the degenerate body the original can also build: nothing selected
        let empty = AlchemyDismantleRequest::new(Vec::new());
        let bytes: Bytes = empty.clone().into();
        assert_eq!(bytes.as_ref(), &[0x00]);
        assert_eq!(AlchemyDismantleRequest::try_from(bytes).unwrap(), empty);
    }

    /// The body the original client sends for a single selected slot: one
    /// slot, the inventory index it sits in.
    #[test]
    fn dismantle_request_matches_the_original_clients_body() {
        let wire = Bytes::from_static(&[0x01, 0x0D]);
        let decoded = AlchemyDismantleRequest::try_from(wire.clone()).unwrap();
        assert_eq!(decoded, AlchemyDismantleRequest::new(vec![13]));
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);
    }

    /// The three bodies the grammar admits on 0x7155: *Disjoint* with one
    /// slot, *Manufacture* with five, and the close. The second byte is the
    /// `AlchemyType` that tells the first two apart. Built from the builders'
    /// grammar, not from a capture — there is none of this opcode.
    #[test]
    fn the_7155_request_reads_the_slot_and_close_bodies() {
        let wire = Bytes::from_static(&[0x02, 0x01, 0x01, 0x1B]);
        let decoded = Alchemy7155Request::try_from(wire.clone()).unwrap();
        assert_eq!(
            decoded,
            Alchemy7155Request::Slots {
                alchemy_type: ALCHEMY_TYPE_DISJOIN,
                slots: vec![27],
            }
        );
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);

        let wire = Bytes::from_static(&[0x02, 0x02, 0x05, 0x12, 0x13, 0x17, 0x18, 0x19]);
        let decoded = Alchemy7155Request::try_from(wire.clone()).unwrap();
        assert_eq!(
            decoded,
            Alchemy7155Request::Slots {
                alchemy_type: ALCHEMY_TYPE_MANUFACTURE,
                slots: vec![18, 19, 23, 24, 25],
            }
        );
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);

        let wire = Bytes::from_static(&[0x01]);
        let decoded = Alchemy7155Request::try_from(wire.clone()).unwrap();
        assert_eq!(decoded, Alchemy7155Request::Close);
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);
    }

    /// A count that does not match the slots that follow is worth less than the
    /// bytes it came in as, so it keeps them.
    #[test]
    fn the_7155_request_keeps_a_body_it_cannot_close() {
        for body in [
            // one slot short of the count
            &[0x02, 0x01, 0x02, 0x1B][..],
            // one slot too many
            &[0x02, 0x01, 0x01, 0x1B, 0x1C][..],
            // the close with a body behind it
            &[0x01, 0x00][..],
            // an operation nobody has a body for
            &[0x03, 0x01, 0x01, 0x1B][..],
        ] {
            let wire = Bytes::copy_from_slice(body);
            let decoded = Alchemy7155Request::try_from(wire.clone()).unwrap();
            assert_eq!(decoded, Alchemy7155Request::Unknown { raw: wire.clone() });
            let back: Bytes = decoded.into();
            assert_eq!(back, wire);
        }
        // Without the leading byte there is not even an operation to keep.
        assert!(Alchemy7155Request::try_from(Bytes::new()).is_err());
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`.
    #[test]
    fn the_7155_response_says_what_was_used_up_or_why_not() {
        let accepted = Alchemy7155Response::Accepted;
        for (wire, response) in [
            (&[1, 1][..], accepted(Alchemy7155Step::Closed)),
            (
                &[1, 2, 0x12, 1, 0, 0, 0],
                accepted(Alchemy7155Step::Ran { slot: 18, count: 1 }),
            ),
            (
                &[2, 0x09, 0x58],
                Alchemy7155Response::Refused { code: 0x5809 },
            ),
        ] {
            let wire = Bytes::from_static(wire);
            let read = Alchemy7155Response::try_from(wire.clone()).unwrap();
            assert_eq!(read, response);
            assert_eq!(Bytes::from(read), wire);
        }
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn what_stopped_a_disjoint_is_told_but_for_a_death() {
        for (wire, code) in [(&[][..], None), (&[2, 0x07, 0x58], Some(0x5807))] {
            let wire = Bytes::from_static(wire);
            let read = Alchemy7155Stopped::try_from(wire.clone()).unwrap();
            assert_eq!(read, Alchemy7155Stopped { code });
            assert_eq!(Bytes::from(read), wire);
        }
        assert!(Alchemy7155Stopped::try_from(Bytes::from_static(&[2])).is_err());
    }

    /// `{u8 result, if result == 2 u16 errorCode}` — success is one byte, a
    /// refusal carries the (unnamed) code.
    #[test]
    fn dismantle_response_carries_an_error_code_only_on_result_two() {
        let ok = AlchemyDismantleResponse::try_from(Bytes::from_static(&[0x01])).unwrap();
        assert!(ok.is_success());
        assert_eq!(ok.error_code, None);

        let refused =
            AlchemyDismantleResponse::try_from(Bytes::from_static(&[0x02, 0x0E, 0x1C])).unwrap();
        assert!(!refused.is_success());
        assert_eq!(refused.error_code, Some(0x1C0E));
    }

    /// The four recorded `0x7150` requests, and what they settle about the
    /// type byte. They are ours: `packet_dump/admin6/c2s/0x7150.log`, four
    /// frames from one session on 2026-08-21.
    ///
    /// Our own client cannot have sent them — on that date `packets!{}` held
    /// `0x7157` alone out of this block and `AlchemyReinforceRequest` did not
    /// exist yet (`817d9c83b`), so nothing here could serialise a `0x7150`
    /// body. The sender was the other side of that recording.
    ///
    /// What they show: three frames carry type `3` and the fourth carries type
    /// `6` on the **same opcode**, so the opcode groups types instead of
    /// fixing one. The count byte also reads out exactly — including `n = 0`
    /// with nothing after it, which a layout of two fixed slot bytes cannot
    /// produce at three bytes total.
    #[test]
    fn the_recorded_requests_show_two_types_on_the_one_opcode() {
        for (frame, alchemy_type, slots) in [
            (&[0x02, 0x03, 0x00][..], ALCHEMY_TYPE_ELIXIR, &[][..]),
            (&[0x02, 0x03, 0x01, 0x0C], ALCHEMY_TYPE_ELIXIR, &[0x0C]),
            (&[0x02, 0x03, 0x01, 0x46], ALCHEMY_TYPE_ELIXIR, &[0x46]),
            (&[0x02, 0x06, 0x01, 0x46], 6, &[0x46]),
        ] {
            let decoded = AlchemyReinforceRequest::try_from(Bytes::copy_from_slice(frame)).unwrap();
            assert_eq!(
                decoded,
                AlchemyReinforceRequest::Fuse {
                    alchemy_type,
                    slots: slots.to_vec()
                }
            );
        }
    }
}
