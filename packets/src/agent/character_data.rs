//! The CHARACTER_DATA (0x3013) body: wire structs, the staged parser and its
//! writer.
//!
//! Idea: the blob is one large record whose layout is transcribed from the
//! go-sro server's write calls (`char_selection_join_handler.go`,
//! `packetutils_item.go`); see `docs/net-character-data-0x3013.md`. Every
//! section that is expressible on wire data alone is a derive-based struct
//! (`when`-conditionals for rent info / transport, `break`-lists for
//! masteries/skills, `by-size-field` for quests). The one thing the derives
//! cannot express is the inventory: an item's sub-record shape depends on its
//! itemdata type, which lives in the *client's* data tables — so the item
//! branch is selected through the [`ItemClassResolver`] trait and the whole
//! record is parsed by [`parse_character_info`] instead of a single derive
//! (which also enables the staged fail-safe below). That is why the packet
//! itself (`CharacterDataBody` in `ingame.rs`) still carries raw bytes.
//!
//! Each section is a stage; the first read error stops the forward pass and
//! records the stage name, so a layout drift degrades to a partial result
//! instead of a desync. Because a mis-parsed variable-length middle would
//! silently shift the tail, two guards protect it: the tail's position block
//! must be plausible, and the forward-parsed unique id is cross-checked
//! against the id from `CelestialPosition` (0x3020). On disagreement the
//! variable middle is discarded and the tail is rebuilt via the anchor scan —
//! find the known unique id's little-endian bytes and read the position that
//! immediately follows (go-sro writes `UniqueID` then `WritePosition`), then
//! continue with movement/state/name from there, and behind the name with the
//! job and extras blocks when they land exactly on the blob's last byte
//! ([`read_anchored_tail_rest`]). The spawn position, the movement speeds and
//! the session blocks therefore never depend on the riskiest parsing.
//!
//! Anchor verified against a live vSRO 1.88 capture (offset 501: unique_id
//! `0x56228` → region `0x60A8`, x 1058.0, y -7.68, z 1426.0 — a Jangan spawn).

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use crate::region::{is_dungeon, REGION_SIZE};
use crate::Message;
use byteorder::ReadBytesExt;
use bytes::{BufMut, Bytes, BytesMut};

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

use super::ingame::ServerTime;

/// Wire class of an inventory item, selecting its sub-record shape (mirrors
/// go-sro's `WriteInventoryItem` branches over the itemdata `TypeID2..4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemClass {
    /// `TID2 == 1`: weapons, armor, accessories, shields.
    Equipment,
    /// `TID2 == 2`: summon-scroll containers (COS pets, transformation
    /// monsters, magic cubes); the sub-shape depends on `TID3`/`TID4`.
    Container { tid3: u32, tid4: u32 },
    /// `TID2 == 3`: consumables.
    Expendable { tid3: u32, tid4: u32 },
    /// Not an item or missing type columns — record layout unknown.
    Unknown,
}

/// Classifies an item ref id via the game's itemdata table. The table lives in
/// the client, so the parser takes the lookup as a trait instead of the data.
pub trait ItemClassResolver {
    fn item_class(&self, ref_id: u32) -> ItemClass;
}

/// The fixed stat block at the head of the record (go-sro
/// `WriteCharDataToPacket`, preceded by the 4-byte server time).
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct CharacterStats {
    /// The 4-byte head is the server's packed wall clock, not a counter or a
    /// tick: the same `u32` layout [`ServerTime`] (0x34BE) already carries.
    pub server_time: ServerTime,
    pub ref_id: u32,
    pub scale: u8,
    pub level: u8,
    pub max_level: u8,
    pub exp: u64,
    pub skill_exp: u32,
    pub gold: u64,
    pub skill_points: u32,
    pub stat_points: u16,
    pub berserk_points: u8,
    pub unk_u32: u32,
    pub hp: u32,
    pub mp: u32,
    /// As in [`PlayerBytes`](crate::agent::entity_spawn::PlayerBytes).
    pub name_flags: u8,
    pub daily_pk: u8,
    pub total_pk: u16,
    pub pk_penalty: u32,
    pub berserk_level: u8,
    pub free_pvp: u8,
}

/// Item rent info. The type is a bit field, read the way the original reads it
/// `[V original handler]`: either bit adds `can_delete`, bit 1 the period
/// (begin, end), bit 2 `can_recharge` and a `u32`. Type 3 is therefore
/// `u16, u32, u32, u16, u32`; go-sro's `WriteRentInfo`, which this followed,
/// writes it `u16, u16, u32, u32, u32` — same length, swapped values. Types 1
/// and 2 read the same either way. The bit-2 `u32` is go-sro's meter rate for
/// type 2 and its packing time for type 3; the original reads both into one
/// place.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, Default, PartialEq)]
pub struct RentInfo {
    pub rent_type: u32,
    #[sro_packet(when = "rent_type & 3 != 0")]
    pub can_delete: Option<u16>,
    #[sro_packet(when = "rent_type & 1 != 0")]
    pub period_begin: Option<u32>,
    #[sro_packet(when = "rent_type & 1 != 0")]
    pub period_end: Option<u32>,
    #[sro_packet(when = "rent_type & 2 != 0")]
    pub can_recharge: Option<u16>,
    #[sro_packet(when = "rent_type & 2 != 0")]
    pub meter_rate: Option<u32>,
}

/// A magic ("blue") parameter on an item.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct MagicParam {
    pub kind: u32,
    pub value: u32,
}

/// A socket or advanced-elixir binding option on an equipment item.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct BindingOption {
    pub slot: u8,
    pub id: u32,
    pub value: u32,
}

/// The equipment item sub-record: enhancement, variance, durability, magic
/// params, then the two tagged binding-option blocks (sockets, adv. elixirs).
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct EquipmentData {
    pub opt_level: u8,
    pub variance: u64,
    pub durability: u32,
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub mag_params: Vec<MagicParam>,
    /// Binding-option tag, `1` = sockets.
    pub socket_tag: u8,
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub sockets: Vec<BindingOption>,
    /// Binding-option tag, `2` = advanced elixirs.
    pub elixir_tag: u8,
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub adv_elixirs: Vec<BindingOption>,
}

/// `SRCoS.State` (`Game/Objects/Item/SRCoS.cs:43-49`), the COS container's
/// summon state. It arrives in the item record and is updated in place by
/// `0x3040` mask bit `0x40`.
///
/// A scroll that has never been summoned has no pet behind it yet, so the
/// server writes the state byte and nothing else.
pub const COS_STATE_NEVER_SUMMONED: u8 = 1;
pub const COS_STATE_SUMMONED: u8 = 2;
pub const COS_STATE_UNSUMMONED: u8 = 3;
/// The pet behind the scroll is dead. It cannot be summoned again until it is
/// revived — a `0x704C` use answers `0xB04C` error 0x18A4 (observed live
/// 2026-08-18).
pub const COS_STATE_DEAD: u8 = 4;

/// What an item gave a pet for a time, as the pet's item tells it [F OpenVSRO, e404152d5:
/// CGItemCOSSummoner::BuildItemInfo].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CosExtra {
    /// [`CosExtra::SKILL`] or [`CosExtra::STATUS`].
    pub kind: u8,
    /// The skill, or the item that gave the status.
    pub id: u32,
    /// How long it still lasts.
    pub seconds: i32,
    /// For [`CosExtra::STATUS`] alone: the tag `BCS1` as a number, and what the status is: 1
    /// is more room in the bag.
    pub status: Option<(u32, u8)>,
}

impl CosExtra {
    /// A skill that is on the pet while it is out, as that of the potion of growth.
    pub const SKILL: u8 = 0;
    /// Something else that is so for a time, as more room in the bag.
    pub const STATUS: u8 = 5;

    fn read_from<T: Read + ReadBytesExt>(reader: &mut T) -> Result<Self, SerializationError> {
        let kind = u8::read_from(reader)?;
        Ok(CosExtra {
            kind,
            id: u32::read_from(reader)?,
            seconds: i32::read_from(reader)?,
            status: match kind {
                Self::STATUS => Some((u32::read_from(reader)?, u8::read_from(reader)?)),
                _ => None,
            },
        })
    }

    /// `None` if it has a status without being of that kind, or the other way round.
    fn write_to(&self, buf: &mut BytesMut) -> Option<()> {
        if (self.kind == Self::STATUS) != self.status.is_some() {
            return None;
        }
        buf.put_u8(self.kind);
        buf.put_u32_le(self.id);
        buf.put_i32_le(self.seconds);
        if let Some((status, value)) = self.status {
            buf.put_u32_le(status);
            buf.put_u8(value);
        }
        Some(())
    }
}

/// The class-dependent part of an inventory item. Selected via
/// [`ItemClassResolver`], which is why [`InventoryItem`] is not a plain derive.
#[derive(Debug, Clone, PartialEq)]
pub enum ItemTypeData {
    Equipment(EquipmentData),
    /// COS pet container (`TID3 == 1`). Everything past `state` is absent
    /// while the scroll has never been summoned — see [`COS_STATE_NEVER_SUMMONED`].
    CosPet {
        state: u8,
        cos_ref_id: Option<u32>,
        name: Option<String>,
        /// Present for rentable pets (`TID4 == 2`) that carry a pet.
        rent_seconds: Option<u32>,
        /// What items of the mall gave the pet for a time, at most 255.
        extras: Option<Vec<CosExtra>>,
    },
    /// Transformation-monster scroll (`TID3 == 2`): the mask's ref id.
    TransformScroll {
        mask_ref_id: u32,
    },
    /// Magic cube (`TID3 == 3`): number of contained elixirs.
    MagicCube {
        elixir_count: u32,
    },
    Expendable {
        stack_count: u16,
        /// Magic/attribute stones (`TID3 == 11`, `TID4 ∈ {1, 2}`).
        assimilation_prob: Option<u8>,
        /// Gacha cards carry their own magic-param list.
        mag_params: Vec<MagicParam>,
    },
    /// A trade good (`TID3 == 8`), with the alias of who bought it: the client reads
    /// it so wherever it reads an item `[F OpenVSRO, e404152d5]`.
    TradeGood {
        stack_count: u16,
        buyer: String,
    },
    /// A *known-class* item whose sub-type falls outside go-sro's
    /// `WriteContainerItem` switch — the server writes NO body for those, so
    /// the zero-byte record is real. An *unresolvable class*
    /// (`ItemClass::Unknown`) is NOT this case: the server knew a category
    /// and wrote its body (live-falsified 2026-08-11 — go-sro granted
    /// starter-kit expendable 46551, absent from every known client itemdata,
    /// with a `stack:u16` body; the old zero-byte assumption shifted every
    /// later record and forged a structurally-valid fake tail). `read_body`
    /// now fails fast on `ItemClass::Unknown` instead — unless a resync
    /// proved the body's width from the whole blob (`recovered_body`), in
    /// which case the skipped bytes land here too, uninterpreted.
    Unknown,
}

/// One inventory item: slot, rent info, ref id, and the class-dependent body.
#[derive(Debug, Clone, PartialEq)]
pub struct InventoryItem {
    pub slot: u8,
    pub rent: RentInfo,
    pub ref_id: u32,
    pub data: ItemTypeData,
}

impl InventoryItem {
    /// Read one item record; the resolver supplies the itemdata class that
    /// selects the sub-record shape (go-sro `WriteInventoryItem`).
    pub fn read_with<T: Read + ReadBytesExt>(
        reader: &mut T,
        resolver: &impl ItemClassResolver,
    ) -> Result<Self, SerializationError> {
        let slot = u8::read_from(reader)?;
        let rent = RentInfo::read_from(reader)?;
        let ref_id = u32::read_from(reader)?;
        let data = ItemTypeData::read_body(reader, resolver.item_class(ref_id), ref_id)?;
        Ok(InventoryItem {
            slot,
            rent,
            ref_id,
            data,
        })
    }

    /// The record as [`Self::read_with`] reads it; `None` when the item's data
    /// does not fit its class.
    pub fn write_with(&self, buf: &mut BytesMut, resolver: &impl ItemClassResolver) -> Option<()> {
        buf.put_u8(self.slot);
        self.rent.serialize_to(buf);
        buf.put_u32_le(self.ref_id);
        self.data.write_body(buf, resolver.item_class(self.ref_id))
    }
}

impl ItemTypeData {
    /// What an item of `class` holds that nothing has changed yet; `None` for an
    /// unknown class, which no record can carry. An item that does not stack
    /// ignores `count`, one without a durability `durability`.
    /// - Equipment as the vSRO server sends it (2751 worn items in 240 records)
    ///   [V capture, peer vSRO]: plus 0, variance 0 and no magic options (most),
    ///   and the two binding lists empty (all).
    /// - A stack has its count [V original handler], a stone assimilation 0 and
    ///   a card no options [U].
    /// - A pet's scroll was never summoned ([`COS_STATE_NEVER_SUMMONED`]).
    /// - A transformation scroll has no monster and a magic cube no elixirs [U].
    pub fn new_item(class: ItemClass, count: u16, durability: u32) -> Option<Self> {
        Some(match class {
            ItemClass::Equipment => ItemTypeData::Equipment(EquipmentData {
                opt_level: 0,
                variance: 0,
                durability,
                mag_params: Vec::new(),
                socket_tag: 1,
                sockets: Vec::new(),
                elixir_tag: 2,
                adv_elixirs: Vec::new(),
            }),
            ItemClass::Container { tid3: 1, .. } => ItemTypeData::CosPet {
                state: COS_STATE_NEVER_SUMMONED,
                cos_ref_id: None,
                name: None,
                rent_seconds: None,
                extras: None,
            },
            ItemClass::Container { tid3: 2, .. } => {
                ItemTypeData::TransformScroll { mask_ref_id: 0 }
            }
            ItemClass::Container { tid3: 3, .. } => ItemTypeData::MagicCube { elixir_count: 0 },
            ItemClass::Container { .. } => ItemTypeData::Unknown,
            ItemClass::Expendable { tid3: 8, .. } => ItemTypeData::TradeGood {
                stack_count: count,
                buyer: String::new(),
            },
            ItemClass::Expendable { tid3, tid4 } => ItemTypeData::Expendable {
                stack_count: count,
                assimilation_prob: (tid3 == 11 && matches!(tid4, 1 | 2)).then_some(0),
                mag_params: Vec::new(),
            },
            ItemClass::Unknown => return None,
        })
    }

    /// The COS container's summon state, for the two callers that care what a
    /// scroll's pet is doing (the inventory's tint and its tooltip).
    pub fn cos_state(&self) -> Option<u8> {
        match self {
            ItemTypeData::CosPet { state, .. } => Some(*state),
            _ => None,
        }
    }

    /// Whether this is a COS scroll whose pet is dead — the state that makes it
    /// unusable until revived.
    pub fn cos_is_dead(&self) -> bool {
        self.cos_state() == Some(COS_STATE_DEAD)
    }

    /// How many pieces lie in the stack, `None` for an item that never stacks.
    pub fn stack_count(&self) -> Option<u16> {
        match self {
            Self::Expendable { stack_count, .. } | Self::TradeGood { stack_count, .. } => {
                Some(*stack_count)
            }
            _ => None,
        }
    }

    /// [`Self::stack_count`], to change it.
    pub fn stack_count_mut(&mut self) -> Option<&mut u16> {
        match self {
            Self::Expendable { stack_count, .. } | Self::TradeGood { stack_count, .. } => {
                Some(stack_count)
            }
            _ => None,
        }
    }

    /// Read the class-dependent body that follows an item's slot/rent/ref
    /// header (go-sro `WriteInventoryItem`'s routing). `ref_id` is context
    /// for the unresolvable-class error.
    fn read_body<T: Read + ReadBytesExt>(
        reader: &mut T,
        class: ItemClass,
        ref_id: u32,
    ) -> Result<Self, SerializationError> {
        let data = match class {
            ItemClass::Equipment => ItemTypeData::Equipment(EquipmentData::read_from(reader)?),
            ItemClass::Container { tid3, tid4 } => match tid3 {
                1 => {
                    // xBot `PacketParser.cs:486-494` writes the four trailing
                    // fields only once a pet exists behind the scroll, so a
                    // freshly bought one is a single state byte. Reading them
                    // unconditionally desynced the rest of the item list.
                    let state = u8::read_from(reader)?;
                    let summoned = state != COS_STATE_NEVER_SUMMONED;
                    ItemTypeData::CosPet {
                        state,
                        cos_ref_id: if summoned {
                            Some(u32::read_from(reader)?)
                        } else {
                            None
                        },
                        name: if summoned {
                            Some(read_string(reader)?)
                        } else {
                            None
                        },
                        rent_seconds: if summoned && tid4 == 2 {
                            Some(u32::read_from(reader)?)
                        } else {
                            None
                        },
                        extras: if summoned {
                            let count = u8::read_from(reader)?;
                            let extras = (0..count).map(|_| CosExtra::read_from(reader));
                            Some(extras.collect::<Result<_, _>>()?)
                        } else {
                            None
                        },
                    }
                }
                2 => ItemTypeData::TransformScroll {
                    mask_ref_id: u32::read_from(reader)?,
                },
                3 => ItemTypeData::MagicCube {
                    elixir_count: u32::read_from(reader)?,
                },
                // go-sro's WriteContainerItem switch writes nothing for other
                // TID3 values — a zero-byte body (see ItemTypeData::Unknown)
                _ => ItemTypeData::Unknown,
            },
            ItemClass::Expendable { tid3: 8, .. } => ItemTypeData::TradeGood {
                stack_count: u16::read_from(reader)?,
                buyer: read_string(reader)?,
            },
            ItemClass::Expendable { tid3, tid4 } => {
                let stack_count = u16::read_from(reader)?;
                let assimilation_prob = if tid3 == 11 && (tid4 == 1 || tid4 == 2) {
                    Some(u8::read_from(reader)?)
                } else {
                    None
                };
                // Gacha cards only (`TID3 == 14`, WIN/LOSE via TID4). go-sro's
                // source has `TypeID3 == 14 || TypeID4 == 2`, but a live
                // capture proved its server data never hits the `TID4 == 2`
                // arm for ordinary expendables: an MP potion (TID3 1, TID4 2)
                // arrived stack-only, and taking that arm swallowed 120
                // phantom mag-param bytes and derailed the whole section.
                let mag_params = if tid3 == 14 {
                    let count = u8::read_from(reader)?;
                    let mut params = Vec::with_capacity(count as usize);
                    for _ in 0..count {
                        params.push(MagicParam::read_from(reader)?);
                    }
                    params
                } else {
                    Vec::new()
                };
                ItemTypeData::Expendable {
                    stack_count,
                    assimilation_prob,
                    mag_params,
                }
            }
            ItemClass::Unknown => {
                // The server wrote a body of unknown width for this record —
                // pretending it is zero bytes would shift every following
                // record (see the variant doc). Fail the section instead.
                return Err(SerializationError::UnknownVariation(
                    ref_id as usize,
                    "unresolvable item ref — record width unknown",
                ));
            }
        };
        Ok(data)
    }
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct Mastery {
    pub id: u32,
    pub level: u8,
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct KnownSkill {
    pub id: u32,
    /// Raw wire byte; 1 = enabled on live servers.
    pub enabled: u8,
}

/// The mastery + skill section: both are `1 → entry, 2 → end` tagged lists
/// (the derive's `break` list type), each preceded by an unknown byte.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq)]
pub struct MasterySkillSection {
    pub unk_begin: u8,
    #[sro_packet(list_type = "break")]
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub masteries: Vec<Mastery>,
    pub unk_mid: u8,
    #[sro_packet(list_type = "break")]
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub skills: Vec<KnownSkill>,
}

/// The quest section head: completed quest ids plus the active-quest count.
/// Active quest records have an unverified shape, so the parser only proceeds
/// when the count is zero (go-sro sends none).
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq)]
pub struct QuestSection {
    pub completed_count: u16,
    #[sro_packet(list_type = "by-size-field", size_field = "completed_count")]
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub completed: Vec<u32>,
    pub active_count: u8,
}

/// An active quest's `quest_type` is a bit field, one block of the record per
/// bit `[V original handler]`. Captured records carry 24 (state + objectives,
/// 595 of 765) and 88 (the same plus the NPC list, 170, each with one NPC).
///
/// The time left ([`ActiveQuest::time_remain`]), read before the state.
pub const QUEST_HAS_TIME: u8 = 0x04;
/// `u8` state.
pub const QUEST_HAS_STATE: u8 = 0x08;
/// The objective list.
pub const QUEST_HAS_OBJECTIVES: u8 = 0x10;
/// The count-prefixed target-NPC ref ids, last.
pub const QUEST_HAS_NPCS: u8 = 0x40;

/// An objective's counter count of 0xFF has no counters behind it: the original
/// reads none `[V original handler]`, unlike every smaller count.
const NO_COUNTERS: u8 = 0xFF;

// The states of an objective [F OpenVSRO, e404152d5].
pub const OBJECTIVE_DONE: u8 = 0;
pub const OBJECTIVE_OPEN: u8 = 1;
/// Done by what the record tells of. The original shows it as done from then on.
pub const OBJECTIVE_COMPLETED: u8 = 2;

/// One objective line of an active quest.
#[derive(Debug, Clone, PartialEq)]
pub struct QuestObjective {
    pub id: u8,
    /// [`OBJECTIVE_OPEN`] or one of its siblings.
    pub state: u8,
    /// Text key the client resolves through textdata, e.g.
    /// `SN_CON_QNO_CH_SMITH_1`.
    pub name: String,
    /// `false` when the counter count is `0xFF` and no counters follow (`tasks`
    /// is then empty). A count of 0 is `true` with no tasks. Kept apart so the
    /// record writes back as it was read.
    pub counted: bool,
    pub tasks: Vec<u32>,
}

/// [`ActiveQuest::time_remain`] of a quest without a time limit. The original
/// also assumes it when a record names no time.
pub const QUEST_NO_TIME_LIMIT: ServerTime = ServerTime { packed: u32::MAX };

/// An active quest, as written between the completed-quest ids and the
/// collection book.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ActiveQuest {
    pub ref_id: u32,
    /// How often the quest was done, in the low four bits, and how often it can be,
    /// in the others: 0 for one without an end `[F OpenVSRO, e404152d5]`.
    pub achievements: u8,
    pub auto_share_required: u8,
    /// Which blocks follow, one bit each ([`QUEST_HAS_TIME`] and its siblings).
    pub quest_type: u8,
    /// The time left, packed like the server's clock: day, hour and minute say
    /// how many days, hours and minutes are left, the rest is 0
    /// `[F OpenVSRO, e404152d5]`. See [`QUEST_NO_TIME_LIMIT`].
    pub time_remain: Option<ServerTime>,
    pub state: Option<u8>,
    pub objectives: Vec<QuestObjective>,
    pub target_npcs: Vec<u32>,
}

/// What follows the active quests: the quest-mark count, then the collection
/// book.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq)]
pub struct CollectionBook {
    /// The third list of the quest part, the quest marks `[V original handler]`;
    /// no captured body carries one. A mark's width depends on a flag of the
    /// character object that the record does not hold, so only a count of 0 is
    /// read on; marks behind a count above 0 would shift the rest.
    pub quest_mark_count: u8,
    /// The themes in which there is a talisman. The original counts the themes
    /// here, not the entries [F OpenVSRO, e404152d5]; that is the same as long as
    /// no theme has more than 32 slots, and in the user's tables each has 8.
    #[sro_packet(size = 4, max = none, reason = "s2c: only the server builds it")]
    pub themes: Vec<CollectedTalismans>,
}

/// Which talismans of a theme are in the collection book, 32 slots to an entry
/// [F OpenVSRO, e404152d5].
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct CollectedTalismans {
    /// The second column of `collectionbook_theme.txt`.
    pub theme: u32,
    /// Which 32 slots: 0 for the slots 1 to 32.
    pub word: u32,
    /// The first of them is bit 0.
    pub bits: u32,
}

impl CollectedTalismans {
    /// The entries for the talismans `held`, each by its theme and its slot there,
    /// from 1.
    pub fn of(held: impl IntoIterator<Item = (u32, u32)>) -> Vec<CollectedTalismans> {
        let mut words: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        for (theme, slot) in held {
            let at = slot - 1;
            *words.entry((theme, at / 32)).or_default() |= 1 << (at % 32);
        }
        let entry = |((theme, word), bits)| CollectedTalismans { theme, word, bits };
        words.into_iter().map(entry).collect()
    }

    /// The talismans of the entry, as [`CollectedTalismans::of`] takes them.
    pub fn held(self) -> impl Iterator<Item = (u32, u32)> {
        let set = (0..32).filter(move |bit| self.bits & (1 << bit) != 0);
        set.map(move |bit| (self.theme, self.word * 32 + bit + 1))
    }
}

/// SRO position as written by go-sro's `WritePosition`: a region id,
/// region-local float coordinates and a heading. Shared by CHARACTER_DATA and
/// the entity-spawn records.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct SpawnPosition {
    pub region: u16,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub heading: u16,
}

/// The movement block: either a destination or a standing turn, read as the
/// original client reads it [V original handler]. A destination's region is
/// followed by three coordinates, u16 each when the region's bit 15 is clear
/// (the overworld) and i32 each when it is set (a dungeon), a region of 0
/// included. The width branches on a field of the block itself, which the
/// derive cannot express, so the block is read by [`EntityMovement::read`].
/// The spawn records and CHARACTER_DATA (0x3013) both read it there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EntityMovement {
    pub has_destination: bool,
    pub move_type: u8,
    pub dest_region: Option<u16>,
    pub dest_x: Option<i32>,
    pub dest_y: Option<i32>,
    pub dest_z: Option<i32>,
    /// Without a destination only: 0 = it stands, 1 = it goes on in the
    /// direction `angle`, sent there by a click into the sky or a key.
    pub source: Option<u8>,
    pub angle: Option<u16>,
}

impl EntityMovement {
    /// Read the movement block.
    pub fn read<T: Read + ReadBytesExt>(reader: &mut T) -> Result<Self, SerializationError> {
        let has_destination = u8::read_from(reader)? != 0;
        let move_type = u8::read_from(reader)?;
        let mut movement = EntityMovement {
            has_destination,
            move_type,
            ..Default::default()
        };
        if has_destination {
            let dest_region = u16::read_from(reader)?;
            movement.dest_region = Some(dest_region);
            let mut coord = || -> Result<i32, SerializationError> {
                if is_dungeon(dest_region) {
                    i32::read_from(reader)
                } else {
                    Ok(u16::read_from(reader)? as i32)
                }
            };
            movement.dest_x = Some(coord()?);
            movement.dest_y = Some(coord()?);
            movement.dest_z = Some(coord()?);
        } else {
            movement.source = Some(u8::read_from(reader)?);
            movement.angle = Some(u16::read_from(reader)?);
        }
        Ok(movement)
    }
}

/// An active buff in the character-state block.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveBuff {
    pub ref_skill_id: u32,
    /// The id 0xB0BD gave the buff and 0xB072 ends it by: in all 7 captured
    /// records whose buff was seen to begin [V capture, peer vSRO].
    pub buff_instance_id: u32,
    /// Of an aura alone: 1 on its caster, 2 on who has it from them. Only the
    /// skill says that it is there, so a derived reader does not know of it
    /// [F OpenVSRO, e404152d5].
    #[sro_packet(when = "false")]
    pub holder: Option<u8>,
}

/// The character-state block shared by spawn records and CHARACTER_DATA:
/// life/motion/body states, the three movement speeds, and active buffs.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct EntityState {
    pub life_state: u8,
    pub unk: u8,
    pub motion_state: u8,
    pub body_state: u8,
    /// Movement speeds in game units per second.
    pub walk_speed: f32,
    pub run_speed: f32,
    pub hwan_speed: f32,
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub buffs: Vec<ActiveBuff>,
}

/// The job block following the character name.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct JobInfo {
    pub job_name: String,
    pub job_type: u8,
    pub job_level: u8,
    pub job_exp: u32,
    /// What the character earned for its job this week [V PK2, `UIIT_STT_JOBGUILD_MYCONTRIBUTE`].
    pub job_contribution: u32,
    /// The gold the guild of a thief or a hunter owes it.
    pub job_reward: u32,
}

/// A quickslot (vSRO shape; go-sro sends none). Slot 0 is the one of the right
/// mouse button, 1 to 40 are the four pages, 41 to 50 the additional bar. `kind`
/// says what `data` is: 73 a skill, 70 a slot of the bag, 71 one of what is worn,
/// 74 an action, 37 a command for a pet [F OpenVSRO, e404152d5].
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct Hotkey {
    pub slot: u8,
    pub kind: u8,
    pub data: u32,
}

/// 0x7158 — client → server, the per-character client settings the server
/// keeps for it: the quickslots and the automatic potions. One opcode, three
/// payloads, discriminated on the leading byte. The server sends all of it back
/// with the next 0x3013 ([`PlayerExtras::settings_mark`] and what follows).
///
/// Measured over every `0x7158.log` in this workspace (39 files): 118 frames,
/// 112 independent, **118 of 118 c2s**. From original-client sessions: 81
/// two-byte frames of kind 0, 29 seven-byte frames of kind 1, one eight-byte
/// frame of kind 2. Nothing answers it in any session.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ClientSettingsSave {
    /// Kind 0: everything kept so far is void, and `mark` stands from now on. The
    /// original client sends it after its 0x3012 when the mark of its record was
    /// not 7 [F OpenVSRO, e404152d5]; all 81 original frames are `00 07`.
    #[sro_packet(value = 0)]
    Reset { mark: u8 },
    /// Kind 1: a quickslot, the [`Hotkey`] record of 0x3013 sent back; one with
    /// kind and data 0 is empty [F OpenVSRO, e404152d5].
    #[sro_packet(value = 1)]
    Hotkey {
        slot: u8,
        content_kind: u8,
        data: u32,
    },
    /// Kind 2: the automatic potions, for HP, for MP and against ailments. In
    /// each word bit 15 says whether it is on, bits 8 to 14 hold the percentage
    /// below which it drinks, and the low byte the quickslot it drinks from: its
    /// tens plus 1 in the upper half, its ones in the lower, where a multiple of
    /// ten has the tens and 10. `delay` is in 100 ms, and with bit 7 it is the
    /// player's own [F OpenVSRO, e404152d5]. So the one original frame,
    /// `02 11b2 4a01 4a00 05`, has only the HP on, at 50 % from slot 1.
    #[sro_packet(value = 2)]
    AutoPotion {
        hp: u16,
        mp: u16,
        universal: u16,
        delay: u8,
    },
}

/// Account/session flags at the end of the record.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq)]
pub struct PlayerExtras {
    pub pvp_state: u8,
    pub transport_flag: u8,
    pub in_combat: u8,
    /// Present when riding a transport: the original reads it for a flag of
    /// exactly 1 `[V original handler]`.
    #[sro_packet(when = "transport_flag == 1")]
    pub transport_id: Option<u32>,
    /// The [`ArenaSide::byte`](crate::agent::barena::ArenaSide::byte) of the team it fights in
    /// [F OpenVSRO, e404152d5].
    pub team: u8,
    /// The hints that the character has seen
    /// ([`crate::agent::guide::GameGuideFlagRequest`]).
    pub guide_flag: u64,
    pub jid: u32,
    pub gm: bool,
    /// Not 7 while the client has left no settings: 0 with 13 of 308 captured
    /// records, none of which has a quickslot, and 7 with the rest
    /// [V capture, peer vSRO]. See [`ClientSettingsSave::Reset`].
    pub settings_mark: u8,
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub hotkeys: Vec<Hotkey>,
    pub auto_hp: u16,
    pub auto_mp: u16,
    pub auto_universal: u16,
    pub auto_potion_delay: u8,
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub blocked_whispers: Vec<String>,
    /// The game world it is in, in the low half, and which copy of it that is
    /// [F OpenVSRO, e404152d5]: 0x00010001 in all 243 captured records.
    pub world: u32,
    /// The server events that run, by the ids of
    /// [`ServerEventUpdate`](crate::agent::ingame::ServerEventUpdate) [F OpenVSRO, e404152d5].
    /// None did in all 243 captured records.
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub events: Vec<u32>,
}

/// The spawn essentials extracted from a CHARACTER_DATA body: the unique id
/// and the position it precedes (plus the record-head ref id).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParsedCharacterData {
    pub unique_id: u32,
    pub ref_id: u32,
    pub region: u16,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub heading: u16,
}

/// Everything extracted from a CHARACTER_DATA body. Each section is `None`
/// when its stage did not parse; `spawn`/`state`/`name` may still be present
/// via the anchor fallback even when the forward pass died earlier.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParsedCharacterInfo {
    pub stats: Option<CharacterStats>,
    pub inventory_size: Option<u8>,
    pub inventory: Option<Vec<InventoryItem>>,
    pub avatar_items: Option<Vec<InventoryItem>>,
    /// Slot capacity of the avatar section (its `size` byte).
    pub avatar_inventory_size: Option<u8>,
    pub masteries: Option<Vec<Mastery>>,
    pub skills: Option<Vec<KnownSkill>>,
    /// The byte before the mastery list and the byte before the skill list.
    /// Their meaning is unknown; they are kept so the record can be written
    /// back as it was read.
    pub mastery_skill_unknown: Option<[u8; 2]>,
    pub completed_quests: Option<Vec<u32>>,
    pub active_quests: Option<Vec<ActiveQuest>>,
    pub collection: Option<CollectionBook>,
    pub spawn: Option<ParsedCharacterData>,
    pub movement: Option<EntityMovement>,
    pub state: Option<EntityState>,
    pub name: Option<String>,
    pub job: Option<JobInfo>,
    pub extras: Option<PlayerExtras>,
    /// Every stage parsed and the reader consumed the whole blob — the layout
    /// is fully pinned for this server.
    pub fully_parsed: bool,
    /// Name of the first stage that failed to parse, for diagnostics.
    pub failed_stage: Option<&'static str>,
    /// How far (in bytes) the forward pass got, for diagnostics.
    pub forward_parsed_to: usize,
    /// One entry per item record the forward pass started to read (main and
    /// avatar inventory alike, in read order). Pure diagnostics: on a stage
    /// failure the first `Unknown`-class entry usually marks where the stream
    /// drifted — the item *before* it read the wrong number of body bytes.
    pub item_trace: Vec<ItemReadTrace>,
    /// Set when an item section stopped on a record whose width could not be
    /// derived; the items before it are still in `inventory`/`avatar_items`.
    pub item_stop: Option<ItemSectionStop>,
    /// Set when such a record was crossed by a validated resync instead
    /// (`item_stop` is then `None`): the ref id and the body width the resync
    /// proved. Diagnostics — the record itself is in the inventory with an
    /// [`ItemTypeData::Unknown`] body.
    pub recovered_body: Option<RecoveredItemBody>,
}

/// An unresolvable record whose body width was recovered by resync.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecoveredItemBody {
    pub ref_id: u32,
    pub body_len: usize,
}

/// An item section's result: what was decoded, plus where it stopped if a
/// record could not be decoded.
///
/// Idea (#455): the original client checks the read cursor against the end
/// only in a debug build; a shipping build force-consumes the
/// remainder and carries on. So consuming fewer bytes than the body is the
/// original's own behaviour, and a section that cannot derive one record's
/// width must return the records it *did* read rather than nothing (#425: an
/// unresolvable ref id threw away 25 already-decoded items).
#[derive(Debug, Clone, Default)]
pub struct ItemSection {
    /// Slot capacity of the section (the `size` byte).
    pub size: u8,
    /// The items decoded before the section ended or stopped.
    pub items: Vec<InventoryItem>,
    /// `Some` when a record could not be decoded; everything after it in the
    /// packet is unreliable, so the caller must stop its forward pass.
    pub stopped_at: Option<ItemSectionStop>,
}

/// Where an item section stopped short: the record index, its start offset in
/// the blob, and the ref id whose class could not be resolved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ItemSectionStop {
    pub index: u8,
    pub offset: usize,
    pub ref_id: u32,
}

/// Diagnostic record of one item-record read attempt: where it started, its
/// header fields, the class the resolver picked, and where the read ended
/// (header end if the body errored).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ItemReadTrace {
    pub start_offset: usize,
    pub end_offset: usize,
    pub slot: u8,
    pub rent_type: u32,
    pub ref_id: u32,
    pub class: ItemClass,
}

/// How far from the middle of a dungeon a place may be. The furthest door between
/// two rooms is 22,270 units away [V Data.pk2].
const DUNGEON_REACH: f32 = 16.0 * REGION_SIZE;

/// Region-local coordinates span one [`REGION_SIZE`] tile; a real spawn is never at
/// region 0, and its height stays within a sane band. In a dungeon they count from
/// its middle and may be negative; the low byte alone says which one it is, from 1
/// on. Used to reject a stray byte sequence that happens to look like a position
/// during the scan.
fn plausible(region: u16, x: f32, y: f32, z: f32) -> bool {
    let sane = if is_dungeon(region) {
        let near = |v: f32| v == 0.0 || (0.01..=DUNGEON_REACH).contains(&v.abs());
        (1..=0xFF).contains(&(region & 0x7FFF)) && near(x) && near(z)
    } else {
        region != 0 && sane_coord(x) && sane_coord(z)
    };
    sane && y.is_finite() && y.abs() <= 5000.0
}

/// A region-local horizontal coordinate lies in `[0, REGION_SIZE]`. Below a
/// hundredth it is no place but a stray float (subnormals and the like), which
/// would let random blob bytes pass as a position when scanning without a known
/// unique id. A player does stand between 0.01 and 1: 12 of 495 captured spawn
/// records do, at 6 places on the south edge of Jangan's region (z 0.15 to
/// 0.19), for one region 25000 at z 0.1627 (`packet_dump/0x3013.log`,
/// 2026-08-17T09:21:07.937Z). The bound of a dungeon is the same
/// ([`plausible`]).
fn sane_coord(v: f32) -> bool {
    v == 0.0 || (v.is_normal() && (0.01..=REGION_SIZE).contains(&v))
}

fn read_u32_at(raw: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(raw.get(off..off + 4)?.try_into().ok()?))
}

/// A u16-length-prefixed string, read lossily (SRO names are single-byte and
/// not always valid UTF-8; the derive's strict `String` handling is fine for
/// the job block, but the character name must survive any encoding).
fn read_string<T: Read + ReadBytesExt>(reader: &mut T) -> Result<String, SerializationError> {
    let len = u16::read_from(reader)? as usize;
    let mut bytes = vec![0u8; len];
    reader.read_exact(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Decode a `SpawnPosition` at `off` and lift it into a [`ParsedCharacterData`]
/// if plausible.
fn read_position_at(
    raw: &[u8],
    off: usize,
    unique_id: u32,
    ref_id: u32,
) -> Option<ParsedCharacterData> {
    let mut cursor = Cursor::new(raw.get(off..)?);
    let pos = SpawnPosition::read_from(&mut cursor).ok()?;
    if !plausible(pos.region, pos.x, pos.y, pos.z) {
        return None;
    }
    Some(ParsedCharacterData {
        unique_id,
        ref_id,
        region: pos.region,
        x: pos.x,
        y: pos.y,
        z: pos.z,
        heading: pos.heading,
    })
}

/// Find the spawn position + unique id in a CHARACTER_DATA body. Scans for a
/// `u32` immediately followed by a plausible position block, taking that `u32`
/// as the unique id — the layout go-sro writes (`UniqueID` then
/// `WritePosition`).
///
/// `expected_unique_id` optionally pins the scan to a known id (from
/// `CelestialPosition`, when it arrived first) so a coincidental earlier
/// position can't win; pass `None` to accept the first plausible position and
/// read its unique id straight from the blob. Returns `None` if no plausible
/// position (matching the id, if given) is found.
///
/// Production code goes through [`parse_character_info`] (which uses the scan
/// as its fallback); this stays as the standalone anchor primitive for tests
/// and diagnostics.
#[allow(dead_code)]
pub fn parse_character_data(
    raw: &[u8],
    expected_unique_id: Option<u32>,
) -> Option<ParsedCharacterData> {
    scan_character_data(raw, expected_unique_id).map(|(parsed, _)| parsed)
}

/// The scan behind [`parse_character_data`], additionally returning the offset
/// just past the position block so the caller can keep reading the tail
/// (movement, state, name) from there.
fn scan_character_data(
    raw: &[u8],
    expected_unique_id: Option<u32>,
) -> Option<(ParsedCharacterData, usize)> {
    // The character's ref id sits at the start of the record (after the 4-byte
    // server time); cosmetic here, so default to 0 if the body is truncated.
    let ref_id = read_u32_at(raw, 4).unwrap_or(0);

    // id (4 bytes) + position block (u16 + 3×f32 + u16 = 16 bytes).
    const AFTER_POSITION: usize = 4 + 16;

    let mut found: Option<(ParsedCharacterData, usize)> = None;
    let mut off = 0;
    while off + 4 <= raw.len() {
        let Some(candidate_id) = read_u32_at(raw, off) else {
            break;
        };
        // When the id is known, only test positions that follow *that* id.
        if expected_unique_id.is_none_or(|want| want == candidate_id) {
            if let Some(parsed) = read_position_at(raw, off + 4, candidate_id, ref_id) {
                // With a known id, the first id-matching position is the answer.
                if expected_unique_id.is_some() {
                    return Some((parsed, off + AFTER_POSITION));
                }
                // Without one, we're inferring the id from the position's
                // neighbour, so accept it only if the whole blob yields a single
                // plausible position — a second match means we can't tell the
                // real spawn from a coincidence, and the caller should wait for
                // the id from `CelestialPosition` instead.
                if found.is_some() {
                    return None;
                }
                found = Some((parsed, off + AFTER_POSITION));
            }
        }
        off += 1;
    }
    found
}

/// Fully parse a CHARACTER_DATA body: forward pass per the go-sro write order,
/// cross-checked against the anchor scan (see the module doc). Never fails
/// outright — absent sections are `None` and `failed_stage`/`forward_parsed_to`
/// say where and why the forward pass stopped.
pub fn parse_character_info(
    raw: &[u8],
    expected_unique_id: Option<u32>,
    resolver: &impl ItemClassResolver,
) -> ParsedCharacterInfo {
    let mut info = ParsedCharacterInfo::default();
    let mut cursor = Cursor::new(raw);
    forward_parse(&mut cursor, resolver, &mut info, None);
    info.forward_parsed_to = cursor.position() as usize;

    // A record of unresolvable width stops the forward pass where it stands,
    // which throws away every section behind it (#425: 710 of 1296 bytes).
    // Try to resync across it — see `recover_item_stop`.
    if let Some(stop) = info.item_stop {
        if let Some(recovered) = recover_item_stop(raw, expected_unique_id, resolver, stop) {
            return recovered;
        }
    }

    // The forward tail is trusted when its position was plausible (checked
    // while parsing) and its unique id matches the known one, if any.
    let forward_ok = match (&info.spawn, expected_unique_id) {
        (Some(spawn), Some(id)) => spawn.unique_id == id,
        (Some(_), None) => true,
        (None, _) => false,
    };
    if forward_ok {
        info.fully_parsed = info.failed_stage.is_none() && info.forward_parsed_to == raw.len();
        return info;
    }

    // Forward pass died before the tail or disagreed with the known id: the
    // variable middle can't be trusted. Keep the fixed-offset stats and the
    // diagnostics, rebuild the tail from the anchor scan. Exception: when BOTH
    // item sections parsed (the failure hit masteries or later), two
    // consecutive structurally-valid sections make a misaligned inventory very
    // unlikely — keep it so one drifted late section doesn't blank the items.
    // (Not on a tail id mismatch though — then the whole blob is suspect.)
    // A record whose class is unresolvable is never read (`read_body` fails
    // fast), so an `Unknown` entry can only be the *last* one in the trace, and
    // it is exactly the record the section stopped on. Every record before it
    // ended where the next began, so a stopped-short section's items are as
    // trustworthy as a completed one's (#455) — an `Unknown` anywhere earlier
    // would mean a later width was guessed, and voids the whole section.
    let drifted = info
        .item_trace
        .split_last()
        .map(|(_, before)| before)
        .unwrap_or(&[])
        .iter()
        .any(|t| t.class == ItemClass::Unknown);
    let items_trusted = info.failed_stage.is_some()
        && (info.avatar_items.is_some() || info.item_stop.is_some())
        && !drifted;
    let failed_stage = info.failed_stage.or(Some("tail id mismatch"));
    let mut fallback = ParsedCharacterInfo {
        stats: info.stats,
        inventory_size: if items_trusted {
            info.inventory_size
        } else {
            None
        },
        inventory: if items_trusted { info.inventory } else { None },
        avatar_items: if items_trusted {
            info.avatar_items
        } else {
            None
        },
        failed_stage,
        forward_parsed_to: info.forward_parsed_to,
        item_trace: info.item_trace,
        item_stop: info.item_stop,
        ..Default::default()
    };
    if let Some((spawn, after_position)) = scan_character_data(raw, expected_unique_id) {
        fallback.spawn = Some(spawn);
        let mut cursor = Cursor::new(raw);
        cursor.set_position(after_position as u64);
        if let Ok(movement) = EntityMovement::read(&mut cursor) {
            if let Ok(state) = EntityState::read_from(&mut cursor) {
                if state_plausible(&state) {
                    fallback.movement = Some(movement);
                    fallback.state = Some(state);
                    if let Ok(name) = read_string(&mut cursor) {
                        if name_plausible(&name) {
                            fallback.name = Some(name);
                            read_anchored_tail_rest(raw, &mut cursor, &mut fallback);
                        }
                    }
                }
            }
        }
    }
    fallback
}

/// Continue the anchor-rebuilt tail past the name, through the job block and
/// the account/session extras.
///
/// Idea: both blocks sit *behind* the anchor, so reading them needs no
/// knowledge of the item width the forward pass choked on. They are also the
/// only wire source for four live client features — the hotkey bar layout, the
/// auto-potion settings, the GM flag and the transport the character is riding
/// — so dropping them turns those off for the whole session.
///
/// The acceptance rule is the strongest one available here and it is cheap:
/// both blocks must parse **and** land exactly on the blob's last byte, so a
/// partial read is discarded instead of half-applied. Measured on the user's
/// 243 captured bodies with a resolver that routes nothing — the state of the
/// hermetic replay test, where every body stops on its first item record:
/// 243/243 land on the last byte, and all 243 yield the same job and extras
/// the forward pass reads once the widths are known.
///
/// With the user's own itemdata those 243 bodies parse forward anyway today
/// (the resync pins all three unknown refs), so this is the net for the next
/// unknown ref rather than a daily win — the exact shape of the 2026-10-02
/// live failure, where ref 46551 cost a character 189 of 639 bytes.
/// (Local measurement mirror `fixes/messbank_cdtail.py`, 2026-10-23.)
fn read_anchored_tail_rest(
    raw: &[u8],
    cursor: &mut Cursor<&[u8]>,
    fallback: &mut ParsedCharacterInfo,
) {
    let Ok(job) = JobInfo::read_from(cursor) else {
        return;
    };
    let Ok(extras) = PlayerExtras::read_from(cursor) else {
        return;
    };
    if cursor.position() as usize != raw.len() {
        return;
    }
    fallback.job = Some(job);
    fallback.extras = Some(extras);
}

/// The anchor-continued tail has no id to validate against, so gate the state
/// block on sane speeds instead (go-sro defaults: walk 16, run 50, hwan 100).
fn state_plausible(state: &EntityState) -> bool {
    let sane = |v: f32| v.is_finite() && (0.0..=1000.0).contains(&v);
    sane(state.walk_speed) && state.run_speed > 0.0 && sane(state.run_speed)
}

fn name_plausible(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && !name.chars().any(|c| c.is_control())
}

/// Widest body a resync will attribute to an unresolvable record. The search
/// is bounded only for cost — every candidate is validated against the whole
/// blob, so the bound decides how big a record we can recover, never whether a
/// recovery is correct. 64 bytes covers every body go-sro's
/// `WriteInventoryItem` writes short of a magic-param-laden equipment record.
const MAX_RECOVERED_BODY: usize = 64;

/// Skip instruction for the one record whose class could not be resolved:
/// consume `body_len` bytes at `offset` and carry on.
#[derive(Debug, Clone, Copy)]
struct UnknownBody {
    /// Start offset of the *record* (its slot byte), as reported by
    /// [`ItemSectionStop::offset`].
    offset: usize,
    body_len: usize,
}

/// Resync across a record whose width we cannot derive.
///
/// Idea: we cannot classify the ref id (the server's item table has rows the
/// client's itemdata does not — live refs 46551, 46560 and 23273), but we can
/// *test* a width: assume the body is `n` bytes, replay the whole forward
/// pass, and keep `n` only if every following section then parses and the pass
/// consumes the blob to the last byte with the expected unique id in the tail.
/// A wrong `n` shifts every later record, so it practically never survives
/// that.
///
/// That test is one equation, so it pins one unknown — and sometimes not even
/// that: over the user's 243 captured bodies the stopper ref 46551 left
/// *seven* widths (2, 29, 35, 41, 47, 53, 59) all explaining the blob, and the
/// resync refused. The tie-break below is [`sections_in_slot_order`], which
/// resolves exactly those nine captures to the width the next record header
/// independently proves (2). An ambiguity that survives both keeps today's
/// stop-and-report behaviour rather than guessing.
fn recover_item_stop(
    raw: &[u8],
    expected_unique_id: Option<u32>,
    resolver: &impl ItemClassResolver,
    stop: ItemSectionStop,
) -> Option<ParsedCharacterInfo> {
    let mut explained = Vec::new();
    let mut ordered = Vec::new();
    for body_len in 0..=MAX_RECOVERED_BODY.min(raw.len().saturating_sub(stop.offset)) {
        let attempt = replay_with_width(raw, expected_unique_id, resolver, stop, body_len);
        if let Some(candidate) = attempt {
            explained.push(body_len);
            if sections_in_slot_order(&candidate) {
                ordered.push(body_len);
            }
        }
    }
    // A single explanation wins outright; the slot order only decides between
    // several, so a server that writes its slots in another order keeps
    // exactly the behaviour it has today.
    let body_len = match (explained.as_slice(), ordered.as_slice()) {
        ([single], _) => *single,
        (_, [single]) => *single,
        _ => return None,
    };
    replay_with_width(raw, expected_unique_id, resolver, stop, body_len)
}

/// One resync attempt: replay the forward pass with `body_len` bytes assumed
/// for the stopper record, and return the result only if it explains the whole
/// blob (every stage parsed, reader at the last byte, expected id in the tail).
fn replay_with_width(
    raw: &[u8],
    expected_unique_id: Option<u32>,
    resolver: &impl ItemClassResolver,
    stop: ItemSectionStop,
    body_len: usize,
) -> Option<ParsedCharacterInfo> {
    let mut candidate = ParsedCharacterInfo::default();
    let mut cursor = Cursor::new(raw);
    forward_parse(
        &mut cursor,
        resolver,
        &mut candidate,
        Some(UnknownBody {
            offset: stop.offset,
            body_len,
        }),
    );
    candidate.forward_parsed_to = cursor.position() as usize;
    let tail_ok = match (&candidate.spawn, expected_unique_id) {
        (Some(spawn), Some(id)) => spawn.unique_id == id,
        (Some(_), None) => true,
        (None, _) => false,
    };
    if candidate.failed_stage.is_some() || candidate.forward_parsed_to != raw.len() || !tail_ok {
        return None;
    }
    candidate.fully_parsed = true;
    candidate.recovered_body = Some(RecoveredItemBody {
        ref_id: stop.ref_id,
        body_len,
    });
    Some(candidate)
}

/// Both item sections read in strictly ascending slot order, every slot inside
/// the section's capacity.
///
/// Only a tie-break for the resync, never a parse rule: go-sro writes the
/// section by iterating a Go map (`char_selection_join_handler.go:321`), whose
/// order is deliberately randomised, so slot order is not a protocol
/// guarantee. It is what the *captured* server does — 7117 records in 188
/// sections, none unsorted, no slot at or above its section's size — which is
/// enough to rank two widths that the blob alone cannot separate.
fn sections_in_slot_order(info: &ParsedCharacterInfo) -> bool {
    let ascending =
        |items: &[InventoryItem]| items.windows(2).all(|pair| pair[0].slot < pair[1].slot);
    let inventory = info.inventory.as_deref().unwrap_or(&[]);
    let avatar = info.avatar_items.as_deref().unwrap_or(&[]);
    ascending(inventory)
        && ascending(avatar)
        && info
            .inventory_size
            .is_none_or(|size| inventory.iter().all(|item| item.slot < size))
}

/// Run the staged forward pass, filling `info` section by section. Stops at
/// the first stage that fails, recording its name. `unknown_body` carries a
/// resync attempt's width for the one unresolvable record (see
/// [`recover_item_stop`]); `None` is the plain first pass.
fn forward_parse(
    cursor: &mut Cursor<&[u8]>,
    resolver: &impl ItemClassResolver,
    info: &mut ParsedCharacterInfo,
    unknown_body: Option<UnknownBody>,
) {
    macro_rules! stage {
        ($name:literal, $expr:expr) => {
            match $expr {
                Ok(v) => v,
                Err(_) => {
                    info.failed_stage = Some($name);
                    return;
                }
            }
        };
    }

    info.stats = Some(stage!("stats", CharacterStats::read_from(cursor)));

    let inventory = stage!(
        "inventory",
        read_item_section(cursor, resolver, &mut info.item_trace, unknown_body)
    );
    info.inventory_size = Some(inventory.size);
    info.inventory = Some(inventory.items);
    if let Some(stop) = inventory.stopped_at {
        // The section handed back what it read; the rest of the blob sits
        // behind a record of unknown width, so the forward pass ends here.
        info.item_stop = Some(stop);
        info.failed_stage = Some("inventory");
        return;
    }
    let avatar = stage!(
        "avatar inventory",
        read_item_section(cursor, resolver, &mut info.item_trace, unknown_body)
    );
    info.avatar_inventory_size = Some(avatar.size);
    info.avatar_items = Some(avatar.items);
    if let Some(stop) = avatar.stopped_at {
        info.item_stop = Some(stop);
        info.failed_stage = Some("avatar inventory");
        return;
    }

    let mastery_skills = stage!("masteries", MasterySkillSection::read_from(cursor));
    info.masteries = Some(mastery_skills.masteries);
    info.skills = Some(mastery_skills.skills);
    info.mastery_skill_unknown = Some([mastery_skills.unk_begin, mastery_skills.unk_mid]);

    let quests = stage!("quests", QuestSection::read_from(cursor));
    info.completed_quests = Some(quests.completed);
    info.active_quests = Some(stage!(
        "active quests",
        read_active_quests(cursor, quests.active_count)
    ));
    let collection = stage!("collection book", CollectionBook::read_from(cursor));
    stage!(
        "quest marks",
        nonzero_guard(u32::from(collection.quest_mark_count))
    );
    info.collection = Some(collection);

    let ref_id = info.stats.as_ref().map(|s| s.ref_id).unwrap_or(0);
    info.spawn = Some(stage!("spawn position", read_tail_spawn(cursor, ref_id)));
    info.movement = Some(stage!("movement", EntityMovement::read(cursor)));
    info.state = Some(stage!("state", EntityState::read_from(cursor)));
    info.name = Some(stage!("name", read_string(cursor)));
    info.job = Some(stage!("job", JobInfo::read_from(cursor)));
    info.extras = Some(stage!("extras", PlayerExtras::read_from(cursor)));
}

/// Read the `count` active-quest records that follow the completed-quest ids.
///
/// Idea: the record is four conditional blocks hung off the bits of
/// `quest_type`, which the derive cannot express, so it is read by hand like
/// the movement block.
/// The layout is the one
/// `silkroad-docs/docs/messages/3013_SERVER_CHARACTER_DATA.md:94-133` describes
/// (a reference repository outside this workspace, not a file here), verified
/// against the user's captures before it was written: 85 bodies, 765 records,
/// 935 objectives, and the block ends on the byte where the collection book
/// and the expected tail unique id begin in all 85. Measured field values:
/// `achievements` 16 and `auto_share_required` 0 in all 765 records,
/// `quest_type` 24 (595) or 88 (170), `state` 1/7/8, 1 or 3 objectives each,
/// `task_count` 1 throughout. The time block (bit 0x04) is in no captured
/// body.
fn read_active_quests<T: Read + ReadBytesExt>(
    reader: &mut T,
    count: u8,
) -> Result<Vec<ActiveQuest>, SerializationError> {
    let mut quests = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let ref_id = u32::read_from(reader)?;
        quests.push(ActiveQuest::read_body(reader, ref_id)?);
    }
    Ok(quests)
}

impl ActiveQuest {
    /// Read the record behind its id; the layout is [`read_active_quests`]'s.
    ///
    /// The original has one reader for the record, and so does this crate: the
    /// active-quest list of CHARACTER_DATA and the quest update `0x30D5`
    /// (`agent::quest`) both put an id in front and call this for the rest.
    pub(crate) fn read_body<T: Read + ReadBytesExt>(
        reader: &mut T,
        ref_id: u32,
    ) -> Result<Self, SerializationError> {
        let achievements = u8::read_from(reader)?;
        let auto_share_required = u8::read_from(reader)?;
        let quest_type = u8::read_from(reader)?;
        let time_remain = if quest_type & QUEST_HAS_TIME != 0 {
            Some(ServerTime::read_from(reader)?)
        } else {
            None
        };
        let state = if quest_type & QUEST_HAS_STATE != 0 {
            Some(u8::read_from(reader)?)
        } else {
            None
        };
        let mut objectives = Vec::new();
        if quest_type & QUEST_HAS_OBJECTIVES != 0 {
            let objective_count = u8::read_from(reader)?;
            objectives.reserve(objective_count as usize);
            for _ in 0..objective_count {
                let id = u8::read_from(reader)?;
                let state = u8::read_from(reader)?;
                let name = read_string(reader)?;
                let task_count = u8::read_from(reader)?;
                let counted = task_count != NO_COUNTERS;
                let mut tasks = Vec::new();
                if counted {
                    tasks.reserve(task_count as usize);
                    for _ in 0..task_count {
                        tasks.push(u32::read_from(reader)?);
                    }
                }
                objectives.push(QuestObjective {
                    id,
                    state,
                    name,
                    counted,
                    tasks,
                });
            }
        }
        let mut target_npcs = Vec::new();
        if quest_type & QUEST_HAS_NPCS != 0 {
            let npc_count = u8::read_from(reader)?;
            target_npcs.reserve(npc_count as usize);
            for _ in 0..npc_count {
                target_npcs.push(u32::read_from(reader)?);
            }
        }
        Ok(ActiveQuest {
            ref_id,
            achievements,
            auto_share_required,
            quest_type,
            time_remain,
            state,
            objectives,
            target_npcs,
        })
    }
}

/// A guard stage for counts whose record shape is unknown: fine while zero.
fn nonzero_guard(count: u32) -> Result<(), SerializationError> {
    if count == 0 {
        Ok(())
    } else {
        Err(SerializationError::UnknownVariation(
            count as usize,
            "unverified record count",
        ))
    }
}

/// An inventory section: `size:u8, count:u8`, then `count` items. Used for
/// both the main and the avatar inventory (same wire shape). Every record
/// started is logged into `trace` (header first, end offset patched after the
/// body) so a mid-section drift can be pinned from a live run's log.
fn read_item_section(
    cursor: &mut Cursor<&[u8]>,
    resolver: &impl ItemClassResolver,
    trace: &mut Vec<ItemReadTrace>,
    unknown_body: Option<UnknownBody>,
) -> Result<ItemSection, SerializationError> {
    let size = u8::read_from(cursor)?;
    let count = u8::read_from(cursor)?;
    if count > size {
        // More items than slots: we lost the layout.
        return Err(SerializationError::UnknownVariation(
            count as usize,
            "inventory count",
        ));
    }
    let mut section = ItemSection {
        size,
        items: Vec::with_capacity(count as usize),
        stopped_at: None,
    };
    for index in 0..count {
        let start_offset = cursor.position() as usize;
        let slot = u8::read_from(cursor)?;
        let rent = RentInfo::read_from(cursor)?;
        let ref_id = u32::read_from(cursor)?;
        let class = resolver.item_class(ref_id);
        trace.push(ItemReadTrace {
            start_offset,
            end_offset: cursor.position() as usize,
            slot,
            rent_type: rent.rent_type,
            ref_id,
            class,
        });
        // A resync attempt supplies the width of the one record whose class
        // could not be resolved; everything else routes normally.
        let resync =
            unknown_body.filter(|ub| ub.offset == start_offset && class == ItemClass::Unknown);
        let data = match resync {
            Some(ub) => {
                let mut skipped = vec![0u8; ub.body_len];
                cursor.read_exact(&mut skipped)?;
                Ok(ItemTypeData::Unknown)
            }
            None => ItemTypeData::read_body(cursor, class, ref_id),
        };
        let data = match data {
            Ok(data) => data,
            // A record whose *width* we cannot derive (unknown item class) is a
            // short read, not a corrupt stream: keep the items already decoded
            // and mark where we stopped. Running out of bytes (`IoError`) is a
            // long read and still fails the section.
            Err(err @ SerializationError::IoError(_)) => return Err(err),
            Err(_) => {
                section.stopped_at = Some(ItemSectionStop {
                    index,
                    offset: start_offset,
                    ref_id,
                });
                return Ok(section);
            }
        };
        if let Some(entry) = trace.last_mut() {
            entry.end_offset = cursor.position() as usize;
        }
        section.items.push(InventoryItem {
            slot,
            rent,
            ref_id,
            data,
        });
    }
    Ok(section)
}

/// Public entry to the item-section parser for other packets that carry the
/// same `size:u8, count:u8, items…` shape (the storage list 0x3049). Discards
/// the per-record trace the character-data parser keeps, but not the stop:
/// a caller that drops [`ItemSection::stopped_at`] cannot tell a complete list
/// from one cut short at an unresolvable ref, and would show the user a
/// silently short warehouse (#425/#455 is the same defect inside 0x3013).
pub fn parse_item_section(
    cursor: &mut Cursor<&[u8]>,
    resolver: &impl ItemClassResolver,
) -> Result<ItemSection, SerializationError> {
    let mut trace = Vec::new();
    read_item_section(cursor, resolver, &mut trace, None)
}

/// The tail's `unique_id + position`; the position must be plausible, which is
/// what validates that the variable middle was parsed with the right widths.
fn read_tail_spawn(
    cursor: &mut Cursor<&[u8]>,
    ref_id: u32,
) -> Result<ParsedCharacterData, SerializationError> {
    let unique_id = u32::read_from(cursor)?;
    let pos = SpawnPosition::read_from(cursor)?;
    if !plausible(pos.region, pos.x, pos.y, pos.z) {
        return Err(SerializationError::UnknownVariation(
            pos.region as usize,
            "implausible spawn position",
        ));
    }
    Ok(ParsedCharacterData {
        unique_id,
        ref_id,
        region: pos.region,
        x: pos.x,
        y: pos.y,
        z: pos.z,
        heading: pos.heading,
    })
}

/// A section [`write_character_info`] cannot write: absent, or not what the
/// reader reads (an item whose data does not fit its class, a record whose
/// width the reader only recovered). Named like the reader's stage, so a read
/// and a write failure say the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissingSection(pub &'static str);

impl std::fmt::Display for MissingSection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "character record without a writable {} section", self.0)
    }
}

impl std::error::Error for MissingSection {}

/// The CHARACTER_DATA body for `info`: [`parse_character_info`] run backwards.
///
/// Idea: one model for both directions. Each section is written from the
/// field the forward pass fills, in the same order, so a body the reader
/// parsed fully comes back byte for byte. Nothing is defaulted: a section the
/// reader did not fill is an error. An item body depends on the item's class
/// exactly as in the reader, so the writer takes the same resolver. The
/// diagnostic fields are not part of the record.
pub fn write_character_info(
    info: &ParsedCharacterInfo,
    resolver: &impl ItemClassResolver,
) -> Result<Bytes, MissingSection> {
    fn need<'a, T>(field: &'a Option<T>, stage: &'static str) -> Result<&'a T, MissingSection> {
        field.as_ref().ok_or(MissingSection(stage))
    }
    let mut buf = BytesMut::new();
    need(&info.stats, "stats")?.serialize_to(&mut buf);
    for (stage, size, items) in [
        ("inventory", &info.inventory_size, &info.inventory),
        (
            "avatar inventory",
            &info.avatar_inventory_size,
            &info.avatar_items,
        ),
    ] {
        let items = need(items, stage)?;
        write_item_section(&mut buf, *need(size, stage)?, items, resolver)
            .ok_or(MissingSection(stage))?;
    }
    let [unk_begin, unk_mid] = *need(&info.mastery_skill_unknown, "masteries")?;
    MasterySkillSection {
        unk_begin,
        masteries: need(&info.masteries, "masteries")?.clone(),
        unk_mid,
        skills: need(&info.skills, "masteries")?.clone(),
    }
    .serialize_to(&mut buf);
    let completed = need(&info.completed_quests, "quests")?;
    let active = need(&info.active_quests, "active quests")?;
    QuestSection {
        completed_count: u16::try_from(completed.len()).expect("the record counts quests in a u16"),
        completed: completed.clone(),
        active_count: count(active.len()),
    }
    .serialize_to(&mut buf);
    for quest in active {
        quest
            .write_to(&mut buf)
            .ok_or(MissingSection("active quests"))?;
    }
    need(&info.collection, "collection book")?.serialize_to(&mut buf);
    let spawn = need(&info.spawn, "spawn position")?;
    buf.put_u32_le(spawn.unique_id);
    SpawnPosition {
        region: spawn.region,
        x: spawn.x,
        y: spawn.y,
        z: spawn.z,
        heading: spawn.heading,
    }
    .serialize_to(&mut buf);
    need(&info.movement, "movement")?
        .write(&mut buf)
        .ok_or(MissingSection("movement"))?;
    need(&info.state, "state")?.serialize_to(&mut buf);
    write_string(&mut buf, need(&info.name, "name")?);
    need(&info.job, "job")?.serialize_to(&mut buf);
    need(&info.extras, "extras")?.serialize_to(&mut buf);
    Ok(buf.freeze())
}

/// An item section as [`parse_item_section`] reads it: the slot capacity, the
/// count, then each item's slot, rent, ref id and the body its class selects.
/// The record has two (inventory and avatar), the storage push one (0x3049).
/// `None` when an item's data does not fit its class.
pub fn write_item_section(
    buf: &mut BytesMut,
    size: u8,
    items: &[InventoryItem],
    resolver: &impl ItemClassResolver,
) -> Option<()> {
    buf.put_u8(size);
    buf.put_u8(count(items.len()));
    items
        .iter()
        .try_for_each(|item| item.write_with(buf, resolver))
}

/// A list length as the record's one-byte count.
fn count(len: usize) -> u8 {
    u8::try_from(len).expect("the record counts this list in one byte")
}

fn write_string(buf: &mut BytesMut, s: &str) {
    buf.put_u16_le(u16::try_from(s.len()).expect("the record prefixes strings with a u16"));
    buf.put_slice(s.as_bytes());
}

impl ItemTypeData {
    /// The body as [`Self::read_body`] reads it for `class`; `None` when the
    /// data is not what that class reads.
    fn write_body(&self, buf: &mut BytesMut, class: ItemClass) -> Option<()> {
        match (class, self) {
            (ItemClass::Equipment, ItemTypeData::Equipment(data)) => data.serialize_to(buf),
            (
                ItemClass::Container { tid3: 1, tid4 },
                ItemTypeData::CosPet {
                    state,
                    cos_ref_id,
                    name,
                    rent_seconds,
                    extras,
                },
            ) => {
                let summoned = *state != COS_STATE_NEVER_SUMMONED;
                let consistent = summoned == cos_ref_id.is_some()
                    && summoned == name.is_some()
                    && summoned == extras.is_some()
                    && (summoned && tid4 == 2) == rent_seconds.is_some();
                if !consistent {
                    return None;
                }
                buf.put_u8(*state);
                cos_ref_id.inspect(|id| buf.put_u32_le(*id));
                if let Some(name) = name {
                    write_string(buf, name);
                }
                rent_seconds.inspect(|seconds| buf.put_u32_le(*seconds));
                if let Some(extras) = extras {
                    buf.put_u8(count(extras.len()));
                    extras.iter().try_for_each(|extra| extra.write_to(buf))?;
                }
            }
            (
                ItemClass::Container { tid3: 2, .. },
                ItemTypeData::TransformScroll { mask_ref_id },
            ) => buf.put_u32_le(*mask_ref_id),
            (ItemClass::Container { tid3: 3, .. }, ItemTypeData::MagicCube { elixir_count }) => {
                buf.put_u32_le(*elixir_count)
            }
            // The other containers carry no body at all.
            (ItemClass::Container { tid3, .. }, ItemTypeData::Unknown)
                if !(1..=3).contains(&tid3) => {}
            (
                ItemClass::Expendable { tid3: 8, .. },
                ItemTypeData::TradeGood { stack_count, buyer },
            ) => {
                buf.put_u16_le(*stack_count);
                write_string(buf, buyer);
            }
            (
                ItemClass::Expendable { tid3, tid4 },
                ItemTypeData::Expendable {
                    stack_count,
                    assimilation_prob,
                    mag_params,
                },
            ) => {
                let assimilates = tid3 == 11 && (tid4 == 1 || tid4 == 2);
                if tid3 == 8
                    || assimilates != assimilation_prob.is_some()
                    || (tid3 != 14 && !mag_params.is_empty())
                {
                    return None;
                }
                buf.put_u16_le(*stack_count);
                assimilation_prob.inspect(|prob| buf.put_u8(*prob));
                if tid3 == 14 {
                    buf.put_u8(count(mag_params.len()));
                    mag_params.iter().for_each(|param| param.serialize_to(buf));
                }
            }
            _ => return None,
        }
        Some(())
    }
}

impl ActiveQuest {
    /// The record as `read_active_quests` reads it, id first.
    fn write_to(&self, buf: &mut BytesMut) -> Option<()> {
        buf.put_u32_le(self.ref_id);
        self.write_body(buf)
    }

    /// The record behind its id, as [`Self::read_body`] reads it; `None`, with
    /// nothing written, when a block does not match its bit in `quest_type` or
    /// an objective's counters do not match its `counted`.
    pub(crate) fn write_body(&self, buf: &mut BytesMut) -> Option<()> {
        let has = |bit: u8| self.quest_type & bit != 0;
        let consistent = has(QUEST_HAS_TIME) == self.time_remain.is_some()
            && has(QUEST_HAS_STATE) == self.state.is_some()
            && (has(QUEST_HAS_OBJECTIVES) || self.objectives.is_empty())
            && (has(QUEST_HAS_NPCS) || self.target_npcs.is_empty())
            && self.objectives.iter().all(|objective| {
                if objective.counted {
                    objective.tasks.len() < usize::from(NO_COUNTERS)
                } else {
                    objective.tasks.is_empty()
                }
            });
        if !consistent {
            return None;
        }
        buf.put_u8(self.achievements);
        buf.put_u8(self.auto_share_required);
        buf.put_u8(self.quest_type);
        self.time_remain.inspect(|time| time.serialize_to(buf));
        self.state.inspect(|state| buf.put_u8(*state));
        if has(QUEST_HAS_OBJECTIVES) {
            buf.put_u8(count(self.objectives.len()));
            for objective in &self.objectives {
                buf.put_u8(objective.id);
                buf.put_u8(objective.state);
                write_string(buf, &objective.name);
                if objective.counted {
                    buf.put_u8(count(objective.tasks.len()));
                    objective
                        .tasks
                        .iter()
                        .for_each(|task| buf.put_u32_le(*task));
                } else {
                    buf.put_u8(NO_COUNTERS);
                }
            }
        }
        if has(QUEST_HAS_NPCS) {
            buf.put_u8(count(self.target_npcs.len()));
            self.target_npcs.iter().for_each(|npc| buf.put_u32_le(*npc));
        }
        Some(())
    }
}

impl EntityMovement {
    /// The block as [`Self::read`] reads it; `None` when a field the flags
    /// call for is missing.
    pub fn write(&self, buf: &mut BytesMut) -> Option<()> {
        buf.put_u8(u8::from(self.has_destination));
        buf.put_u8(self.move_type);
        if self.has_destination {
            let region = self.dest_region?;
            buf.put_u16_le(region);
            for coord in [self.dest_x?, self.dest_y?, self.dest_z?] {
                if is_dungeon(region) {
                    buf.put_i32_le(coord);
                } else {
                    buf.put_u16_le(coord as u16);
                }
            }
        } else {
            buf.put_u8(self.source?);
            buf.put_u16_le(self.angle?);
        }
        Some(())
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::agent::quest::{QuestJournalUpdate, QUEST_UPDATE_ADD};
    use std::collections::HashMap;

    /// Rent type 3 carries both bit blocks, period first:
    /// `can_delete u16, begin u32, end u32, can_recharge u16, u32`.
    #[test]
    fn rent_type_3_reads_the_period_before_the_recharge_block() {
        use bytes::Bytes;
        let mut wire = 3u32.to_le_bytes().to_vec();
        wire.extend(1u16.to_le_bytes());
        wire.extend(0x1111_1111u32.to_le_bytes());
        wire.extend(0x2222_2222u32.to_le_bytes());
        wire.extend(1u16.to_le_bytes());
        wire.extend(0x3333_3333u32.to_le_bytes());

        let rent = RentInfo::try_from(Bytes::from(wire.clone())).unwrap();
        assert_eq!(rent.period_begin, Some(0x1111_1111));
        assert_eq!(rent.period_end, Some(0x2222_2222));
        assert_eq!(rent.can_recharge, Some(1));
        assert_eq!(rent.meter_rate, Some(0x3333_3333));
        assert_eq!(Bytes::from(rent), Bytes::from(wire));
    }

    /// Captured 0x7158 bodies, one per kind, all spoken by the original
    /// client: the `00 07` every one of the 81 kind-0 frames carries, a kind-1
    /// quickslot echo from the 2026-10-28 session, and the single kind-2 frame
    /// from 2026-09-29. Re-encoding has to reproduce each byte for byte.
    #[test]
    fn captured_client_settings_round_trip() {
        use bytes::Bytes;
        let cases: [(&[u8], ClientSettingsSave); 3] = [
            (b"\x00\x07", ClientSettingsSave::Reset { mark: 7 }),
            (
                b"\x01\x02\x4a\xf0\x03\x00\x64",
                ClientSettingsSave::Hotkey {
                    slot: 2,
                    content_kind: 0x4a,
                    data: 0x6400_03f0,
                },
            ),
            (
                b"\x02\x11\xb2\x4a\x01\x4a\x00\x05",
                ClientSettingsSave::AutoPotion {
                    hp: 0xb211,
                    mp: 0x014a,
                    universal: 0x004a,
                    delay: 5,
                },
            ),
        ];
        for (wire, want) in cases {
            let body = Bytes::copy_from_slice(wire);
            let decoded: ClientSettingsSave = body.clone().try_into().unwrap();
            assert_eq!(decoded, want);
            assert_eq!(Bytes::from(decoded), body);
        }
    }

    /// The record's 4-byte head is the packed wall clock, not a counter: the
    /// sample `0xBC82765A` reads as 2026-09-29 04:08:47 through the same bit
    /// layout `ServerTime` (0x34BE) uses. A plain `u32` would have hidden that.
    #[test]
    fn the_stats_head_is_the_packed_server_clock() {
        let mut b: Vec<u8> = Vec::new();
        b.extend_from_slice(&0xBC82765Au32.to_le_bytes());
        b.extend_from_slice(&1919u32.to_le_bytes()); // ref id
        b.resize(64, 0); // the rest of the fixed block
        let mut cursor = Cursor::new(b.as_slice());
        let stats = CharacterStats::read_from(&mut cursor).unwrap();
        assert_eq!(
            (
                stats.server_time.year(),
                stats.server_time.month(),
                stats.server_time.day(),
                stats.server_time.hour(),
                stats.server_time.minute(),
                stats.server_time.second()
            ),
            (2026, 9, 29, 4, 8, 47)
        );
        assert_eq!(stats.ref_id, 1919);
    }

    #[test]
    fn movement_dest_coords_are_short_in_overworld() {
        // has_dest, move_type, dest_region 0x60A8, then x/y/z as u16.
        let mut b: Vec<u8> = vec![1, 0];
        b.extend_from_slice(&0x60A8u16.to_le_bytes());
        for v in [100u16, 50, 200] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.push(0xEE); // sentinel: must not be consumed
        let mut cursor = Cursor::new(b.as_slice());
        let m = EntityMovement::read(&mut cursor).unwrap();
        assert_eq!(m.dest_region, Some(0x60A8));
        assert_eq!(
            (m.dest_x, m.dest_y, m.dest_z),
            (Some(100), Some(50), Some(200))
        );
        assert_eq!(cursor.position() as usize, b.len() - 1);
    }

    #[test]
    fn movement_dest_coords_are_int_in_dungeon() {
        // The destination region selects the width (bit 15 set → i32), and
        // dungeon-local destinations are large and can be negative
        // (GATE_JINSI_02x01_03 = -10468, 0, 5596 in teleportdata).
        let mut b: Vec<u8> = vec![1, 0];
        b.extend_from_slice(&0x8007u16.to_le_bytes());
        for v in [-10468i32, 0, 5596] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.push(0xEE);
        let mut cursor = Cursor::new(b.as_slice());
        let m = EntityMovement::read(&mut cursor).unwrap();
        assert_eq!(
            (m.dest_x, m.dest_y, m.dest_z),
            (Some(-10468), Some(0), Some(5596))
        );
        assert_eq!(cursor.position() as usize, b.len() - 1);
    }

    /// A destination region of 0 is a region like any other: three u16
    /// coordinates follow it.
    #[test]
    fn a_destination_region_of_0_still_carries_three_coordinates() {
        let mut b: Vec<u8> = vec![1, 0];
        b.extend_from_slice(&0u16.to_le_bytes());
        b.extend_from_slice(&[1, 0, 2, 0, 3, 0]);
        b.push(0xEE);
        let mut cursor = Cursor::new(b.as_slice());
        let m = EntityMovement::read(&mut cursor).unwrap();
        assert_eq!(m.dest_region, Some(0));
        assert_eq!((m.dest_x, m.dest_y, m.dest_z), (Some(1), Some(2), Some(3)));
        assert_eq!(cursor.position() as usize, b.len() - 1);
    }

    #[test]
    fn movement_standing_turn() {
        let b: Vec<u8> = vec![0, 1, 1, 0xEC, 0x2F];
        let mut cursor = Cursor::new(b.as_slice());
        let m = EntityMovement::read(&mut cursor).unwrap();
        assert!(!m.has_destination);
        assert_eq!(m.source, Some(1));
        assert_eq!(m.angle, Some(0x2FEC));
    }

    /// Build a body: some prefix, the unique id, then the position block. The
    /// filler is `0xFF` (whose f32 reads are inf/NaN) so it never forms a
    /// coincidental plausible position — keeping the hint-less scan unambiguous.
    fn body(unique_id: u32, region: u16, x: f32, y: f32, z: f32, heading: u16) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&0u32.to_le_bytes()); // server time
        b.extend_from_slice(&1919u32.to_le_bytes()); // ref id
        b.extend_from_slice(&[0xFF; 20]); // arbitrary variable-length middle
        b.extend_from_slice(&unique_id.to_le_bytes());
        b.extend_from_slice(&region.to_le_bytes());
        b.extend_from_slice(&x.to_le_bytes());
        b.extend_from_slice(&y.to_le_bytes());
        b.extend_from_slice(&z.to_le_bytes());
        b.extend_from_slice(&heading.to_le_bytes());
        b.extend_from_slice(&[0xFF; 30]); // trailing name/guild/etc.
        b
    }

    #[test]
    fn anchors_on_unique_id_and_reads_position() {
        // Values from the real vSRO 1.88 capture (a Jangan spawn).
        let parsed = parse_character_data(
            &body(352808, 0x60A8, 1058.0, -7.68, 1426.0, 12268),
            Some(352808),
        )
        .expect("should parse");
        assert_eq!(parsed.unique_id, 352808);
        assert_eq!(parsed.ref_id, 1919);
        assert_eq!(parsed.region, 0x60A8);
        assert_eq!(parsed.x, 1058.0);
        assert_eq!(parsed.y, -7.68);
        assert_eq!(parsed.z, 1426.0);
        assert_eq!(parsed.heading, 12268);
    }

    /// Where one comes into the cave of Dunhuang, and a place far out on the middle
    /// line of a tomb. On the land no place is like these. There is no dungeon 0,
    /// and next to nothing is no place.
    #[test]
    fn finds_who_is_in_a_dungeon() {
        let found = |region, x, z| {
            let raw = body(352808, region, x, 0.0, z, 0);
            let parsed = parse_character_data(&raw, Some(352808));
            parsed.map(|parsed| (parsed.region, parsed.x, parsed.z))
        };
        for (region, x, z) in [(0x8001, 1011.0, -862.0), (0x8004, 0.25, 20406.0)] {
            assert_eq!(found(region, x, z), Some((region, x, z)));
            assert_eq!(found(0x60A8, x, z), None);
        }
        assert_eq!(found(0x8000, 1011.0, -862.0), None);
        assert_eq!(found(0x8001, 1e-30, -862.0), None);
    }

    #[test]
    fn reads_unique_id_from_blob_without_hint() {
        // No `CelestialPosition` id available: an unambiguous body lets the scan
        // recover both the unique id and the position straight from the blob.
        let parsed = parse_character_data(&body(352808, 0x60A8, 800.0, -10.0, 700.0, 100), None)
            .expect("should parse");
        assert_eq!(parsed.unique_id, 352808);
        assert_eq!(parsed.region, 0x60A8);
        assert_eq!(parsed.x, 800.0);
        assert_eq!(parsed.z, 700.0);
    }

    #[test]
    fn hintless_scan_rejects_ambiguous_body() {
        // Two plausible positions and no id to disambiguate: the scan must bail
        // (the caller falls back to the id from `CelestialPosition`). With the
        // id given, the matching one is still found.
        let mut b = Vec::new();
        b.extend_from_slice(&0u32.to_le_bytes()); // server time
        b.extend_from_slice(&1919u32.to_le_bytes()); // ref id
        b.extend_from_slice(&111u32.to_le_bytes()); // id A
        b.extend_from_slice(&0x60A8u16.to_le_bytes());
        b.extend_from_slice(&800.0f32.to_le_bytes());
        b.extend_from_slice(&(-10.0f32).to_le_bytes());
        b.extend_from_slice(&700.0f32.to_le_bytes());
        b.extend_from_slice(&100u16.to_le_bytes());
        b.extend_from_slice(&222u32.to_le_bytes()); // id B
        b.extend_from_slice(&0x60A8u16.to_le_bytes());
        b.extend_from_slice(&900.0f32.to_le_bytes());
        b.extend_from_slice(&(-10.0f32).to_le_bytes());
        b.extend_from_slice(&600.0f32.to_le_bytes());
        b.extend_from_slice(&100u16.to_le_bytes());

        assert!(parse_character_data(&b, None).is_none());
        let parsed = parse_character_data(&b, Some(222)).expect("id B resolves");
        assert_eq!(parsed.unique_id, 222);
        assert_eq!(parsed.x, 900.0);
    }

    /// A player at the very edge of a region (z 0.16, as captured south of
    /// Jangan) is still found under its id.
    #[test]
    fn a_place_at_the_regions_edge_is_taken() {
        let b = body(352808, 0x61A8, 514.37, 0.0, 0.1627, 0);
        let parsed = parse_character_data(&b, Some(352808)).expect("the edge is a place");
        assert_eq!((parsed.region, parsed.z), (0x61A8, 0.1627));
    }

    /// Below a hundredth a coordinate is a stray float, not a place: the scan
    /// does not take it, with the id or without.
    #[test]
    fn a_near_zero_float_is_no_place() {
        for z in [0.005, 1e-30, f32::MIN_POSITIVE / 2.0] {
            let b = body(352808, 0x61A8, 514.37, 0.0, z, 0);
            assert!(parse_character_data(&b, Some(352808)).is_none(), "{z}");
            assert!(parse_character_data(&b, None).is_none(), "{z}");
        }
    }

    #[test]
    fn none_when_id_absent() {
        let b = body(352808, 0x60A8, 1058.0, -7.68, 1426.0, 12268);
        assert!(parse_character_data(&b, Some(999999)).is_none());
    }

    #[test]
    fn skips_coincidental_match_with_implausible_position() {
        // A stray copy of the id followed by garbage (region 0), then the real
        // id + position. The plausibility check must skip the decoy.
        let mut b = Vec::new();
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&1919u32.to_le_bytes());
        b.extend_from_slice(&352808u32.to_le_bytes()); // decoy
        b.extend_from_slice(&[0u8; 16]); // region 0 -> implausible
        b.extend_from_slice(&352808u32.to_le_bytes()); // real
        b.extend_from_slice(&0x60A8u16.to_le_bytes());
        b.extend_from_slice(&1058.0f32.to_le_bytes());
        b.extend_from_slice(&(-7.68f32).to_le_bytes());
        b.extend_from_slice(&1426.0f32.to_le_bytes());
        b.extend_from_slice(&12268u16.to_le_bytes());
        let parsed = parse_character_data(&b, Some(352808)).expect("should skip decoy");
        assert_eq!(parsed.region, 0x60A8);
        assert_eq!(parsed.z, 1426.0);
    }

    // --- forward parser -----------------------------------------------------

    /// Item classes by ref id; unknown ids resolve to `Unknown`.
    struct MockResolver {
        classes: HashMap<u32, ItemClass>,
    }

    impl ItemClassResolver for MockResolver {
        fn item_class(&self, ref_id: u32) -> ItemClass {
            self.classes
                .get(&ref_id)
                .copied()
                .unwrap_or(ItemClass::Unknown)
        }
    }

    /// A byte builder mirroring the server's little-endian writes.
    #[derive(Default)]
    struct Body(Vec<u8>);
    impl Body {
        fn u8(mut self, v: u8) -> Self {
            self.0.push(v);
            self
        }
        fn u16(mut self, v: u16) -> Self {
            self.0.extend_from_slice(&v.to_le_bytes());
            self
        }
        fn u32(mut self, v: u32) -> Self {
            self.0.extend_from_slice(&v.to_le_bytes());
            self
        }
        fn u64(mut self, v: u64) -> Self {
            self.0.extend_from_slice(&v.to_le_bytes());
            self
        }
        fn f32(mut self, v: f32) -> Self {
            self.0.extend_from_slice(&v.to_le_bytes());
            self
        }
        fn string(mut self, s: &str) -> Self {
            self.0.extend_from_slice(&(s.len() as u16).to_le_bytes());
            self.0.extend_from_slice(s.as_bytes());
            self
        }
        fn raw(mut self, bytes: &[u8]) -> Self {
            self.0.extend_from_slice(bytes);
            self
        }
    }

    const UNIQUE_ID: u32 = 352808;
    const REF_ID: u32 = 1907;
    const SWORD: u32 = 3632; // equipment
    const PILLS: u32 = 5; // expendable
    const MP_POTION: u32 = 24457; // expendable, TID4 = 2 like all MP potions
    const GACHA_CARD: u32 = 30000; // expendable, TID3 = 14: carries mag params
                                   // Real refs from the user's v1.188 itemdata: ITEM_COS_P_RABBIT_SCROLL is
                                   // TID 3/2/1/2 (rentable pick pet — the only COS arm with a rent field),
                                   // ITEM_COS_P_FLUTE is 3/2/1/1 (growth pet, no rent field).
    const PET_SCROLL_RENTABLE: u32 = 10365;
    const PET_SCROLL_GROWTH: u32 = 7488;
    /// A ref no resolver routes, standing in for the rows the server's item
    /// table has and the client's itemdata does not (live: 46551, 23273).
    const UNROUTABLE: u32 = 999_999;

    fn resolver() -> MockResolver {
        MockResolver {
            classes: [
                (SWORD, ItemClass::Equipment),
                (PILLS, ItemClass::Expendable { tid3: 1, tid4: 1 }),
                (MP_POTION, ItemClass::Expendable { tid3: 1, tid4: 2 }),
                (GACHA_CARD, ItemClass::Expendable { tid3: 14, tid4: 2 }),
                (
                    PET_SCROLL_RENTABLE,
                    ItemClass::Container { tid3: 1, tid4: 2 },
                ),
                (PET_SCROLL_GROWTH, ItemClass::Container { tid3: 1, tid4: 1 }),
            ]
            .into_iter()
            .collect(),
        }
    }

    /// The stat block go-sro writes: server time + `WriteCharDataToPacket`.
    fn stats_block(b: Body) -> Body {
        b.u32(12345) // server time
            .u32(REF_ID)
            .u8(0) // scale
            .u8(7) // level
            .u8(9) // max level
            .u64(5000) // exp
            .u32(300) // skill exp
            .u64(1_000_000_000) // gold
            .u32(100_000) // skill points
            .u16(15) // stat points
            .u8(0) // berserk points
            .u32(0) // unknown
            .u32(720) // hp
            .u32(410) // mp
            .u8(1) // auto invest exp
            .u8(0) // daily pk
            .u16(0) // total pk
            .u32(0) // pk penalty
            .u8(0) // berserk level
            .u8(0) // free pvp
    }

    /// A full go-sro-shaped body: stats, 2 inventory items (1 equipment with a
    /// mag param + socket, 1 expendable), empty avatar inventory, 2 masteries,
    /// 1 skill, 1 completed quest, empty collection book, then the tail.
    fn full_body() -> Vec<u8> {
        full_body_with_autopotion(0, 0, 0, 0)
    }

    /// `full_body()` with the four 0x3013 auto-potion tail fields set. The
    /// in-tree 38-byte tail capture carries zeros there (see
    /// `real_0x3013_extras_tail_carries_the_autopotion_settings`), so the only
    /// way to prove the fields are read at the right offsets — and not just
    /// zero-by-accident — is to vary them.
    fn full_body_with_autopotion(hp: u16, mp: u16, universal: u16, delay: u8) -> Vec<u8> {
        // inventory: size 45, 2 items
        let inventory =
            expendable_record(equipment_record(stats_block(Body::default()).u8(45).u8(2)));
        body_after_inventory(inventory, hp, mp, universal, delay).0
    }

    /// The equipment record: slot 6, no rent, one mag param, one socket.
    fn equipment_record(b: Body) -> Body {
        b
            // item 1: equipment in slot 6, no rent
            .u8(6)
            .u32(0)
            .u32(SWORD)
            .u8(3) // opt level
            .u64(0xABCD) // variance
            .u32(10) // durability
            .u8(1) // 1 mag param
            .u32(1701)
            .u32(42)
            .u8(1) // binding tag: socket
            .u8(1) // 1 socket
            .u8(0)
            .u32(9001)
            .u32(7)
            .u8(2) // binding tag: advanced elixir
            .u8(0) // none
    }

    /// The expendable record: a stack of 50 in slot 13, no rent.
    fn expendable_record(b: Body) -> Body {
        expendable_record_at(b, 13, 50)
    }

    /// An expendable record in `slot` carrying `stack`, no rent — 11 bytes.
    fn expendable_record_at(b: Body, slot: u8, stack: u16) -> Body {
        b.u8(slot).u32(0).u32(PILLS).u16(stack)
    }

    /// Everything behind the inventory section, with the four auto-potion tail
    /// fields as given and one completed, no active quest.
    fn body_after_inventory(b: Body, hp: u16, mp: u16, universal: u16, delay: u8) -> Body {
        body_after_inventory_with_quests(b, hp, mp, universal, delay, |q| q.u16(1).u32(1).u8(0))
    }

    /// `body_after_inventory` with the quest block — completed count, completed
    /// ids, active count, active records — written by `quests`.
    fn body_after_inventory_with_quests(
        b: Body,
        hp: u16,
        mp: u16,
        universal: u16,
        delay: u8,
        quests: impl FnOnce(Body) -> Body,
    ) -> Body {
        let b = b
            // avatar inventory: size 5, empty
            .u8(5)
            .u8(0)
            // masteries: begin byte, 2 entries, terminator, unknown byte
            .u8(0)
            .u8(1)
            .u32(0x101)
            .u8(4)
            .u8(1)
            .u32(0x102)
            .u8(0)
            .u8(2)
            .u8(0)
            // skills: 1 entry, terminator
            .u8(1)
            .u32(70)
            .u8(1)
            .u8(2);
        quests(b)
            // quest marks: none; collection book: 0 started themes
            .u8(0)
            .u32(0)
            // tail: unique id + position
            .u32(UNIQUE_ID)
            .u16(0x60A8)
            .f32(1058.0)
            .f32(-7.68)
            .f32(1426.0)
            .u16(12268)
            // movement: standing (has_dest=0, type, source, angle)
            .u8(0)
            .u8(1)
            .u8(0)
            .u16(12268)
            // state: life/unk/motion/body + walk/run/hwan + 0 buffs
            .u8(2)
            .u8(0)
            .u8(0)
            .u8(0)
            .f32(16.0)
            .f32(50.0)
            .f32(100.0)
            .u8(0)
            // name + job block
            .string("Hero")
            .string("") // job name
            .u8(0) // job type
            .u8(1) // job level
            .u32(0) // job exp
            .u32(0) // job contribution
            .u32(0) // job reward
            // extras
            .u8(0) // pvp state
            .u8(0) // transport flag
            .u8(0) // in combat
            .u8(0xFF) // pvp flag
            .u64(0) // guide flag
            .u32(77) // jid
            .u8(1) // gm
            .u8(0) // activation flag
            .u8(0) // hotkey count
            .u16(hp) // auto hp
            .u16(mp) // auto mp
            .u16(universal) // auto universal
            .u8(delay) // auto potion delay
            .u8(0) // blocked whisper count
            .u32(0x00010001)
            .u8(0)
    }

    /// `full_body()` with a third inventory record whose ref no resolver can
    /// route, sitting BETWEEN the two routable ones, carrying the `stack:u16`
    /// body go-sro writes for the starter-kit expendables no client itemdata
    /// lists (live 2026-08-11: ref 46551, slot 0x12).
    ///
    /// The neighbours are the point. A resync proves a width by replaying the
    /// whole forward pass, so width 2 only wins because every other width
    /// shifts the record behind the offender onto bytes whose ref id resolves
    /// to nothing — with the offender last there would be nothing left to
    /// derail, several widths would explain the blob, and the resync would
    /// (correctly) refuse to pick one.
    fn full_body_with_unroutable(stack: u16) -> Vec<u8> {
        let inventory = expendable_record(
            equipment_record(stats_block(Body::default()).u8(45).u8(3))
                // item 2: slot 18, no rent, unroutable ref, body = stack:u16
                .u8(18)
                .u32(0)
                .u32(UNROUTABLE)
                .u16(stack),
        );
        body_after_inventory(inventory, 0, 0, 0, 0).0
    }

    /// `full_body()` whose unroutable record carries a *complete, routable*
    /// item record as its body (slot `shadow_slot`, 11 bytes), followed by the
    /// real third record in slot 20.
    ///
    /// This is the live 46551 shape in miniature: two widths explain the whole
    /// blob — 11 reads the shadow as the offender's body, 0 reads it as the
    /// third record and the real third record as the avatar header — so the
    /// blob alone cannot separate them. With `shadow_slot` below the
    /// offender's 18 only one reading keeps the section in slot order; with it
    /// above, both do and the ambiguity is genuine.
    fn full_body_with_shadowed_unroutable(shadow_slot: u8) -> Vec<u8> {
        let inventory = expendable_record_at(
            expendable_record_at(
                equipment_record(stats_block(Body::default()).u8(45).u8(3))
                    // item 2: slot 18, no rent, unroutable ref
                    .u8(18)
                    .u32(0)
                    .u32(UNROUTABLE),
                shadow_slot,
                9,
            ),
            20,
            50,
        );
        body_after_inventory(inventory, 0, 0, 0, 0).0
    }

    #[test]
    fn forward_parses_full_go_sro_body() {
        let raw = full_body();
        let info = parse_character_info(&raw, Some(UNIQUE_ID), &resolver());

        assert_eq!(info.failed_stage, None);
        assert!(info.fully_parsed, "reader must consume the whole blob");
        assert_eq!(info.forward_parsed_to, raw.len());

        let stats = info.stats.expect("stats");
        assert_eq!(stats.ref_id, REF_ID);
        assert_eq!(stats.level, 7);
        assert_eq!(stats.exp, 5000);
        assert_eq!(stats.gold, 1_000_000_000);
        assert_eq!(stats.skill_points, 100_000);
        assert_eq!(stats.hp, 720);
        assert_eq!(stats.mp, 410);

        assert_eq!(info.inventory_size, Some(45));
        let inv = info.inventory.expect("inventory");
        assert_eq!(inv.len(), 2);
        assert_eq!(inv[0].slot, 6);
        assert_eq!(inv[0].ref_id, SWORD);
        assert_eq!(inv[0].rent.rent_type, 0);
        let ItemTypeData::Equipment(eq) = &inv[0].data else {
            panic!("sword must parse as equipment");
        };
        assert_eq!(eq.opt_level, 3);
        assert_eq!(eq.variance, 0xABCD);
        assert_eq!(eq.durability, 10);
        assert_eq!(
            eq.mag_params,
            vec![MagicParam {
                kind: 1701,
                value: 42
            }]
        );
        assert_eq!(eq.sockets.len(), 1);
        assert_eq!(eq.sockets[0].id, 9001);
        assert_eq!(eq.adv_elixirs.len(), 0);
        assert_eq!(inv[1].ref_id, PILLS);
        assert_eq!(
            inv[1].data,
            ItemTypeData::Expendable {
                stack_count: 50,
                assimilation_prob: None,
                mag_params: vec![],
            }
        );
        assert_eq!(info.avatar_items.as_deref(), Some(&[][..]));

        let masteries = info.masteries.expect("masteries");
        assert_eq!(masteries.len(), 2);
        assert_eq!(
            masteries[0],
            Mastery {
                id: 0x101,
                level: 4
            }
        );
        let skills = info.skills.expect("skills");
        assert_eq!(skills, vec![KnownSkill { id: 70, enabled: 1 }]);
        assert_eq!(info.completed_quests, Some(vec![1]));

        let spawn = info.spawn.expect("spawn");
        assert_eq!(spawn.unique_id, UNIQUE_ID);
        assert_eq!(spawn.region, 0x60A8);
        assert_eq!(spawn.x, 1058.0);

        let movement = info.movement.expect("movement");
        assert!(!movement.has_destination);
        assert_eq!(movement.angle, Some(12268));

        let state = info.state.expect("state");
        assert_eq!(state.walk_speed, 16.0);
        assert_eq!(state.run_speed, 50.0);
        assert_eq!(state.hwan_speed, 100.0);
        assert!(state.buffs.is_empty());

        assert_eq!(info.name.as_deref(), Some("Hero"));
        assert_eq!(info.job.expect("job").job_level, 1);
        let extras = info.extras.expect("extras");
        assert_eq!(extras.jid, 77);
        assert!(extras.gm);
        assert_eq!(extras.team, 0xFF);
        assert_eq!(extras.transport_id, None);
    }

    #[test]
    fn forward_parse_works_without_known_id() {
        // Before CelestialPosition arrives there is no expected id; a forward
        // parse whose tail position is plausible is trusted on its own.
        let raw = full_body();
        let info = parse_character_info(&raw, None, &resolver());
        assert!(info.fully_parsed);
        assert_eq!(info.spawn.expect("spawn").unique_id, UNIQUE_ID);
        assert_eq!(info.state.expect("state").run_speed, 50.0);
    }

    /// `resolver()` plus a route for the otherwise unroutable ref — the
    /// reference parse a resync result is compared against.
    fn resolver_routing_unroutable() -> MockResolver {
        let mut routed = resolver();
        routed
            .classes
            .insert(UNROUTABLE, ItemClass::Expendable { tid3: 1, tid4: 1 });
        routed
    }

    #[test]
    fn resync_proves_the_width_and_delivers_the_rest() {
        // #425: stopping on a record whose width we cannot derive threw away
        // every section behind it. The resync must instead *prove* the width
        // from the blob — only one width lets the rest parse to the last byte
        // with the expected id in the tail — and then deliver the whole packet.
        // The offender itself stays uninterpreted (`ItemTypeData::Unknown`):
        // its class is still unknown, only its width is now known. Reference:
        // the same bytes parsed with a resolver that routes the ref.
        let raw = full_body_with_unroutable(7);
        let info = parse_character_info(&raw, Some(UNIQUE_ID), &resolver());

        assert_eq!(info.failed_stage, None);
        assert!(info.fully_parsed);
        assert_eq!(info.item_stop, None);
        assert_eq!(
            info.recovered_body,
            Some(RecoveredItemBody {
                ref_id: UNROUTABLE,
                body_len: 2,
            })
        );

        let complete = parse_character_info(&raw, Some(UNIQUE_ID), &resolver_routing_unroutable());
        let reference = complete.inventory.expect("reference inventory");
        let items = info.inventory.expect("inventory");
        assert_eq!(items.len(), reference.len());
        for (got, want) in items.iter().zip(reference.iter()) {
            assert_eq!((got.slot, got.ref_id), (want.slot, want.ref_id));
            if got.ref_id == UNROUTABLE {
                // Width recovered, body deliberately not interpreted.
                assert_eq!(got.data, ItemTypeData::Unknown);
            } else {
                assert_eq!(got.data, want.data);
            }
        }
        // The offender is no longer the end of the packet: everything behind it
        // arrives too.
        assert_eq!(info.avatar_items, complete.avatar_items);
        assert_eq!(info.masteries, complete.masteries);
        assert_eq!(info.skills, complete.skills);
        assert_eq!(info.job, complete.job);
        assert_eq!(info.spawn, complete.spawn);
        assert_eq!(info.name, complete.name);
        assert_eq!(info.extras, complete.extras);
    }

    #[test]
    fn resync_declines_when_no_width_explains_the_blob() {
        // The resync is only allowed to cross a record when a width makes the
        // *whole* blob parse. Cut the last byte off and none can — so the parse
        // must fall back to today's behaviour: stop on the offender, keep the
        // records read before it, and salvage the tail via the anchor scan. It
        // must never pick a width just to get past.
        let mut raw = full_body_with_unroutable(7);
        raw.pop();
        let info = parse_character_info(&raw, Some(UNIQUE_ID), &resolver());

        assert_eq!(info.recovered_body, None);
        assert_eq!(info.failed_stage, Some("inventory"));
        let stop = info.item_stop.expect("stop recorded");
        assert_eq!(stop.ref_id, UNROUTABLE);
        assert_eq!(stop.index, 1, "the offender is the second record");
        let items = info.inventory.expect("inventory");
        assert_eq!(items.len(), 1, "the record before the offender survives");
        assert_eq!(items[0].ref_id, SWORD);
        let offender = info.item_trace.last().expect("offender traced");
        assert_eq!(offender.class, ItemClass::Unknown);
        assert_eq!(offender.slot, 18);
        let spawn = info.spawn.expect("anchor spawn");
        assert_eq!(spawn.unique_id, UNIQUE_ID);
        assert_eq!(spawn.region, 0x60A8);
    }

    #[test]
    fn resync_breaks_a_tie_on_the_slot_order() {
        // Two widths explain the whole blob here (11 and 0 — see the fixture),
        // and the blob-wide test cannot rank them: it is one equation, so it
        // pins one unknown and no more. Measured on the user's captures, that
        // is not academic — the live ref 46551 left *seven* widths standing
        // (2, 29, 35, 41, 47, 53, 59) and the resync gave up on all nine
        // bodies carrying it. The captured server writes its sections in
        // ascending slot order (7117 records, 188 sections, none unsorted), so
        // that order ranks the survivors: only width 11 keeps 6 < 18 < 20.
        let raw = full_body_with_shadowed_unroutable(5);
        let info = parse_character_info(&raw, Some(UNIQUE_ID), &resolver());

        assert!(info.fully_parsed);
        assert_eq!(
            info.recovered_body,
            Some(RecoveredItemBody {
                ref_id: UNROUTABLE,
                body_len: 11,
            })
        );
        let slots: Vec<u8> = info
            .inventory
            .expect("inventory")
            .iter()
            .map(|item| item.slot)
            .collect();
        assert_eq!(slots, vec![6, 18, 20]);
    }

    #[test]
    fn resync_declines_when_both_widths_keep_the_slot_order() {
        // Same two explanations, but the shadow record sits in slot 19 —
        // between the offender's 18 and the real 20 — so *both* readings are
        // ascending and the tie-break has nothing to rank. The resync must
        // then decline exactly as it does today rather than take the first
        // width that fits: the slot order ranks candidates, it does not
        // license a guess.
        let raw = full_body_with_shadowed_unroutable(19);
        let info = parse_character_info(&raw, Some(UNIQUE_ID), &resolver());

        assert_eq!(info.recovered_body, None);
        assert_eq!(info.failed_stage, Some("inventory"));
        let stop = info.item_stop.expect("stop recorded");
        assert_eq!(stop.ref_id, UNROUTABLE);
        assert_eq!(stop.index, 1);
        let items = info.inventory.expect("inventory");
        assert_eq!(items.len(), 1, "the record before the offender survives");
        assert_eq!(items[0].ref_id, SWORD);
    }

    #[test]
    fn an_undecidable_width_no_longer_costs_the_job_and_extras_blocks() {
        // The resync declines on this blob (both readings keep the slot
        // order), so the tail is rebuilt from the position anchor. Everything
        // behind the anchor needs no knowledge of the offending width, and the
        // two blocks behind the name are the client's only source for the
        // hotkey bar, the auto-potion settings, the GM flag and the ridden
        // transport. Measured on the user's 243 captured bodies with a
        // resolver that routes nothing: the anchor tail lands on the blob's
        // last byte in 243/243, carrying the same job and extras the forward
        // pass reads once the widths are known (`fixes/messbank_cdtail.py`).
        let raw = full_body_with_shadowed_unroutable(19);
        let info = parse_character_info(&raw, Some(UNIQUE_ID), &resolver());

        assert_eq!(info.recovered_body, None, "no width may be claimed here");
        assert_eq!(info.name.as_deref(), Some("Hero"));
        let job = info.job.expect("job block behind the anchor");
        assert_eq!(job.job_level, 1);
        let extras = info.extras.expect("extras block behind the anchor");
        assert_eq!(extras.jid, 77);
        assert!(extras.gm);
        // The record's final field: proof the reader walked the whole extras
        // block instead of stopping somewhere inside it.
        assert_eq!(extras.world, 0x0001_0001);
    }

    #[test]
    fn a_partial_anchor_tail_is_not_half_applied() {
        // The same blob one byte short: the extras block can no longer land on
        // the last byte, so neither block is applied. A tail read from a wrong
        // offset is the one thing this path must not hand on, so the rule is
        // all-or-nothing rather than "keep whatever parsed".
        let mut raw = full_body_with_shadowed_unroutable(19);
        raw.pop();
        let info = parse_character_info(&raw, Some(UNIQUE_ID), &resolver());

        assert_eq!(info.name.as_deref(), Some("Hero"), "the name still arrives");
        assert_eq!(info.job, None);
        assert_eq!(info.extras, None);
    }

    #[test]
    fn body_parses_fully_once_the_ref_resolves() {
        // Same bytes, resolver additionally routes the ref as a plain
        // expendable: the whole blob parses to its byte count and the records
        // around the offender keep their slots — proving the resync is about
        // classification, not offsets.
        let raw = full_body_with_unroutable(7);
        let info = parse_character_info(&raw, Some(UNIQUE_ID), &resolver_routing_unroutable());

        assert!(info.fully_parsed, "failed at {:?}", info.failed_stage);
        assert_eq!(info.recovered_body, None);
        assert_eq!(info.forward_parsed_to, raw.len());
        let items = info.inventory.expect("inventory");
        assert_eq!(items.len(), 3);
        assert_eq!((items[0].slot, items[0].ref_id), (6, SWORD));
        assert_eq!((items[2].slot, items[2].ref_id), (13, PILLS));
        assert_eq!(
            items[1].data,
            ItemTypeData::Expendable {
                stack_count: 7,
                assimilation_prob: None,
                mag_params: vec![],
            }
        );
    }

    #[test]
    fn unroutable_item_fails_the_section() {
        // An unresolvable ref has a server-written body of UNKNOWN width
        // (live capture 2026-08-11: go-sro starter-kit expendable 46551,
        // absent from every known client itemdata, carried a stack:u16 —
        // reading it as zero bytes shifted every later record and forged a
        // fake tail). The section must stop there, keeping the offender in
        // the trace and returning only the records it actually read (#455).
        let b = Body::default()
            .u8(45)
            .u8(2)
            // item 1: unroutable ref in slot 10
            .u8(10)
            .u32(0)
            .u32(UNROUTABLE)
            // item 2 (never reached): expendable stack of 50 in slot 13
            .u8(13)
            .u32(0)
            .u32(PILLS)
            .u16(50);
        let mut cursor = Cursor::new(b.0.as_slice());
        let mut trace = Vec::new();
        let section = read_item_section(&mut cursor, &resolver(), &mut trace, None)
            .expect("short read is tolerated");
        assert!(section.items.is_empty(), "the offender is the first record");
        let stop = section.stopped_at.expect("stop recorded");
        assert_eq!(stop.index, 0);
        assert_eq!(stop.ref_id, UNROUTABLE);
        let offender = trace.last().expect("trace keeps the offender");
        assert_eq!(offender.ref_id, UNROUTABLE);
        assert_eq!(offender.class, ItemClass::Unknown);
    }

    #[test]
    fn a_truncated_item_body_still_fails_the_section() {
        // The tolerance is for a *short* read (we consumed less than the body
        // because a width was unknown). A *long* read — the parser wanting
        // more bytes than the body has — is still an error, so a cut-off
        // equipment record must not degrade to a partial section.
        let b = Body::default().u8(45).u8(1).u8(10).u32(0).u32(SWORD).u8(3); // equipment body cut off after the opt level
        let mut cursor = Cursor::new(b.0.as_slice());
        let mut trace = Vec::new();
        assert!(read_item_section(&mut cursor, &resolver(), &mut trace, None).is_err());
    }

    #[test]
    fn tid4_2_expendable_is_stack_only() {
        // Live-capture regression: an MP potion (TID3 1, TID4 2) is a plain
        // stack-only record — the mag-param list belongs to gacha cards
        // (TID3 14) only. Reading a param list here swallowed the next item's
        // slot byte as a count and derailed the whole section.
        let b = Body::default()
            .u8(45)
            .u8(3)
            // item 1: MP potion stack of 1000 — nothing after the stack
            .u8(14)
            .u32(0)
            .u32(MP_POTION)
            .u16(1000)
            // item 2: gacha card with one mag param
            .u8(15)
            .u32(0)
            .u32(GACHA_CARD)
            .u16(1)
            .u8(1)
            .u32(7)
            .u32(99)
            // item 3: plain pills, proving alignment survived
            .u8(16)
            .u32(0)
            .u32(PILLS)
            .u16(20);
        let mut cursor = Cursor::new(b.0.as_slice());
        let mut trace = Vec::new();
        let items = read_item_section(&mut cursor, &resolver(), &mut trace, None)
            .expect("section")
            .items;
        assert_eq!(items.len(), 3);
        assert!(matches!(
            items[0].data,
            ItemTypeData::Expendable {
                stack_count: 1000,
                ..
            }
        ));
        match &items[1].data {
            ItemTypeData::Expendable { mag_params, .. } => {
                assert_eq!(mag_params.len(), 1);
                assert_eq!(mag_params[0].kind, 7);
                assert_eq!(mag_params[0].value, 99);
            }
            other => panic!("gacha card mis-parsed: {other:?}"),
        }
        assert_eq!(items[2].slot, 16);
        assert_eq!(cursor.position() as usize, b.0.len());
    }

    #[test]
    fn never_summoned_pet_scroll_is_state_only() {
        // #301: a freshly bought pet scroll (SRCoS.State::NeverSummoned == 1)
        // has no pet behind it, so the server stops after the state byte.
        // Reading modelID/name/rent/unk anyway consumed 11 bytes of the next
        // record and desynced the remainder of the inventory list.
        let b = Body::default()
            .u8(45)
            .u8(3)
            // item 1: unused rentable scroll — one byte of body
            .u8(20)
            .u32(0)
            .u32(PET_SCROLL_RENTABLE)
            .u8(1)
            // item 2: unused growth scroll — likewise state-only
            .u8(21)
            .u32(0)
            .u32(PET_SCROLL_GROWTH)
            .u8(1)
            // item 3: plain pills, proving alignment survived
            .u8(22)
            .u32(0)
            .u32(PILLS)
            .u16(20);
        let mut cursor = Cursor::new(b.0.as_slice());
        let mut trace = Vec::new();
        let items = read_item_section(&mut cursor, &resolver(), &mut trace, None)
            .expect("section")
            .items;
        assert_eq!(items.len(), 3);
        for unused in &items[0..2] {
            assert_eq!(
                unused.data,
                ItemTypeData::CosPet {
                    state: COS_STATE_NEVER_SUMMONED,
                    cos_ref_id: None,
                    name: None,
                    rent_seconds: None,
                    extras: None,
                },
                "slot {} over-read past the state byte",
                unused.slot
            );
        }
        assert_eq!(items[2].slot, 22);
        assert_eq!(cursor.position() as usize, b.0.len());
    }

    #[test]
    fn summoned_pet_scroll_reads_the_full_tail() {
        // The other side of the #301 gate: once a pet exists the four trailing
        // fields are present, and the rent stamp only for the rentable TID4 2
        // scroll — the growth scroll (TID4 1) must not consume one.
        let b = Body::default()
            .u8(45)
            .u8(3)
            // item 1: summoned rentable pet, carries the rent stamp
            .u8(20)
            .u32(0)
            .u32(PET_SCROLL_RENTABLE)
            .u8(2)
            .u32(1_907)
            .string("Bunny")
            .u32(1_700_000_000)
            .u8(0)
            // item 2: growth pet — tail present, no rent stamp. State 0 is
            // what the go-sro test peer writes (`WriteContainerItem`'s
            // `WriteByte(0) // TODO COS State`) and is outside SRCoS.State,
            // so the gate must test `!= NeverSummoned` rather than whitelist
            // the summoned states — otherwise #93 interop regresses.
            .u8(21)
            .u32(0)
            .u32(PET_SCROLL_GROWTH)
            .u8(0)
            .u32(2_120)
            .string("Piggy")
            .u8(0)
            // item 3: plain pills, proving alignment survived
            .u8(22)
            .u32(0)
            .u32(PILLS)
            .u16(20);
        let mut cursor = Cursor::new(b.0.as_slice());
        let mut trace = Vec::new();
        let items = read_item_section(&mut cursor, &resolver(), &mut trace, None)
            .expect("section")
            .items;
        assert_eq!(items.len(), 3);
        assert_eq!(
            items[0].data,
            ItemTypeData::CosPet {
                state: 2,
                cos_ref_id: Some(1_907),
                name: Some("Bunny".to_string()),
                rent_seconds: Some(1_700_000_000),
                extras: Some(Vec::new()),
            }
        );
        assert_eq!(
            items[1].data,
            ItemTypeData::CosPet {
                state: 0,
                cos_ref_id: Some(2_120),
                name: Some("Piggy".to_string()),
                rent_seconds: None,
                extras: Some(Vec::new()),
            }
        );
        assert_eq!(items[2].slot, 22);
        assert_eq!(cursor.position() as usize, b.0.len());
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_pets_item_tells_what_it_was_given_for_a_time() {
        let growth = CosExtra {
            kind: CosExtra::SKILL,
            id: 29_726,
            seconds: 1_800,
            status: None,
        };
        let room = CosExtra {
            kind: CosExtra::STATUS,
            id: 22_711,
            seconds: 86_400,
            status: Some((u32::from_be_bytes(*b"BCS1"), 1)),
        };
        let body = Body::default()
            .u8(20)
            .u32(0)
            .u32(PET_SCROLL_GROWTH)
            .u8(2)
            .u32(2_120)
            .string("Piggy")
            .u8(2)
            .u8(CosExtra::SKILL)
            .u32(growth.id)
            .u32(1_800)
            .u8(CosExtra::STATUS)
            .u32(room.id)
            .u32(86_400)
            .u32(u32::from_be_bytes(*b"BCS1"))
            .u8(1)
            .0;
        let mut item = InventoryItem::read_with(&mut body.as_slice(), &resolver()).expect("item");
        let mut written = BytesMut::new();
        assert_eq!(item.write_with(&mut written, &resolver()), Some(()));
        assert_eq!(&written[..], &body[..]);
        let ItemTypeData::CosPet {
            extras: Some(extras),
            ..
        } = &mut item.data
        else {
            panic!("{item:?}");
        };
        assert_eq!(*extras, [growth, room]);
        // Its client would read on past a status that is not there.
        extras[1].status = None;
        assert_eq!(item.write_with(&mut BytesMut::new(), &resolver()), None);
    }

    #[test]
    fn garbage_middle_falls_back_to_anchor_tail() {
        // Unparseable bytes mid-inventory derail the forward pass (here: 0xFF
        // filler garbles the avatar section), but stats (fixed offsets) and
        // the anchor-scanned tail must still land — most importantly the
        // movement speeds.
        let b = stats_block(Body::default())
            .u8(45)
            .u8(1)
            .u8(6)
            .u32(0)
            .u32(UNROUTABLE) // unknown item ref -> zero-body record
            .raw(&[0xFF; 24]) // filler the forward pass cannot interpret
            .u32(UNIQUE_ID)
            .u16(0x60A8)
            .f32(1058.0)
            .f32(-7.68)
            .f32(1426.0)
            .u16(12268)
            .u8(0)
            .u8(1)
            .u8(0)
            .u16(12268)
            .u8(2)
            .u8(0)
            .u8(0)
            .u8(0)
            .f32(16.0)
            .f32(50.0)
            .f32(100.0)
            .u8(0)
            .string("Hero");
        let info = parse_character_info(&b.0, Some(UNIQUE_ID), &resolver());

        // the unresolvable ref now fails the inventory stage itself
        assert_eq!(info.failed_stage, Some("inventory"));
        assert!(!info.fully_parsed);
        assert_eq!(info.stats.expect("stats").hp, 720);
        // the section stopped on its very first record, so it yields an empty
        // list (#455) rather than nothing — and nothing after it is parsed
        assert_eq!(info.inventory.as_deref(), Some(&[][..]));
        assert_eq!(info.item_stop.expect("stop recorded").ref_id, UNROUTABLE);
        assert_eq!(info.masteries, None);
        let spawn = info.spawn.expect("anchor must find the spawn");
        assert_eq!(spawn.unique_id, UNIQUE_ID);
        assert_eq!(spawn.x, 1058.0);
        let state = info.state.expect("anchor tail must yield the state");
        assert_eq!(state.walk_speed, 16.0);
        assert_eq!(state.run_speed, 50.0);
        assert_eq!(info.name.as_deref(), Some("Hero"));
    }

    #[test]
    fn mismatched_forward_id_drops_middle_stages() {
        // The forward pass succeeds but its unique id disagrees with the known
        // one: the variable middle cannot be trusted and is discarded (only the
        // fixed-offset stats survive); the anchor finds nothing for the real id.
        let raw = full_body();
        let info = parse_character_info(&raw, Some(999_999), &resolver());

        assert_eq!(info.failed_stage, Some("tail id mismatch"));
        assert!(!info.fully_parsed);
        assert!(info.stats.is_some());
        assert_eq!(info.inventory, None);
        assert_eq!(info.masteries, None);
        assert_eq!(info.spawn, None);
        assert_eq!(info.state, None);
    }

    #[test]
    fn derive_sections_roundtrip() {
        // The derive-based wire structs must serialize back to the exact bytes
        // they were read from (validates the break-list and `when` usage).
        let section = MasterySkillSection {
            unk_begin: 0,
            masteries: vec![Mastery {
                id: 0x101,
                level: 4,
            }],
            unk_mid: 0,
            skills: vec![KnownSkill { id: 70, enabled: 1 }],
        };
        let bytes: bytes::Bytes = section.clone().into();
        let decoded = MasterySkillSection::try_from(bytes).unwrap();
        assert_eq!(decoded, section);

        let extras = PlayerExtras {
            pvp_state: 0,
            transport_flag: 1,
            in_combat: 0,
            transport_id: Some(42),
            team: 0xFF,
            guide_flag: 0,
            jid: 77,
            gm: true,
            settings_mark: 0,
            hotkeys: vec![Hotkey {
                slot: 1,
                kind: 2,
                data: 3,
            }],
            auto_hp: 0,
            auto_mp: 0,
            auto_universal: 0,
            auto_potion_delay: 0,
            blocked_whispers: vec!["Spammer".to_string()],
            world: 0x00010001,
            events: vec![5, 6],
        };
        let bytes: bytes::Bytes = extras.clone().into();
        // the list is a u8 count and that many u32, last in the record
        assert_eq!(&bytes[bytes.len() - 9..], &[2, 5, 0, 0, 0, 6, 0, 0, 0]);
        let decoded = PlayerExtras::try_from(bytes).unwrap();
        assert_eq!(decoded, extras);
    }

    /// The 38-byte `PlayerExtras` tail of a real `CHARACTER_DATA 0x3013`
    /// capture (`packet_dump/0x3013.log` line 1, 2026-08-10T18:19:22Z, 735-byte
    /// body; the tail begins right after the job block that follows the
    /// character name). `packet_dump/` is gitignored, so the bytes are inlined
    /// here as the fixture.
    ///
    /// This is the dead-wire regression guard for #332: the four auto-potion
    /// fields sit between the hotkey list and the blocked-whisper list, so any
    /// drift in the surrounding variable-length sections silently shifts them.
    /// Asserting the whole tail — including that the reader consumes exactly
    /// 38 bytes — pins that layout against a real server's bytes.
    const REAL_EXTRAS_TAIL: [u8; 38] = [
        0x00, 0x00, 0x00, 0xff, 0x57, 0x02, 0xa0, 0x05, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00,
        0x00, 0x01, 0x07, 0x01, 0x01, 0x4a, 0xeb, 0x03, 0x00, 0x64, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00,
    ];

    #[test]
    fn real_0x3013_extras_tail_carries_the_autopotion_settings() {
        let bytes = bytes::Bytes::from_static(&REAL_EXTRAS_TAIL);
        let extras = PlayerExtras::try_from(bytes).expect("real 0x3013 tail must parse");

        // The variable-length neighbours that fix the four fields' offsets.
        assert_eq!(extras.jid, 2);
        assert!(extras.gm);
        assert_eq!(extras.hotkeys.len(), 1);
        assert_eq!(extras.blocked_whispers.len(), 0);

        // The dead wire itself. This capture has auto-potion switched off, so
        // all four read zero — which is exactly the state the window must show
        // rather than substituting a local default.
        assert_eq!(extras.auto_hp, 0);
        assert_eq!(extras.auto_mp, 0);
        assert_eq!(extras.auto_universal, 0);
        assert_eq!(extras.auto_potion_delay, 0);

        // Serializing back must reproduce the capture byte for byte: proof the
        // reader consumed all 38 bytes and mis-attributed none of them.
        let round: bytes::Bytes = extras.into();
        assert_eq!(round.as_ref(), &REAL_EXTRAS_TAIL[..]);
    }

    #[test]
    fn autopotion_settings_survive_the_full_forward_parse() {
        // #332: the four fields were parsed and dropped. They arrive at the
        // very end of the record, behind every variable-length section, so
        // this drives them through `parse_character_info` rather than through
        // `PlayerExtras` alone.
        let raw = full_body_with_autopotion(60, 45, 30, 4);
        let info = parse_character_info(&raw, Some(UNIQUE_ID), &resolver());

        assert_eq!(info.failed_stage, None);
        assert!(info.fully_parsed);
        let extras = info.extras.expect("extras");
        assert_eq!(extras.auto_hp, 60);
        assert_eq!(extras.auto_mp, 45);
        assert_eq!(extras.auto_universal, 30);
        assert_eq!(extras.auto_potion_delay, 4);
    }

    /// Two active quests in the shape the captures carry: one plain
    /// (`quest_type` 24, three objectives) and one trailed by its target NPC
    /// (`quest_type` 88) — the two types all 765 captured records use.
    fn full_body_with_active_quests() -> Vec<u8> {
        let inventory =
            expendable_record(equipment_record(stats_block(Body::default()).u8(45).u8(2)));
        body_after_inventory_with_quests(inventory, 0, 0, 0, 0, |q| {
            q.u16(1)
                .u32(1) // one completed quest
                .u8(2) // two active quests
                // quest 1: plain, three objectives, second one disabled
                .u32(57)
                .u8(16) // achievements
                .u8(0) // auto share required
                .u8(24) // quest type
                .u8(1) // state
                .u8(3) // objective count
                .u8(1)
                .u8(1)
                .string("SN_CON_QNO_CH_GENARAL_1_01")
                .u8(1)
                .u32(0)
                .u8(2)
                .u8(0)
                .string("SN_CON_QNO_CH_GENARAL_1_02")
                .u8(1)
                .u32(1)
                .u8(3)
                .u8(1)
                .string("SN_CON_QNO_CH_GENARAL_1_03")
                .u8(1)
                .u32(0)
                // quest 2: one objective, then the target-NPC list
                .u32(3)
                .u8(16)
                .u8(0)
                .u8(88) // quest type with the NPC list
                .u8(7) // state
                .u8(1) // objective count
                .u8(1)
                .u8(1)
                .string("SN_CON_QNO_CH_SMITH_1")
                .u8(1)
                .u32(0)
                .u8(1) // one target NPC
                .u32(2037)
        })
        .0
    }

    /// Each bit of `quest_type` adds its block: objectives without a state
    /// byte (0x10), then a state with nothing else (0x08). Read by equality,
    /// the first record took its objective count for a state and every byte
    /// after it shifted.
    #[test]
    fn quest_blocks_follow_the_type_bits() {
        let mut raw = Vec::new();
        raw.extend(5u32.to_le_bytes());
        raw.extend([16, 0, QUEST_HAS_OBJECTIVES]);
        raw.extend([1, 1, OBJECTIVE_COMPLETED]); // one objective: id 1
        raw.extend(4u16.to_le_bytes());
        raw.extend(b"SN_X");
        raw.push(1); // one task
        raw.extend(0u32.to_le_bytes());
        raw.extend(6u32.to_le_bytes());
        raw.extend([16, 0, QUEST_HAS_STATE, 7]);

        let quests = read_active_quests(&mut std::io::Cursor::new(&raw[..]), 2).unwrap();
        assert_eq!(quests[0].state, None);
        assert_eq!(quests[0].objectives.len(), 1);
        assert_eq!(quests[0].objectives[0].name, "SN_X");
        assert_eq!(quests[0].objectives[0].state, OBJECTIVE_COMPLETED);
        assert_eq!(quests[1].ref_id, 6);
        assert_eq!(quests[1].state, Some(7));
        assert!(quests[1].objectives.is_empty());
    }

    /// A counter count of 255 has no counters behind it, so the next record
    /// starts right after it; read as 255 counters, the record would run off
    /// the end. A count of 0 is a different byte and writes back as 0.
    #[test]
    fn an_objective_count_of_255_has_no_counters() {
        let mut raw = Vec::new();
        raw.extend(5u32.to_le_bytes());
        raw.extend([16, 0, QUEST_HAS_OBJECTIVES, 2]); // two objectives
        raw.extend([1, OBJECTIVE_OPEN, 4, 0]); // id 1, a 4-byte key
        raw.extend(b"SN_X");
        raw.push(NO_COUNTERS);
        raw.extend([2, 1, 4, 0]);
        raw.extend(b"SN_Y");
        raw.push(0);
        raw.extend(6u32.to_le_bytes());
        raw.extend([16, 0, QUEST_HAS_STATE, 7]);

        let quests = read_active_quests(&mut Cursor::new(&raw[..]), 2).unwrap();
        let [none, zero] = &quests[0].objectives[..] else {
            panic!("two objectives: {:?}", quests[0].objectives);
        };
        assert_eq!((none.counted, zero.counted), (false, true));
        assert!(none.tasks.is_empty() && zero.tasks.is_empty());
        assert_eq!(quests[1].ref_id, 6);

        let mut written = BytesMut::new();
        for quest in &quests {
            quest.write_to(&mut written).unwrap();
        }
        assert_eq!(written.as_ref(), &raw[..], "255 and 0 write back as read");
    }

    /// Quest 3 as the original client received it in a CHARACTER_DATA
    /// (`packet_dump/proxy/0x3013.log` line 3, 2026-08-20, a vSRO server): the
    /// id and the record behind it.
    const CAPTURED_QUEST: [u8; 44] = [
        0x03, 0x00, 0x00, 0x00, 0x10, 0x00, 0x58, 0x01, 0x01, 0x01, 0x01, 0x15, 0x00, 0x53, 0x4e,
        0x5f, 0x43, 0x4f, 0x4e, 0x5f, 0x51, 0x4e, 0x4f, 0x5f, 0x43, 0x48, 0x5f, 0x53, 0x4d, 0x49,
        0x54, 0x48, 0x5f, 0x31, 0x01, 0x00, 0x00, 0x00, 0x00, 0x01, 0xf5, 0x07, 0x00, 0x00,
    ];

    /// One reader for the record: a journal update carries the same bytes behind
    /// its kind, reads the same quest, and writes the same body back, which is
    /// what `packets::judge` asks of it.
    #[test]
    fn a_journal_update_reads_a_quest_as_the_character_data_list_does() {
        let listed = read_active_quests(&mut Cursor::new(&CAPTURED_QUEST[..]), 1).unwrap();
        let [quest] = &listed[..] else {
            panic!("one quest: {listed:?}");
        };
        assert_eq!(
            quest,
            &ActiveQuest {
                ref_id: 3,
                achievements: 16,
                auto_share_required: 0,
                quest_type: QUEST_HAS_STATE | QUEST_HAS_OBJECTIVES | QUEST_HAS_NPCS,
                time_remain: None,
                state: Some(1),
                objectives: vec![QuestObjective {
                    id: 1,
                    state: OBJECTIVE_OPEN,
                    name: "SN_CON_QNO_CH_SMITH_1".to_string(),
                    counted: true,
                    tasks: vec![0],
                }],
                target_npcs: vec![2037],
            }
        );

        let wire = Bytes::from([&[QUEST_UPDATE_ADD][..], &CAPTURED_QUEST[..]].concat());
        let update = QuestJournalUpdate::try_from(wire.clone()).unwrap();
        assert_eq!((update.quest_id, update.quest.as_ref()), (3, Some(quest)));
        assert_eq!(Bytes::from(update), wire);
    }

    /// The captured quest with 1 day, 12 hours and 30 minutes left: the packed
    /// time goes between the type byte and the state, and the blocks behind it
    /// still line up. Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no
    /// captured record carries a time.
    #[test]
    fn the_time_left_is_days_hours_and_minutes_in_one_u32() {
        let mut timed = CAPTURED_QUEST.to_vec();
        timed[6] |= QUEST_HAS_TIME;
        timed.splice(7..7, [0x00, 0x04, 0xE6, 0x01]);
        let wire = Bytes::from([&[QUEST_UPDATE_ADD][..], &timed].concat());

        let update = QuestJournalUpdate::try_from(wire.clone()).unwrap();
        let quest = update.quest.as_ref().unwrap();
        let left = quest.time_remain.unwrap();
        assert_eq!((left.day(), left.hour(), left.minute()), (1, 12, 30));
        assert_eq!(quest.state, Some(1));
        assert_eq!(quest.objectives[0].name, "SN_CON_QNO_CH_SMITH_1");
        assert_eq!(quest.target_npcs, [2037]);
        assert_eq!(Bytes::from(update), wire);
    }

    #[test]
    fn active_quests_no_longer_end_the_forward_pass() {
        // Before: `nonzero_guard` refused any active quest, so a body carrying
        // one lost every section behind it — measured on the user's captures,
        // 85 of 243 bodies (all with 9 active quests, a 452-byte block). The
        // record is now read, which is what lifts those 85 bodies from "the
        // tail arrives via the anchor" to "parses completely".
        let raw = full_body_with_active_quests();
        let info = parse_character_info(&raw, Some(UNIQUE_ID), &resolver());

        assert_eq!(info.failed_stage, None);
        assert!(info.fully_parsed, "reader must consume the whole blob");
        assert_eq!(info.completed_quests, Some(vec![1]));

        let quests = info.active_quests.expect("active quests");
        assert_eq!(quests.len(), 2);
        assert_eq!(quests[0].ref_id, 57);
        assert_eq!(quests[0].quest_type, 24);
        assert_eq!(quests[0].state, Some(1));
        assert_eq!(quests[0].time_remain, None);
        assert_eq!(quests[0].objectives.len(), 3);
        assert_eq!(quests[0].objectives[1].id, 2);
        assert_eq!(quests[0].objectives[1].state, OBJECTIVE_DONE);
        assert_eq!(quests[0].objectives[1].name, "SN_CON_QNO_CH_GENARAL_1_02");
        assert_eq!(quests[0].objectives[1].tasks, vec![1]);
        assert!(
            quests[0].target_npcs.is_empty(),
            "type 24 carries no NPC list"
        );

        assert_eq!(quests[1].ref_id, 3);
        assert_eq!(quests[1].quest_type, 88);
        assert_eq!(quests[1].state, Some(7));
        assert_eq!(quests[1].objectives.len(), 1);
        assert_eq!(quests[1].target_npcs, vec![2037]);

        // The sections behind the quest block are exactly the ones a body
        // without active quests delivers.
        let plain = parse_character_info(&full_body(), Some(UNIQUE_ID), &resolver());
        assert_eq!(info.spawn, plain.spawn);
        assert_eq!(info.name, plain.name);
        assert_eq!(info.extras, plain.extras);
    }

    /// Where the tail of a body begins: at the unique id, with the empty collection
    /// book right before it.
    fn tail_at(raw: &[u8]) -> usize {
        let tail = raw
            .windows(4)
            .position(|window| window == UNIQUE_ID.to_le_bytes())
            .expect("the tail's unique id");
        assert_eq!(raw[tail - 5..tail], [0; 5], "no marks, no talismans");
        tail
    }

    /// The last talisman lies beyond the first 32 slots of its theme. Witness: OpenVSRO
    /// alone, `[F OpenVSRO, e404152d5]`; every captured book is empty.
    #[test]
    fn the_talismans_in_the_collection_book_are_read_and_written_back() {
        let mut raw = full_body();
        let tail = tail_at(&raw);
        let book = [2, 1, 0, 0x81, 2, 1, 1].map(u32::to_le_bytes).concat();
        raw.splice(tail - 4..tail, book);

        let info = parse_character_info(&raw, Some(UNIQUE_ID), &resolver());
        assert!(info.fully_parsed, "failed at {:?}", info.failed_stage);
        let written = write_character_info(&info, &resolver()).expect("a fully read record");
        assert_eq!(written.as_ref(), raw.as_slice());

        let themes = info.collection.expect("the book").themes;
        let held: Vec<(u32, u32)> = themes.iter().flat_map(|entry| entry.held()).collect();
        assert_eq!(held, [(1, 1), (1, 8), (2, 33)]);
        assert_eq!(CollectedTalismans::of(held), themes);
    }

    /// A quest-mark count above 0 ends the forward pass at the marks. Their
    /// width is not known here, so reading on would take what follows them for
    /// the collection book and the tail.
    #[test]
    fn a_quest_mark_count_above_zero_ends_the_forward_pass() {
        let mut raw = full_body();
        let tail = tail_at(&raw);
        raw[tail - 5] = 1;

        let info = parse_character_info(&raw, Some(UNIQUE_ID), &resolver());
        assert_eq!(info.failed_stage, Some("quest marks"));
        assert!(!info.fully_parsed);
        assert_eq!(info.collection, None);
    }

    /// A full record with every item body the mock resolver routes: equipment,
    /// a pills stack, an MP potion, a gacha card with its magic parameter, a
    /// summoned rentable pet scroll and a never-summoned growth one.
    fn full_body_with_every_item() -> Vec<u8> {
        let inventory = equipment_record(stats_block(Body::default()).u8(45).u8(6))
            .u8(13)
            .u32(0)
            .u32(PILLS)
            .u16(50)
            .u8(14)
            .u32(0)
            .u32(MP_POTION)
            .u16(7)
            .u8(15)
            .u32(0)
            .u32(GACHA_CARD)
            .u16(1)
            .u8(1)
            .u32(5)
            .u32(6)
            .u8(20)
            .u32(0)
            .u32(PET_SCROLL_RENTABLE)
            .u8(COS_STATE_SUMMONED)
            .u32(REF_ID)
            .string("Pet")
            .u32(3600)
            .u8(0)
            .u8(21)
            .u32(0)
            .u32(PET_SCROLL_GROWTH)
            .u8(COS_STATE_NEVER_SUMMONED);
        body_after_inventory(inventory, 0, 0, 0, 0).0
    }

    /// A record with one active quest whose only objective has a counter count
    /// of 255. Witness: the original's reader (see [`NO_COUNTERS`]), no capture;
    /// the captured counts are all 1.
    fn full_body_with_an_uncounted_objective() -> Vec<u8> {
        let inventory =
            expendable_record(equipment_record(stats_block(Body::default()).u8(45).u8(2)));
        body_after_inventory_with_quests(inventory, 0, 0, 0, 0, |quests| {
            quests
                .u16(0) // no completed quest
                .u8(1)
                .u32(57)
                .u8(16)
                .u8(0)
                .u8(QUEST_HAS_OBJECTIVES)
                .u8(1)
                .u8(1)
                .u8(1)
                .string("SN_CON_QNO_CH_GENARAL_1_01")
                .u8(NO_COUNTERS)
        })
        .0
    }

    #[test]
    fn a_fully_read_record_is_written_back_byte_for_byte() {
        let bodies = [
            full_body(),
            full_body_with_autopotion(250, 300, 0, 2),
            full_body_with_active_quests(),
            full_body_with_an_uncounted_objective(),
            full_body_with_every_item(),
        ];
        for raw in bodies {
            let info = parse_character_info(&raw, Some(UNIQUE_ID), &resolver());
            assert!(info.fully_parsed, "failed at {:?}", info.failed_stage);
            let written = write_character_info(&info, &resolver()).expect("a fully read record");
            assert_eq!(written.as_ref(), raw.as_slice());
        }
    }

    #[test]
    fn a_section_the_reader_did_not_fill_is_not_written() {
        let mut info = parse_character_info(&full_body(), Some(UNIQUE_ID), &resolver());
        info.collection = None;
        let refused = write_character_info(&info, &resolver());
        assert_eq!(refused, Err(MissingSection("collection book")));
    }

    #[test]
    fn a_record_whose_width_was_only_recovered_is_not_written() {
        let raw = full_body_with_unroutable(50);
        let info = parse_character_info(&raw, Some(UNIQUE_ID), &resolver());
        assert!(
            info.recovered_body.is_some(),
            "the resync recovered the width"
        );
        let refused = write_character_info(&info, &resolver());
        assert_eq!(refused, Err(MissingSection("inventory")));
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_trade_good_says_who_bought_it() {
        let class = ItemClass::Expendable { tid3: 8, tid4: 1 };
        let good = ItemTypeData::TradeGood {
            stack_count: 3,
            buyer: "Kiro".to_owned(),
        };
        let mut body = BytesMut::new();
        good.write_body(&mut body, class).unwrap();
        assert_eq!(body[..], *b"\x03\0\x04\0Kiro");
        let read = ItemTypeData::read_body(&mut &body[..], class, 2151);
        assert_eq!(read.unwrap(), good);
    }
}
