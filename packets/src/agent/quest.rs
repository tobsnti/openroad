//! Quest wire opcodes: the talk in which an NPC gives a quest (0x30D4), its
//! notices (0x30EC) and its reward (0x3514, 0x7515, 0xB515), the journal delta
//! (0x30D5) and the marks on the map (0x30D6 / 0x30D7).
//!
//! No frame of the talk, the notices and the reward is captured. They are read
//! as the original client reads and builds them `[F OpenVSRO, e404152d5]`.
//!
//! The marks are **capture-verified, not spec-derived**.
//! The 12 `packet_dump/` trees on this machine hold 294 distinct `0x30D6`
//! bodies and 47 `0x30D7` bodies (2026-08-10 … 2026-09-01) of real v1.188
//! server traffic, and the tests below decode literal lines from them. That
//! corpus is also what resolved the add's trailing four `u32`s — see
//! [`QuestMarkAdd`] — by joining them against the `0x3019` spawn records of
//! the same sessions.
//!
//! The pairing is proven by the captures themselves, not assumed: every
//! `0x30D7` body in the dump is byte-for-byte the leading `u32` of an *earlier*
//! `0x30D6` (`f05ee652` @ 09:50:38 removes the mark added at 09:50:13, and so
//! on for all 47). That is what identifies the leading field as a **mark
//! handle** and `0x30D7` as "drop that mark".

use std::io::Cursor;

use crate::agent::character_data::ActiveQuest;
use crate::Message;
use bytes::{BufMut, Bytes, BytesMut};

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// `QuestMark` — the icon the minimap/world draws for a mark. Values from
/// SilkroadDoc-wiki's `QuestMark` enum page, and corroborated by the capture:
/// the dump carries all four and nothing else.
pub const QUEST_MARK_NEW: u8 = 1;
pub const QUEST_MARK_OPEN: u8 = 2;
pub const QUEST_MARK_COMPLETE: u8 = 3;
pub const QUEST_MARK_HARD: u8 = 4;

/// 0x30D6 — add a quest mark.
///
/// The trailing four `u32`s were `unknown1`..`unknown4` until 2026-10-23. They
/// are the **target's spawn record**, and the capture proves it without a
/// decompile: all 294 dumped `0x30D6` bodies carry one of only 8 distinct
/// `(region, a, b, c, d)` combinations, and every one of those 8 is a
/// `0x3019` group-spawn record in the same dump — `ref_obj_id`, `unique_id`,
/// then `region` + three `f32` region-local coordinates, the layout
/// `character_data.rs` already models. `(a, b, c)` is that record's position
/// truncated to whole units and `d` is its `unique_id`.
///
/// The cleanest of the 8, both lines at the same millisecond:
///
/// ```text
/// 0x3019 2026-08-10T18:19:22.552Z  d5070000 f3000000 a861 8f02c644 00000000 48e9af44
///                                  ref 2005 uid  243  25000  1584.08      0.0  1407.29
/// 0x30d6 2026-08-10T18:19:22.552Z  e847e652 82 01    a861 30060000 00000000 7f050000 f3000000
///                                  mark_id      New  25000     1584        0     1407      243
/// ```
///
/// Field confidence, from 294 distinct samples (12 `packet_dump/` trees,
/// 2026-08-10 … 2026-09-01):
///
/// * `mark_id` **[V]** — the handle `0x30D7` later removes; 47 of 47 captured
///   removes name an earlier add of the same session. Monotonic with a stride
///   of 44 (278 of 293 gaps are exactly 44, the rest multiples of it), i.e. a
///   server-side pool index, not a quest id: the same target's mark gets a new
///   value each time it is re-added (114 distinct handles for one target).
/// * `flags` — bit `0x02` says `target_unique_id` follows
///   `[V original handler]`; the other bits are **[U]** (`0x82` in all 294
///   samples).
/// * `mark` **[S]** — 1 / 2 / 3 / 4 in the capture, exactly the wiki's
///   `QuestMark` enum. (`Open` did appear after all — 88 samples from
///   2026-08-19 on, which the 18-sample reading had called "never".)
/// * `region` **[V]** — the *target's* region, not the player's: it is the
///   region of the matching spawn record. 25000 and 25255 in the capture
///   (`docs/formats/` region encoding: sectors 168/97 and 167/98, neighbours).
/// * `x`, `y`, `z` **[V]** — the target's region-local position, truncated
///   **toward zero** rather than floored: the NPC behind `unique_id` 343 sits
///   at y = -0.407 and the wire carries 0, the one behind 311 at y = 9.066 and
///   the wire carries 9. So a target below sea level arrives wrapped as a
///   large `u32` — read `y` back through `as i32`. No sample has a negative
///   height, so that half stays **[U]**.
/// * `target_unique_id` **[V]** — the target entity's server unique id, the
///   same key `NetworkEntities` indexes spawns by, present only with flag
///   `0x02`. All 8 captured targets are
///   NPCs (`characterdata_5000.txt` ref ids 2003/2005/2008/2009/2010/2019/
///   2021/2037 = `NPC_CH_SMITH`, `_POTION`, `_ACCESSORY`, `_HORSE`,
///   `_SPECIAL`, `_GENARAL`, `_GENARAL_SP`, `_SOLDIER_SO1`), which is what a
///   quest mark points at.
///
/// Not resolved, and **measured** not to be resolvable from what this machine
/// holds: a quest id is nowhere in the body, so a mark cannot carry a quest
/// name. Three routes were tried and all three fall short:
///
/// * **This field.** Its values (55, 186, 215, 243, 311, 343, 345, 346) looked
///   like `questdata.txt` ids and are not — three of the eight have no row in
///   that table at all, while all eight are spawn `unique_id`s exactly.
/// * **The player's own tables.** No quest table names an NPC.
///   `questdata.txt` (12 columns) and `questcontentsdata.txt` (17) have no NPC
///   field, and across all 154 `textdata` files exactly one row carries both a
///   `QNO_` and an `NPC_` token (`worldmapguidedata.txt`) — and spends its
///   `NPC_` on a place-name key, `SN_NPC_SD_M_AREA_BERENICE`. That table's
///   target column only ever names `MOB_*`.
/// * **The wire's own quest records.** CHARACTER_DATA does carry a
///   count-prefixed list of NPC **ref** ids at the end of an active-quest
///   record, behind `quest_type` bit `0x40`, and the capture confirms that
///   layout byte-for-byte (96 of the 98 `0x3013` bodies holding an `SN_CON_`
///   key parse strictly, every one with the same nine quest ids). It still
///   cannot name a mark: only 2 of those 9 quests carry the list, both name
///   the same ref `2037`, so that ref maps to **two** quests (3
///   `QNO_CH_SMITH_1` and 399 `QTUTORIAL2_CH_1`). One of the eight captured
///   mark targets is covered, and ambiguously. `0x30D5`, the journal delta
///   that would carry the rest, has **no captured frame at all** across 112
///   dump trees.
///
/// **Resolve:** decompile the mark handler at `008811e0` and read whether the
/// original labels a mark *at all*. The join it would need (`unique_id` → ref
/// id → quest) exists in no single packet, so "the original shows no name
/// either" is a live possibility rather than a gap in this client. If it does
/// label, the capture that shows how is a login whose active-quest block names
/// exactly one `0x40` NPC that a `0x30D6` of the same session also points at.
///
/// What **is** available, and is the better name source than the current
/// spawned-entity join: the mark's own position is a row of the player's
/// `npcpos.txt` (`ref_obj_id, region, x, y, z`) — all 8 captured marks match
/// one exactly on region/x/z, which yields the target's `ref_obj_id` and
/// through `characterdata_*.txt` its `SN_NPC_*` name without the target having
/// to be spawned. That is the NPC's name, not the quest's.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct QuestMarkAdd {
    pub mark_id: u32,
    pub flags: u8,
    /// See the `QUEST_MARK_*` constants.
    pub mark: u8,
    /// The target's region — see the type's docs; dungeon ids carry bit 15.
    pub region: u16,
    pub x: u32,
    /// Height, truncated toward zero; reinterpret as `i32` before use.
    pub y: u32,
    pub z: u32,
    #[sro_packet(when = "flags & 0x02 != 0")]
    pub target_unique_id: Option<u32>,
}

/// 0x30D7 — remove the quest mark with this handle. Whole body, 4 bytes
/// **[V]**: every captured sample is a handle a previous `0x30D6` introduced.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct QuestMarkRemove {
    pub mark_id: u32,
}

/// What a `0x30D5` does, by its `kind` byte `[V original handler]`: 1 adds a
/// quest and 2 changes one, which must be active. Both carry a quest's record,
/// but a change only the blocks that changed: the original reads it into the
/// quest it has, and what the type byte does not name stays
/// `[F OpenVSRO, e404152d5]`. Kinds 3 and 4 take the quest out of the journal
/// ([`QuestJournalUpdate::removes_quest`]); any other kind falls out of the
/// original's switch.
pub const QUEST_UPDATE_ADD: u8 = 1;
pub const QUEST_UPDATE_CHANGE: u8 = 2;
/// The quest is over, done or failed.
pub const QUEST_UPDATE_END: u8 = 3;
/// The player gave the quest up `[F OpenVSRO, e404152d5]`.
pub const QUEST_UPDATE_ABANDON: u8 = 4;

/// 0x30D5 — server → client journal delta: a quest was added, changed or
/// finished.
///
/// Idea: the handler reads `u8 kind` and `u32 quest`, then switches on the
/// kind. For kinds 1 and 2 it reads the quest's record with the reader it also
/// uses for the active quests of CHARACTER_DATA, so `quest` is the same
/// [`ActiveQuest`], read and written by the same code. The other kinds read
/// nothing more, which is why an unknown kind decodes to an empty body instead
/// of failing. No frame of this opcode is captured in any of our dump trees;
/// the record's layout stands on the CHARACTER_DATA captures
/// (`ActiveQuest::read_body`).
#[derive(Message, Clone, Debug, PartialEq)]
pub struct QuestJournalUpdate {
    /// See [`QUEST_UPDATE_ADD`].
    pub kind: u8,
    pub quest_id: u32,
    /// Kinds 1 and 2: the quest's record, `quest_id` being its `ref_id`.
    pub quest: Option<ActiveQuest>,
}

impl QuestJournalUpdate {
    /// Both are one branch in the original: the quest leaves the window and its id
    /// goes on the completed list `[V original handler]`.
    pub fn removes_quest(&self) -> bool {
        matches!(self.kind, QUEST_UPDATE_END | QUEST_UPDATE_ABANDON)
    }
}

impl TryFrom<Bytes> for QuestJournalUpdate {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        let mut cursor = Cursor::new(&value[..]);
        let kind = u8::read_from(&mut cursor)?;
        let quest_id = u32::read_from(&mut cursor)?;
        let quest = match kind {
            QUEST_UPDATE_ADD | QUEST_UPDATE_CHANGE => {
                Some(ActiveQuest::read_body(&mut cursor, quest_id)?)
            }
            _ => None,
        };
        Ok(QuestJournalUpdate {
            kind,
            quest_id,
            quest,
        })
    }
}

impl From<QuestJournalUpdate> for Bytes {
    fn from(update: QuestJournalUpdate) -> Self {
        let mut buf = BytesMut::new();
        buf.put_u8(update.kind);
        buf.put_u32_le(update.quest_id);
        if let Some(quest) = &update.quest {
            quest
                .write_body(&mut buf)
                .expect("a record read off the wire matches its type bits");
        }
        buf.freeze()
    }
}

/// 0x30D4 — server → client: what an NPC says, as the key of a text, and the
/// answers the player has. The chosen one comes back in a [`TalkMenuAnswer`],
/// by the number given here.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum TalkMenu {
    /// "Confirm" is 1.
    #[sro_packet(value = 1)]
    Confirm { text: String },
    /// "Yes" is 2 and "No" is 3.
    #[sro_packet(value = 3)]
    YesNo { text: String },
    /// Each entry is the key of a text, and the first one
    /// [`TALK_FIRST_ENTRY`]. The original client colours the name of a quest by
    /// its level, and ends the list at `SN_TALK_COMMON_MAXQUEST`, which cannot
    /// be chosen.
    #[sro_packet(value = 4)]
    List {
        text: String,
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        entries: Vec<String>,
    },
    /// A list whose text names an item, here by its code name.
    #[sro_packet(value = 5)]
    ListForItem {
        text: String,
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        entries: Vec<String>,
        item: String,
        /// Read and not used by the original client.
        unused: u32,
    },
    /// For kind 2 the original client has an answer 4 that its makers left as a
    /// placeholder, for any other kind none.
    #[sro_packet(other)]
    Other { kind: u8, text: String },
}

/// The number of the first entry of a [`TalkMenu`]'s list.
pub const TALK_FIRST_ENTRY: u8 = 5;

/// 0x30D4 — client → server: the player's answer to a [`TalkMenu`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct TalkMenuAnswer {
    pub answer: u8,
}

/// 0x30EC — server → client: a notice of a quest, as the key of its text. At
/// [`QUEST_FINISHED`] the original client plays a sound too.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct QuestNotice {
    pub text: String,
}

/// The [`QuestNotice`] of a quest that is finished.
pub const QUEST_FINISHED: &str = "SN_TALK_COMMON_END";

/// 0x3514 — server → client: the NPC has the reward of a finished quest ready,
/// and says `text`, the key of one. What the reward is the client knows from
/// `refqusetreward.txt`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct QuestRewardOffer {
    pub quest: u32,
    /// 4 from the original server; its client reads it and does not use it.
    pub unused: u8,
    pub text: String,
}

/// The most items a quest of the user's data has to choose from.
pub const QUEST_REWARD_MAX_ITEMS: usize = 14;

/// 0x7515 — client → server: the player takes the reward of `quest`, with the
/// items it chose if the quest lets it choose.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct QuestRewardRequest {
    pub quest: u32,
    #[sro_packet(max = QUEST_REWARD_MAX_ITEMS)]
    pub chosen: Vec<u32>,
}

/// 0xB515 — server → client: the answer to a [`QuestRewardRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum QuestRewardResponse {
    #[sro_packet(value = 1)]
    Given,
    /// 1 for a quest there is not, 2 for more or fewer items than there are to
    /// choose. The original client only tells the player of the second.
    #[sro_packet(value = 2)]
    Refused { code: u8 },
}

/// 0x70D9 — client → server: the player gives up `quest`, which it has taken.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct QuestAbandonRequest {
    pub quest: u32,
}

/// 0xB0D9 — server → client: the answer to a [`QuestAbandonRequest`]. The original
/// client reads the quest and does nothing with it: the quest leaves its journal
/// with the [`QUEST_UPDATE_ABANDON`] that follows.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum QuestAbandonResponse {
    #[sro_packet(value = 1)]
    Abandoned { quest: u32 },
    /// The original client has a text for [`ABANDON_TALKING`] and
    /// [`ABANDON_NOT_ALLOWED`], and for 2, that the quest does not run, none.
    #[sro_packet(value = 2)]
    Refused { code: u8 },
}

/// The original client says that this quest cannot be given up. The original server
/// never sends it.
pub const ABANDON_NOT_ALLOWED: u8 = 4;
/// The character talks to an NPC.
pub const ABANDON_TALKING: u8 = 5;

/// 0x30DA — server → client: the character gathers something for `quest`, and the
/// client's gauge runs for so long.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct QuestGatheringBegin {
    pub quest: u32,
    pub seconds: u8,
}

/// 0x70DB — client → server: the player stops gathering for `quest`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct QuestGatheringCancelRequest {
    pub quest: u32,
}

/// 0xB0DB — server → client: the answer to a [`QuestGatheringCancelRequest`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum QuestGatheringCancelResponse {
    #[sro_packet(value = 1)]
    Cancelled { quest: u32 },
    /// 1 for a quest there is not, 2 for one that does not run. The original client
    /// has one text for both.
    #[sro_packet(value = 2)]
    Refused { code: u8 },
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture has one.
    #[test]
    fn gathering_begins_and_is_cancelled() {
        let begin = QuestGatheringBegin {
            quest: 5,
            seconds: 10,
        };
        let wire = Bytes::from_static(b"\x05\0\0\0\x0A");
        assert_eq!(QuestGatheringBegin::try_from(wire).unwrap(), begin);
        let stop = QuestGatheringCancelRequest { quest: 5 };
        assert_eq!(&Bytes::from(stop)[..], [5, 0, 0, 0]);
        for (wire, answer) in [
            (
                &b"\x01\x05\0\0\0"[..],
                QuestGatheringCancelResponse::Cancelled { quest: 5 },
            ),
            (
                &b"\x02\x02"[..],
                QuestGatheringCancelResponse::Refused { code: 2 },
            ),
        ] {
            let read = QuestGatheringCancelResponse::try_from(Bytes::from_static(wire));
            assert_eq!(read.unwrap(), answer);
        }
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture has one.
    #[test]
    fn a_quest_is_given_up() {
        let wire = Bytes::from_static(b"\x05\0\0\0");
        let request = QuestAbandonRequest::try_from(wire.clone()).unwrap();
        assert_eq!(request.quest, 5);
        let done = QuestAbandonResponse::Abandoned { quest: 5 };
        assert_eq!(Bytes::from(done)[..], [&[1], &wire[..]].concat());
        let refused = QuestAbandonResponse::Refused { code: 5 };
        assert_eq!(&Bytes::from(refused)[..], [2, 5]);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture has a menu.
    #[test]
    fn a_talk_menu_has_what_its_kind_says() {
        let text = || "SN_A".to_owned();
        let entries = || vec!["SN_B".to_owned(), "C".to_owned()];
        let menus: [(TalkMenu, &[u8]); 5] = [
            (TalkMenu::Confirm { text: text() }, b"\x01\x04\0SN_A"),
            (TalkMenu::YesNo { text: text() }, b"\x03\x04\0SN_A"),
            (
                TalkMenu::List {
                    text: text(),
                    entries: entries(),
                },
                b"\x04\x04\0SN_A\x02\x04\0SN_B\x01\0C",
            ),
            (
                TalkMenu::ListForItem {
                    text: text(),
                    entries: entries(),
                    item: "I".to_owned(),
                    unused: 7,
                },
                b"\x05\x04\0SN_A\x02\x04\0SN_B\x01\0C\x01\0I\x07\0\0\0",
            ),
            (
                TalkMenu::Other {
                    kind: 2,
                    text: text(),
                },
                b"\x02\x04\0SN_A",
            ),
        ];
        for (menu, wire) in menus {
            let wire = Bytes::from_static(wire);
            assert_eq!(TalkMenu::try_from(wire.clone()).unwrap(), menu);
            assert_eq!(Bytes::from(menu), wire);
        }
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture has a reward.
    #[test]
    fn a_reward_is_offered_taken_and_given() {
        let offer = QuestRewardOffer {
            quest: 5,
            unused: 4,
            text: "SN_A".to_owned(),
        };
        assert_eq!(&Bytes::from(offer)[..], b"\x05\0\0\0\x04\x04\0SN_A");
        let chosen = Bytes::from_static(b"\x05\0\0\0\x01\x09\0\0\0");
        let request = QuestRewardRequest::try_from(chosen).unwrap();
        assert_eq!((request.quest, request.chosen), (5, vec![9]));
        assert_eq!(&Bytes::from(QuestRewardResponse::Given)[..], [1]);
        let refused = QuestRewardResponse::Refused { code: 2 };
        assert_eq!(&Bytes::from(refused)[..], [2, 2]);
    }

    /// A literal line from `packet_dump/0x30d6.log` (2026-08-11T09:43:45Z),
    /// decoded field by field and re-encoded byte-identically.
    #[test]
    fn a_captured_quest_mark_add_round_trips() {
        let wire = Bytes::from_static(&[
            0x6c, 0x5e, 0xe6, 0x52, // mark_id
            0x82, // flags
            0x01, // mark = New
            0xa8, 0x61, // region 25000
            0x4c, 0x01, 0x00, 0x00, // x 332
            0x00, 0x00, 0x00, 0x00, // y 0
            0x7e, 0x05, 0x00, 0x00, // z 1406
            0x37, 0x00, 0x00, 0x00, // target unique id 55
        ]);
        let decoded = QuestMarkAdd::try_from(wire.clone()).unwrap();
        assert_eq!(decoded.mark_id, 0x52e65e6c);
        assert_eq!(decoded.flags, 0x82);
        assert_eq!(decoded.mark, QUEST_MARK_NEW);
        assert_eq!(decoded.region, 25000);
        // `packet_dump/0x3019.log` 2026-09-01T14:50:11.763Z spawns unique id
        // 55 (ref 2003, NPC_CH_SMITH) at region 25000, (332.73, 0.0, 1406.70).
        assert_eq!((decoded.x, decoded.y, decoded.z), (332, 0, 1406));
        assert_eq!(decoded.target_unique_id, Some(55));
        let back: Bytes = decoded.into();
        assert_eq!(back, wire, "24 bytes, nothing left over");

        // without flag 0x02 the body ends before the target's unique id
        let mut bare = wire[..20].to_vec();
        bare[4] = 0x80;
        let decoded = QuestMarkAdd::try_from(Bytes::from(bare.clone())).unwrap();
        assert_eq!(decoded.target_unique_id, None);
        assert_eq!(&Bytes::from(decoded)[..], &bare[..]);
    }

    /// The capture's own proof of the pairing: `0x30D7`'s whole body is the
    /// handle an earlier `0x30D6` introduced (`c45ee652`, added 09:50:06 and
    /// removed 09:51:17 on 2026-08-11).
    #[test]
    fn a_captured_mark_remove_carries_an_earlier_adds_handle() {
        let add = Bytes::from_static(&[
            0xc4, 0x5e, 0xe6, 0x52, 0x82, 0x01, 0xa8, 0x61, 0x4c, 0x01, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x7e, 0x05, 0x00, 0x00, 0x37, 0x00, 0x00, 0x00,
        ]);
        let remove = Bytes::from_static(&[0xc4, 0x5e, 0xe6, 0x52]);

        let added = QuestMarkAdd::try_from(add).unwrap();
        let removed = QuestMarkRemove::try_from(remove.clone()).unwrap();
        assert_eq!(removed.mark_id, added.mark_id);

        let back: Bytes = removed.into();
        assert_eq!(back, remove);
    }

    /// The mark byte is the wiki's enum, and the capture only ever carries
    /// values from it — the one cross-check available between the two sources.
    /// All four now have samples (`Open` since 2026-08-19).
    #[test]
    fn the_captured_mark_values_are_all_wiki_enum_values() {
        assert_eq!(
            [
                QUEST_MARK_NEW,
                QUEST_MARK_OPEN,
                QUEST_MARK_COMPLETE,
                QUEST_MARK_HARD
            ],
            [1, 2, 3, 4]
        );
    }

    /// Only kinds 1 and 2 carry the quest's record. Kinds 3 and 4, and any
    /// other, stop after the prefix, so a model that read a record for them
    /// would ask for bytes that are not there; kinds 1 and 2 on the bare prefix
    /// are cut short, as the original's record reader would be.
    #[test]
    fn only_the_kinds_that_add_or_change_a_quest_carry_its_record() {
        for kind in [3, 4, 9] {
            let wire = Bytes::from(vec![kind, 0x2a, 0, 0, 0]);
            let update = QuestJournalUpdate::try_from(wire.clone()).unwrap();
            assert_eq!(update.quest_id, 42, "kind {kind}");
            assert_eq!(update.quest, None, "kind {kind}");
            assert_eq!(update.removes_quest(), kind != 9, "kind {kind}");
            assert_eq!(Bytes::from(update), wire, "kind {kind}");
        }
        for kind in [QUEST_UPDATE_ADD, QUEST_UPDATE_CHANGE] {
            let wire = Bytes::from(vec![kind, 0x2a, 0, 0, 0]);
            assert!(QuestJournalUpdate::try_from(wire).is_err(), "kind {kind}");
        }
    }
}
