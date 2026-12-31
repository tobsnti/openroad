//! `itemdata_*.txt`: one row per item, keyed by its ref id. Shared by the
//! client and the server (decision 0017 of the studio); the Bevy asset derive
//! is behind the `bevy` feature, as for `characterdata`.
//!
//! `dead_code` is allowed module-wide: the module models a file format, and
//! parts of it have no consumer yet.
#![allow(dead_code)]
#[cfg(feature = "bevy")]
use bevy::asset::Asset;
#[cfg(feature = "bevy")]
use bevy::prelude::TypePath;
use std::collections::HashMap;
use std::ops::{Deref, RangeInclusive};
use std::time::Duration;

use packets::agent::character_data::{ItemClass, ItemClassResolver};
use packets::agent::consignment::consignment_terms::{Terms, COMMON};

use crate::{LoadError, Row, Table};

/// What equipment is taken apart with, the game's Destroyer Rondo.
pub const RONDO: &str = "ITEM_ETC_ARCHEMY_RONDO_02";
/// What alchemy material is taken apart with, the game's Void Rondo.
pub const VOID_RONDO: &str = "ITEM_ETC_ARCHEMY_RONDO_01";

#[cfg_attr(feature = "bevy", derive(Asset, TypePath))]
#[derive(Debug, Clone)]
pub struct ItemData(pub HashMap<i32, ItemDataRow>);

impl ItemData {
    /// One `itemdata_*.txt` shard, keyed by the id column.
    pub fn parse_shard(content: &str) -> Result<Self, LoadError> {
        let rows = Table::<ItemDataRow>::parse(content)?.into_rows();
        Ok(Self(
            rows.into_iter().map(|row| (row.id as i32, row)).collect(),
        ))
    }
}

/// An item's class, read from its type ids, for the readers and writers in
/// `packets` that pick an item record's shape by it (0x3013's inventory, a
/// pickup): one mapping for the client and the server.
impl ItemClassResolver for ItemData {
    fn item_class(&self, ref_id: u32) -> ItemClass {
        let row = i32::try_from(ref_id).ok().and_then(|id| self.get(&id));
        match row.and_then(|row| row.type_ids()) {
            Some((3, 1, _, _)) => ItemClass::Equipment,
            Some((3, 2, tid3, tid4)) => ItemClass::Container { tid3, tid4 },
            Some((3, 3, tid3, tid4)) => ItemClass::Expendable { tid3, tid4 },
            _ => ItemClass::Unknown,
        }
    }
}

/// One row of an `itemdata_*.txt` shard: the columns the game reads,
/// named once here.
#[derive(Debug, Clone, Row)]
#[row(
    files = [
        "itemdata_5000.txt",
        "itemdata_10000.txt",
        "itemdata_15000.txt",
        "itemdata_20000.txt",
        "itemdata_25000.txt",
        "itemdata_30000.txt",
        "itemdata_35000.txt",
        "itemdata_40000.txt",
        "itemdata_45000.txt"
    ],
    columns = 161
)]
pub struct ItemDataRow {
    #[row(skip = 1, key)]
    id: u32,
    code_name: String,
    #[row(skip = 2)]
    name_str_id: String,
    /// 1 = the item is sold in the item mall.
    #[row(skip = 1)]
    cash: u8,
    #[row(skip = 1)]
    type_ids: [u32; 4],
    /// RefObjCommon DecayTime: how long the item lies on the ground, in ms.
    decay_time: u32,
    country: u32,
    rarity: u8,
    /// 1 = players may trade the item with each other.
    can_trade: u8,
    /// 1 = the item may be sold to NPCs (0 on quest/mall items).
    can_sell: u8,
    /// Bits for where the item may be put.
    #[row(skip = 1)]
    can_borrow: u8,
    /// Bits for who may drop the item.
    can_drop: u8,
    /// 1 = the item can be picked up from the ground.
    can_pick: u8,
    /// 1 = an NPC repairs the item.
    can_repair: u8,
    /// 1 = even when it is broken.
    can_revive: u8,
    /// 0 = nobody can use the item.
    can_use: u8,
    /// RefObjCommon `Price`: the authored buy price the price-policy table mirrors.
    #[row(skip = 1)]
    price: u64,
    /// Full repair cost (authored; the confirm dialog prorates it by lost
    /// durability — an estimate, the server's deduction is authoritative).
    cost_repair: u64,
    /// What a broken item costs on top.
    cost_revive: u64,
    /// What storing one piece costs.
    #[row(skip = 1)]
    keeping_fee: u64,
    /// NPC sell value per unit (authored, e.g. sword 890 buy → 427 sell;
    /// col 26 `Price` is the BUY price the price-policy table mirrors).
    sell_price: u64,
    /// Four pairs of a kind and the least level of it, see
    /// [`ItemDataRow::requirements`]. An unused pair has the kind -1.
    requirements: [i32; 8],
    #[row(skip = 12)]
    resource_path: String,
    drop_resource_path: String,
    icon_path: String,
    #[row(skip = 2)]
    max_stack: u32,
    /// Required sex: 0 = woman, 1 = man, 2 = universal (weapons/shields).
    gender: u8,
    #[row(skip = 2)]
    item_class: u32,
    /// The set it is a piece of, 0 for none.
    set_id: u32,
    /// The white-stat bounds and `Range` (col 94), columns 63..=117: see
    /// [`StatRange`] and [`ItemDataRow::attack_reach`].
    stats: [f32; 55],
    /// RefItemData `Param<n>` / `Desc<n>_128`, the 20 pairs at 118..=157, in
    /// column order: `Param<n>` at `2 * (n - 1)`, its description after it.
    ///
    /// On COS summon items: Param1 = rent duration in minutes
    /// (0/-1 = permanent), Desc1_128 = the summoned character's code name
    /// (`ITEM_COS_T_HORSE1` → `COS_T_HORSE1`). Corpus-verified 2026-08-14,
    /// docs/re/systems/mount.md / pet-pick-cos.md.
    ///
    /// Desc2_128: on laddered mount scrolls the comma-separated level-tier
    /// list (`COS_C_OSTRICH` scroll → `5,10,20,...,120`).
    param_pairs: [String; 40],

    /// How many blue values it can have [F OpenVSRO, 3fd41c714].
    pub most_magic_options: u8,
    /// `ChildItemCount`: 1 on a dress of the avatar that takes wings or the like
    /// [F OpenVSRO, e404152d5].
    pub child_item_count: u8,
}

/// The column of `ItemDataRow::stats[0]`.
const FIRST_STAT_COLUMN: usize = 63;

/// The kinds of a requirement that are the level of a trader, a thief and a hunter.
const JOB_KINDS: RangeInclusive<u32> = 2..=4;

/// A text column trimmed, `None` when empty or the `xxx` / `0` placeholder.
fn authored(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty() && value != "xxx" && value != "0").then_some(value)
}

/// The three Seal grades of v1.188's `ItemRare.txt`, ascending.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SealTier {
    Star,
    Moon,
    Sun,
}

impl SealTier {
    /// The grade's display name, as the tooltip footer prints it.
    pub fn label(self) -> &'static str {
        match self {
            SealTier::Star => "Seal of Star",
            SealTier::Moon => "Seal of Moon",
            SealTier::Sun => "Seal of Sun",
        }
    }
}

/// A `(lower, upper)` white-stat column pair of RefItemData. The actual value
/// on a concrete item lies between the two bounds, selected by the roll in its
/// `variance` ([`ItemDataRow::white_values`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum StatRange {
    Durability, // 63/64
    Defense,    // 65/66 (PD, armor & shield physical defense)
    Evasion,    // 68/69 (ER, armor parry rate)
    MagDefense, // 76/77 (MD, armor & shield magical defense)
    // Weapon-only stat columns.
    PhyAtkMin,       // 95/96
    PhyAtkMax,       // 97/98
    MagAtkMin,       // 100/101
    MagAtkMax,       // 102/103
    PhyReinforceMin, // 105/106 (weapon phys reinforce range, value / 10 = %)
    PhyReinforceMax, // 107/108
    MagReinforceMin, // 109/110 (weapon mag reinforce range)
    MagReinforceMax, // 111/112
    AttackRate,      // 113/114 (hit rate)
    Critical,        // 116/117
    // Armor / shield stat columns (weapon columns above are zero for these).
    BlockRate,         // 74/75 (shield block rate)
    ArmorPhyReinforce, // 82/83 (single lo/hi, value / 10 = %)
    ArmorMagReinforce, // 84/85 (single lo/hi, value / 10 = %)
    // Accessory stat columns (earring/necklace/ring): absorption percentages.
    PhyAbsorb, // 71/72 (single lo/hi, %)
    MagAbsorb, // 79/80 (single lo/hi, %)
}

impl StatRange {
    fn columns(self) -> (usize, usize) {
        match self {
            StatRange::Durability => (63, 64),
            StatRange::Defense => (65, 66),
            StatRange::Evasion => (68, 69),
            StatRange::MagDefense => (76, 77),
            StatRange::PhyAtkMin => (95, 96),
            StatRange::PhyAtkMax => (97, 98),
            StatRange::MagAtkMin => (100, 101),
            StatRange::MagAtkMax => (102, 103),
            StatRange::PhyReinforceMin => (105, 106),
            StatRange::PhyReinforceMax => (107, 108),
            StatRange::MagReinforceMin => (109, 110),
            StatRange::MagReinforceMax => (111, 112),
            StatRange::AttackRate => (113, 114),
            StatRange::Critical => (116, 117),
            StatRange::BlockRate => (74, 75),
            StatRange::ArmorPhyReinforce => (82, 83),
            StatRange::ArmorMagReinforce => (84, 85),
            StatRange::PhyAbsorb => (71, 72),
            StatRange::MagAbsorb => (79, 80),
        }
    }

    /// The column of what each plus adds, `None` for a stat no plus raises. The
    /// least and the most of an attack share theirs.
    fn growth_column(self) -> Option<usize> {
        match self {
            StatRange::Defense => Some(67),
            StatRange::Evasion => Some(70),
            StatRange::PhyAbsorb => Some(73),
            StatRange::MagDefense => Some(78),
            StatRange::MagAbsorb => Some(81),
            StatRange::PhyAtkMin | StatRange::PhyAtkMax => Some(99),
            StatRange::MagAtkMin | StatRange::MagAtkMax => Some(104),
            StatRange::AttackRate => Some(115),
            _ => None,
        }
    }
}

/// A white value of a kind of equipment: the stats that one roll moves, and how
/// the attribute stones that change it call it.
pub struct WhiteValue {
    pub stone: &'static str,
    pub stats: &'static [StatRange],
}

const fn white(stone: &'static str, stats: &'static [StatRange]) -> WhiteValue {
    WhiteValue { stone, stats }
}

const DURABILITY: WhiteValue = white("NATTR_DUR", &[StatRange::Durability]);
const PHY_REINFORCE: WhiteValue = white("NATTR_PDSTR", &[StatRange::ArmorPhyReinforce]);
const MAG_REINFORCE: WhiteValue = white("NATTR_MDINT", &[StatRange::ArmorMagReinforce]);
const PHY_DEFENSE: WhiteValue = white("NATTR_PD", &[StatRange::Defense]);
const MAG_DEFENSE: WhiteValue = white("NATTR_MD", &[StatRange::MagDefense]);

/// The white values of a kind in the order of their rolls
/// [F OpenVSRO, e404152d5].
const WEAPON: &[WhiteValue] = &[
    DURABILITY,
    white(
        "NATTR_PASTR",
        &[StatRange::PhyReinforceMin, StatRange::PhyReinforceMax],
    ),
    white(
        "NATTR_MAINT",
        &[StatRange::MagReinforceMin, StatRange::MagReinforceMax],
    ),
    white("NATTR_HR", &[StatRange::AttackRate]),
    white("NATTR_PA", &[StatRange::PhyAtkMin, StatRange::PhyAtkMax]),
    white("NATTR_MA", &[StatRange::MagAtkMin, StatRange::MagAtkMax]),
    white("NATTR_CRITICAL", &[StatRange::Critical]),
];
const SHIELD: &[WhiteValue] = &[
    DURABILITY,
    PHY_REINFORCE,
    MAG_REINFORCE,
    white("NATTR_BR", &[StatRange::BlockRate]),
    PHY_DEFENSE,
    MAG_DEFENSE,
];
const ARMOR: &[WhiteValue] = &[
    DURABILITY,
    PHY_REINFORCE,
    MAG_REINFORCE,
    PHY_DEFENSE,
    MAG_DEFENSE,
    white("NATTR_ER", &[StatRange::Evasion]),
];
const ACCESSORY: &[WhiteValue] = &[
    white("NATTR_PAR", &[StatRange::PhyAbsorb]),
    white("NATTR_MAR", &[StatRange::MagAbsorb]),
];

/// What cannot be used again for a while after an item was used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Waiting {
    /// Every item with these type ids.
    Kind((u32, u32, u32, u32)),
    /// Every item of this group (`COOLTIME`).
    Group(u8),
    /// The item with this ref id alone.
    Item(u32),
}

/// The highest a roll gets: it has five bits of the `variance` of an item, the
/// first roll the lowest.
pub const HIGHEST_ROLL: u8 = 31;

/// The roll at `place` in `variance`.
fn roll_at(variance: u64, place: usize) -> u8 {
    (variance >> (5 * place)) as u8 & HIGHEST_ROLL
}

/// `variance` with `roll` at `place`.
pub fn with_roll(variance: u64, place: usize, roll: u8) -> u64 {
    let at = 5 * place;
    variance & !(u64::from(HIGHEST_ROLL) << at) | u64::from(roll) << at
}

impl Deref for ItemData {
    type Target = HashMap<i32, ItemDataRow>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl ItemDataRow {
    /// Some items have no 3d resource (path is empty or a placeholder like
    /// "xxx"), in which case there is nothing to render.
    pub fn resource_path(&self) -> Option<String> {
        self.resource_paths().next()
    }

    /// The model of a piece of a set while all of the set is worn, if it has another one then
    /// [F OpenVSRO, e404152d5].
    pub fn full_set_path(&self) -> Option<String> {
        self.resource_paths().nth(1)
    }

    fn resource_paths(&self) -> impl Iterator<Item = String> + '_ {
        self.resource_path.split(',').filter_map(Self::bsr_path)
    }

    /// The set it is a piece of, in `refsetitemgroup.txt`.
    pub fn set_id(&self) -> Option<u32> {
        (self.set_id != 0).then_some(self.set_id)
    }

    /// The ground-drop model (column 53): gold piles use the money models,
    /// everything else a per-category drop bag — distinct from the inventory
    /// model in [`Self::resource_path`], which is "xxx" for etc items.
    pub fn drop_resource_path(&self) -> Option<String> {
        Self::bsr_path(&self.drop_resource_path)
    }

    /// Some items have no 3d resource (path is empty or a placeholder like
    /// "xxx"), in which case there is nothing to render.
    fn bsr_path(path: &str) -> Option<String> {
        if path.is_empty() || path == "xxx" {
            return None;
        }
        Some(format!("data://res/{}", path.replace("\\", "/")))
    }

    pub fn code_name(&self) -> &String {
        &self.code_name
    }

    /// The `MATTR_*` option an alchemy magic stone grants, from the generic
    /// `Desc1` column the stones use for it. Measured over the player's 468
    /// alchemy stone rows: the 300 magic stones (`TID 3/3/11/1`) name their
    /// attribute here, while the 168 attribute stones (`3/3/11/2`) carry an
    /// elemental `NATTR_*` in the same column and are a different mechanic —
    /// hence the `MATTR_` test rather than a TID test.
    pub fn magic_stone_attribute(&self) -> Option<&str> {
        self.param_desc(1)
            .filter(|value| value.starts_with("MATTR_"))
    }

    /// A white-stat column (63..=117) by its column number.
    fn stat(&self, column: usize) -> f32 {
        self.stats[column - FIRST_STAT_COLUMN]
    }

    /// RefObjCommon `Price` (col 26), the authored buy price.
    pub fn price(&self) -> u64 {
        self.price
    }

    /// How much [`RONDO`] it takes to take this equipment apart: one for this much of
    /// its price, begun or full [F OpenVSRO, e404152d5].
    pub fn rondo(&self) -> u64 {
        self.price / 20_000 + 1
    }

    /// How much [`VOID_RONDO`] it takes to take one piece of this material apart, by its
    /// price as well [F OpenVSRO, e404152d5].
    pub fn void_rondo(&self) -> u64 {
        self.price / 1_000 + 1
    }

    /// UI icon of the item as an asset path (`media://icon/...`), or `None`
    /// when the column is empty or a placeholder.
    pub fn icon_path(&self) -> Option<String> {
        authored(&self.icon_path).map(|path| crate::media_path(&format!("icon/{path}")))
    }

    /// Key of the item's display name in the textdata name tables (`SN_*`).
    pub fn name_key(&self) -> Option<&str> {
        authored(&self.name_str_id)
    }

    /// Level required to use/equip the item (`None` when unrestricted).
    pub fn required_level(&self) -> Option<u32> {
        u32::try_from(self.requirements[1])
            .ok()
            .filter(|level| *level > 0)
    }

    /// What wearing the item takes of anybody: pairs of a kind and the least
    /// level of it. Kind 1 is the character's level, and 0x201 to 0x206 are the
    /// ids of the European masteries. What a suit takes besides is
    /// [`Self::job_level`].
    pub fn requirements(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        let pairs = self.requirement_pairs();
        pairs.filter(|(kind, _)| !JOB_KINDS.contains(kind))
    }

    /// The least level of its job that a suit takes, behind whose suit it is as
    /// in [`Self::suit`] [F OpenVSRO, e404152d5]. Nothing else takes one.
    pub fn job_level(&self) -> Option<(u8, u32)> {
        let mut pairs = self.requirement_pairs();
        let (kind, level) = pairs.find(|(kind, _)| JOB_KINDS.contains(kind))?;
        Some((kind as u8 - 1, level))
    }

    fn requirement_pairs(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.requirements.chunks_exact(2).filter_map(|pair| {
            let kind = u32::try_from(pair[0]).ok().filter(|kind| *kind > 0)?;
            Some((kind, u32::try_from(pair[1]).ok()?))
        })
    }

    /// Whether the item is a weapon that takes both hands. Bows and crossbows
    /// do.
    pub fn is_two_handed(&self) -> bool {
        self.stat(93) == 1.0
    }

    /// The ItemClass column: three classes of equipment are a degree.
    pub fn class(&self) -> u32 {
        self.item_class
    }

    /// The item's degree (1-based tier shown in tooltips), from the ItemClass
    /// column. Only meaningful for equipment.
    pub fn degree(&self) -> Option<u32> {
        let class = self.item_class;
        (class > 0).then(|| class.div_ceil(3))
    }

    /// The grade by which a market is searched for the item: the [degree](Self::degree) of
    /// equipment, and of anything else the ItemClass column as it is. The code names of the
    /// alchemy stones and tablets end in it, `ITEM_ETC_ARCHEMY_MAGICSTONE_STR_07` in class 7.
    pub fn grade(&self) -> Option<u32> {
        match self.type_ids {
            [3, 1, ..] => self.degree(),
            _ => (self.item_class > 0).then_some(self.item_class),
        }
    }

    /// How long the item lies on the ground once dropped, in milliseconds
    /// (RefObjCommon `DecayTime`), or `None` when the column is zero. 180000 on 12,002 of the user's 12,061 items, gold included; the
    /// vSRO server took a drop nobody picked up away after 179.9 s (median of
    /// 2137) [V capture, peer vSRO].
    pub fn decay_time_ms(&self) -> Option<u32> {
        (self.decay_time > 0).then_some(self.decay_time)
    }

    /// Maximum stack count of the item (1 for unstackables).
    pub fn max_stack(&self) -> Option<u32> {
        Some(self.max_stack)
    }

    /// Authored full repair cost (col 27; sword: 198 = 890 × ~0.22).
    pub fn cost_repair(&self) -> Option<u64> {
        Some(self.cost_repair)
    }

    /// Whether an NPC repairs the item (col 22 `CanRepair`): the user's 7,342
    /// weapons, shields and pieces of armour.
    pub fn can_repair(&self) -> bool {
        self.can_repair != 0
    }

    /// What repairing the item costs on top once it is broken (col 28
    /// `CostRevive`), or `None` if nobody repairs it then (col 23 `CanRevive`).
    pub fn revive_cost(&self) -> Option<u64> {
        (self.can_revive != 0).then_some(self.cost_revive)
    }

    /// Whether the item is one of the item mall (col 7 `CashItem`): 717 of the
    /// user's 12,061 items, of the equipment only avatars.
    pub fn is_cash(&self) -> bool {
        self.cash == 1
    }

    /// What a ticket for the merchant of the consignment (TypeID 3/3/13/19) gives: for how
    /// many seconds it runs (`Param1`), and the terms of `Param2` to `Param4`. The user's
    /// data has one, `ITEM_MALL_OPEN_MARKET_TICKET`: 28 days, 30 goods more, 4 days more for
    /// each of them, and 1 % [F OpenVSRO, e404152d5].
    pub fn consignment_ticket(&self) -> Option<(u32, Terms)> {
        if self.type_ids != [3, 3, 13, 19] {
            return None;
        }
        let param = |n| u32::try_from(self.param(n)?).ok();
        let terms = Terms {
            most_goods: COMMON.most_goods + usize::try_from(param(2)?).ok()?,
            for_sale: COMMON.for_sale + param(3)?,
            percent: param(4)?,
        };
        Some((param(1)?, terms))
    }

    /// Whether players may trade the item with each other (col 16 `CanTrade`):
    /// 10,170 of the user's 12,061 items, and none of the 55 trade goods.
    pub fn can_trade(&self) -> bool {
        self.can_trade == 1
    }

    /// Whether the item may be put into the storage: bit 0x80 of col 19
    /// `CanBorrow`. 1,052 of the user's 12,061 items may not.
    pub fn can_be_stored(&self) -> bool {
        self.can_borrow & 0x80 != 0
    }

    /// Whether the item may be put into the storage of a guild: bit 0x40 of
    /// col 19 `CanBorrow` [F OpenVSRO, 3fd41c714]. 1,949 of the user's 12,061
    /// items may not, 897 of them may go into the storage of an account.
    pub fn can_be_stored_by_guild(&self) -> bool {
        self.can_borrow & 0x40 != 0
    }

    /// Whether the item is for a quest or an event (TypeIDs 3, 3, 9): 694 of the
    /// user's 12,061 items.
    pub fn is_quest_item(&self) -> bool {
        matches!(self.type_ids(), Some((3, 3, 9, _)))
    }

    /// Whether a character may throw the item away: bit 1 of col 20 `CanDrop`,
    /// set on 9,328 of the user's 12,061 items.
    pub fn can_drop(&self) -> bool {
        self.can_drop & 1 != 0
    }

    /// Whether a character may lose the item when it dies: bit 2 of col 20
    /// `CanDrop`, set on 9,241 of the user's 12,061 items, each of which it may
    /// throw away too.
    pub fn falls_at_death(&self) -> bool {
        self.can_drop & 2 != 0
    }

    /// Whether the item can be picked up from the ground (col 21 `CanPick`):
    /// 11,913 of the user's 12,061 items.
    pub fn can_pick(&self) -> bool {
        self.can_pick != 0
    }

    /// Whether the item can be used at all (col 24 `CanUse`): 695 of the user's 12,061
    /// items, eight of the ten fireworks among them.
    pub fn can_be_used(&self) -> bool {
        self.can_use != 0
    }

    /// The rarity its record on the ground names (col 15 `Rarity`): 0 on 7,297
    /// of the user's 12,061 items, 2 or 6 on every Seal entry.
    pub fn rarity(&self) -> u8 {
        self.rarity
    }

    /// What storing one piece costs (col 30 `KeepingFee`).
    pub fn keeping_fee(&self) -> u64 {
        self.keeping_fee
    }

    /// Per-unit NPC sell value (col 31), when the item is sellable at all
    /// (col 17 `CanSell`). Verified against the live archive: 890→427 for
    /// the degree-1 sword, exactly the gold vanilla pays.
    pub fn sell_price(&self) -> Option<u64> {
        (self.can_sell != 0).then_some(self.sell_price)
    }

    /// Whether a store gives the item back to who sold it there: no costume, no pet and no
    /// trade good, and nothing of some quests and events [F OpenVSRO, e404152d5].
    pub fn can_be_bought_back(&self) -> bool {
        const GONE: [&str; 5] = [
            "ITEM_QNO",
            "ITEM_QTUTORIAL",
            "ITEM_QSP",
            "ITEM_QCX",
            "ITEM_ETC_E",
        ];
        let is_gone = matches!(self.type_ids, [3, 1, 13, _] | [3, 2, ..] | [3, 3, 8, _]);
        !is_gone && !GONE.iter().any(|name| self.code_name.starts_with(name))
    }

    /// Origin column: 0 = Chinese, 1 = European (equipment tooltip race line).
    pub fn country(&self) -> Option<u32> {
        Some(self.country)
    }

    /// Required sex for equipment (col 58): `"Woman"` (0) or `"Man"` (1);
    /// `None` for universal items (2 — weapons, shields, accessories) which
    /// carry no sex line in the tooltip.
    pub fn gender(&self) -> Option<&'static str> {
        match self.gender {
            0 => Some("Woman"),
            1 => Some("Man"),
            _ => None,
        }
    }

    /// Whether this is a "rare"/Seal-grade item — a separate itemdata entry
    /// with a `_RARE` code-name suffix (the tooltip colors its name gold).
    pub fn is_rare(&self) -> bool {
        self.code_name().ends_with("_RARE")
    }

    /// Which Seal grade this item carries, from the code-name tier suffix.
    ///
    /// There is **no field for the grade** anywhere: [`Self::rarity`] does not
    /// tell the three apart, and the 0x3013 stream has none
    /// (`docs/formats/textdata-itemdata.md:73-74`). Seal-of-X items are separate
    /// itemdata entries distinguished only by the suffix. This lives here rather
    /// than in the tooltip because two surfaces now need it — the tooltip's
    /// footer line and the inventory slot's glow — and a second copy of the
    /// suffix table is how they would come to disagree about what a given item
    /// is.
    pub fn seal_tier(&self) -> Option<SealTier> {
        if !self.is_rare() {
            return None;
        }
        let code = self.code_name();
        Some(if code.ends_with("_C_RARE") {
            SealTier::Sun
        } else if code.ends_with("_B_RARE") {
            SealTier::Moon
        } else {
            // A bare `_RARE` with no tier letter. All three tiers exist in the
            // v1.188 `ItemRare.txt`, and Star is the ungraded one.
            SealTier::Star
        })
    }

    /// Weapon attack reach in **world units** — col 94 (`Range`) verbatim,
    /// undivided. World units are what every position and distance in the
    /// client is expressed in, so this is the form combat consumes directly.
    ///
    /// Corpus-verified across all 10 `itemdata*.txt`, one value per weapon
    /// class: dagger 3, sword/blade/axe/rod/staff/harp 6, spear/glaive/2h
    /// sword 18, **bow and crossbow 180**. Note these measure reach past the
    /// bodies, not centre to centre — see `EquippedWeapon::engagement_reach`,
    /// which floors them for that reason.
    pub fn attack_reach(&self) -> Option<f32> {
        let range = self.stat(94);
        (range > 0.0).then_some(range)
    }

    /// The same reach in **display units**, which the item tooltip labels "m".
    ///
    /// Defined on top of [`Self::attack_reach`] so the two cannot drift apart:
    /// never multiply this back up to get world units, call `attack_reach`.
    pub fn attack_distance(&self) -> Option<f32> {
        /// A display unit is ten world units (`docs/formats/worldmap.md`:
        /// one region spans 192 du = 1920 world units).
        const WORLD_UNITS_PER_DISPLAY_UNIT: f32 = 10.0;
        Some(self.attack_reach()? / WORLD_UNITS_PER_DISPLAY_UNIT)
    }

    /// A white-stat `(lower, upper)` bound pair, `None` when both are zero
    /// (stat not present on this item).
    pub fn stat_range(&self, stat: StatRange) -> Option<(f32, f32)> {
        let (lo, hi) = stat.columns();
        let bounds = (self.stat(lo), self.stat(hi));
        (bounds != (0.0, 0.0)).then_some(bounds)
    }

    /// What each plus of the item adds to `stat` [F OpenVSRO, 3fd41c714].
    pub fn stat_growth(&self, stat: StatRange) -> f32 {
        stat.growth_column().map_or(0.0, |column| self.stat(column))
    }

    /// The white values a piece of this kind has, in the order of their rolls in
    /// its `variance`. The suits of the jobs and the avatars have none.
    pub fn white_values(&self) -> &'static [WhiteValue] {
        match self.type_ids {
            [3, 1, 6, _] => WEAPON,
            [3, 1, 4, _] => SHIELD,
            [3, 1, 5 | 12, _] => ACCESSORY,
            [3, 1, 1..=3 | 9..=11, _] => ARMOR,
            _ => &[],
        }
    }

    /// The place among [`Self::white_values`] of the one that `stone`, an
    /// attribute stone, gives another roll. `None` if this kind has no such value.
    pub fn rolled_by(&self, stone: &ItemDataRow) -> Option<usize> {
        let name = stone.param_desc(1)?;
        let mut values = self.white_values().iter();
        values.position(|value| value.stone == name)
    }

    /// How far `variance` moves `stat` of this item from its lower to its upper
    /// bound, from 0 to 1, which its tooltip shows as `(+NN%)`. `None` where no
    /// roll does.
    pub fn roll(&self, stat: StatRange, variance: u64) -> Option<f32> {
        let mut values = self.white_values().iter();
        let place = values.position(|value| value.stats.contains(&stat))?;
        Some(f32::from(roll_at(variance, place)) / f32::from(HIGHEST_ROLL))
    }

    /// `stat` of a piece with `variance` and `plus`, `None` as for
    /// [`Self::stat_range`] [F OpenVSRO, e404152d5].
    pub fn stat_value(&self, stat: StatRange, variance: u64, plus: u8) -> Option<f32> {
        let (lower, upper) = self.stat_range(stat)?;
        let rolled = (upper - lower) * self.roll(stat, variance).unwrap_or(0.0);
        Some(lower + (rolled + self.stat_growth(stat) * f32::from(plus)))
    }

    /// The item's SRO type tuple `(TypeID1..4)`; always `Some` since the table
    /// reads whole rows. `TID1 == 3` is the item family; `TID2` splits it into
    /// equipment (1) / summon (2) / expendable (3).
    pub fn type_ids(&self) -> Option<(u32, u32, u32, u32)> {
        let [tid1, tid2, tid3, tid4] = self.type_ids;
        Some((tid1, tid2, tid3, tid4))
    }

    /// Whose suit this item is: 1 a trader's, 2 a thief's, 3 a hunter's
    /// [F OpenVSRO, e404152d5].
    pub fn suit(&self) -> Option<u8> {
        match self.type_ids {
            [3, 1, 7, job @ 1..=3] => Some(job as u8),
            _ => None,
        }
    }

    /// Whether this item is equipment (`TID1/2 == 3/1`: weapons, armor,
    /// accessories, shields). Equipment carries an extra optimization-level byte
    /// in the entity-spawn stream, so the spawn parser branches on this.
    pub fn is_equipment(&self) -> bool {
        matches!(self.type_ids(), Some((3, 1, _, _)))
    }

    /// Whether this item is gold (a money pile). Matched by code name
    /// (`ITEM_ETC_GOLD_*`), which is stable across the pile-size variants.
    pub fn is_gold(&self) -> bool {
        self.code_name().starts_with("ITEM_ETC_GOLD")
    }

    /// A mount/transport summon scroll (`TID == 3/3/3/2`) — the items whose
    /// use (0x704C) summons a rideable COS. Pet summon items are a different
    /// family (`3/2/1/*`, COS-container items) and are out of this predicate.
    pub fn is_cos_summon_scroll(&self) -> bool {
        matches!(self.type_ids(), Some((3, 3, 3, 2)))
    }

    /// Items whose `0x704C` body carries a `u8 targetSlot` — they act on
    /// **another inventory item** rather than on the user or a world entity.
    ///
    /// Six TIDs share the tail (`docs/re/notes/item-use.md` §1.2): COS revive
    /// ("Grass of life", `3,3,1,6`), plus transgender, reinforce, COS
    /// extension, pet helper and nasrun extension under `3,3,13,*`. One
    /// predicate rather than a revive special-case, because the wire shape is
    /// what they have in common.
    ///
    /// For the tail itself see
    /// [`ItemUseRequest::WithSlot`](packets::agent::inventory::ItemUseRequest).
    pub fn needs_target_slot(&self) -> bool {
        matches!(
            self.type_ids(),
            Some((3, 3, 1, 6)) | Some((3, 3, 13, 8 | 11 | 12 | 15 | 16))
        )
    }

    /// The COS revive item specifically ("Grass of life"), the one member of
    /// [`Self::needs_target_slot`] whose target must be a **dead pet's**
    /// summon scroll.
    pub fn is_cos_revive(&self) -> bool {
        matches!(self.type_ids(), Some((3, 3, 1, 6)))
    }

    /// The summoned COS's characterdata code name (`Desc1_128`), or `None`
    /// when the column is blank/`xxx` (non-COS items).
    pub fn cos_code_name(&self) -> Option<&str> {
        self.param_desc(1)
    }

    /// `Param<n>` (1-based) as the raw authored integer. The 20
    /// `(Param<N>, Param<N>_Desc)` pairs sit at fields 118..157, so `Param<n>`
    /// is field `118 + 2*(n - 1)`; `docs/formats/textdata-itemdata.md` stops at
    /// field 94 and does not describe them. On alchemy items they carry the
    /// mechanic.
    pub fn param(&self, n: usize) -> Option<i64> {
        let param = self.param_pairs.get(2 * n.checked_sub(1)?)?;
        param.trim().parse().ok()
    }

    /// The description beside `Param<n>` (1-based), field `119 + 2*(n - 1)`;
    /// `None` when blank or `xxx`. The return scrolls (TypeID 3/3/3/1) name
    /// their kind in `Param3`'s: `RESURRECT` on 9 of the 10 rows of the user's
    /// data, `THIEFDEN` on the thieves' den scroll.
    pub fn param_desc(&self, n: usize) -> Option<&str> {
        authored(self.param_pairs.get(2 * n.checked_sub(1)? + 1)?)
    }

    /// What waits after a use of this item, and for how long; `None` for most items. One of the
    /// params has the milliseconds, and the text beside it names the group,
    /// `COOLTIME:0x000000F0`. In group 0 the item waits alone [F OpenVSRO, e404152d5].
    pub fn reuse_delay(&self) -> Option<(Waiting, Duration)> {
        (1..=20).find_map(|n| {
            let group = self.param_desc(n)?.strip_prefix("COOLTIME:")?.trim();
            let group = u32::from_str_radix(group.strip_prefix("0x")?, 16).ok()? as u8;
            let millis = u64::try_from(self.param(n)?).ok()?;
            let waiting = match group {
                0 => Waiting::Item(self.id),
                group => Waiting::Group(group),
            };
            Some((waiting, Duration::from_millis(millis))).filter(|_| millis > 0)
        })
    }

    /// A return scroll: TypeID 3/3/3/1 with `RESURRECT` beside `Param3`, the
    /// pattern the original GameServer checks [F aegiscore, 076c63663]. It
    /// takes its user to the return point `Param1` ms after use.
    pub fn is_return_scroll(&self) -> bool {
        self.type_ids() == Some((3, 3, 3, 1)) && self.param_desc(3) == Some("RESURRECT")
    }

    /// The scroll to the thieves' den: the TypeID of a return scroll with `THIEFDEN` beside
    /// `Param3`. It takes its user to the gate building whose code name stands beside
    /// `Param4` [F OpenVSRO, e404152d5].
    pub fn den_gate(&self) -> Option<&str> {
        let kind = (self.type_ids(), self.param_desc(3));
        let is_one = kind == (Some((3, 3, 3, 1)), Some("THIEFDEN"));
        self.param_desc(4).filter(|_| is_one)
    }

    // `Param<n>` on alchemy rows packs four values into one column, and the
    // paired `_Desc` names the indices: `MAGICSTONE_STR_01.Param2 = 169090560
    // = 0x0A141E00` -> `10,20,30,0` beside a `Desc` reading `"10, 20, 30, 0"`.
    // A `-1` column is empty, not `[255,255,255,255]`. A byte view of the
    // column is one line over [`Self::param`] the day something reads it.

    // There is no accessor for the COS rent duration or for the mount scroll's
    // level-tier list: neither has a reader, and `Param1` is 0 on all 44 mount
    // scroll rows (see the `Param1` table above). Both are plain column reads:
    // the rent column is [`Self::param`]`(1)`, the tier list is `Desc2_128`
    // split on commas.

    /// The name that `effectsound.txt` has for the class of this weapon, `None` for what is no
    /// weapon. The pairs are the original's own [F OpenVSRO, e404152d5]: a European one-handed
    /// sword sounds like a Chinese one, and no row of the sheet has a blow of a glaive.
    pub fn weapon_sound(&self) -> Option<&'static str> {
        let [3, 1, 6, class] = self.type_ids else {
            return None;
        };
        Some(match class {
            2 | 7 => "SWORD",
            3 => "BLADE",
            4 => "SPEAR",
            5 => "TBLADE", // the glaive
            6 => "BOW",
            8 => "TSWORD",
            9 => "DUELAXE",
            10 | 15 => "WAND",
            11 => "STAFF",
            12 => "CROSSBOW",
            13 => "DAGGER",
            14 => "HARP",
            16 => "HAMMER",
            _ => return None,
        })
    }

    /// Name of the character animation group that applies while this item
    /// is equipped, i.e. the weapon class of a weapon (`None` for
    /// non-weapon items). The names match the .bsr animation group names
    /// of the character resources.
    pub fn animation_group(&self) -> Option<&'static str> {
        let [tid1, tid2, tid3, tid4] = self.type_ids;
        // weapons are TypeID1/2/3 = 3/1/6 (item / equippable / weapon)
        if (tid1, tid2, tid3) != (3, 1, 6) {
            return None;
        }
        match tid4 {
            2 | 3 => Some("sword"),           // CH sword / blade
            4 | 5 => Some("spear"),           // CH spear / glaive
            6 | 12 => Some("bow"),            // CH bow / EU crossbow
            7 => Some("onehand_sword"),       // EU one-handed sword
            8 => Some("twohand_sword"),       // EU two-handed sword
            9 => Some("dual_axe"),            // EU dual axes
            10 | 15 => Some("onehand_staff"), // EU warlock rod / cleric rod
            11 => Some("twohand_staff"),      // EU staff
            13 => Some("dagger"),             // EU dagger
            14 => Some("harf"),               // EU harp ("harf" in the .bsr)
            _ => None,
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// A full row of zeros, the columns as wide as the data's.
    fn zeros() -> Vec<String> {
        vec![String::from("0"); 161]
    }

    /// A row from its columns, read the way the table reads it.
    fn parse_row(columns: Vec<String>) -> ItemDataRow {
        let table = Table::<ItemDataRow>::parse(&columns.join("\t")).unwrap();
        table.into_rows().remove(0)
    }

    fn row(path: &str) -> ItemDataRow {
        let mut fields = zeros();
        fields[52] = String::from(path);
        parse_row(fields)
    }

    #[test]
    fn decay_time_is_column_13_when_above_zero() {
        let decay = |value: &str| {
            let mut fields = zeros();
            fields[13] = String::from(value);
            parse_row(fields).decay_time_ms()
        };
        assert_eq!((decay("180000"), decay("0")), (Some(180000), None));
    }

    /// The pairs of a pill (its group stands after a blank) and of a quest item, which has none.
    #[test]
    fn an_item_waits_with_its_group_or_alone() {
        let of = |param: usize, millis: &str, beside: &str| {
            let mut fields = zeros();
            fields[1] = String::from("7");
            let field = 118 + 2 * (param - 1);
            fields[field] = String::from(millis);
            fields[field + 1] = String::from(beside);
            parse_row(fields).reuse_delay()
        };
        let pill = (Waiting::Group(0xC8), Duration::from_secs(20));
        assert_eq!(of(4, "20000", "COOLTIME: 0x000000C8"), Some(pill));
        let quest = (Waiting::Item(7), Duration::from_secs(5));
        assert_eq!(of(1, "5000", "COOLTIME:0x00000000"), Some(quest));
        assert_eq!(of(1, "0", "COOLTIME:0x000000F0"), None);
        assert_eq!(of(1, "5000", "xxx"), None);
    }

    /// The first two pairs of `ITEM_EU_M_TRADE_THIEF_03`, for level 40 and thieves of level 3,
    /// and of a sword for a wizard of level 20.
    #[test]
    fn a_suit_takes_a_level_of_its_job_besides() {
        let of = |pairs: [i32; 4]| {
            let mut fields = zeros();
            for (field, value) in fields[32..36].iter_mut().zip(pairs) {
                *field = value.to_string();
            }
            let row = parse_row(fields);
            (row.requirements().collect::<Vec<_>>(), row.job_level())
        };
        assert_eq!(of([1, 40, 3, 3]), (vec![(1, 40)], Some((2, 3))));
        assert_eq!(of([1, 20, 0x202, 20]), (vec![(1, 20), (0x202, 20)], None));
    }

    #[test]
    fn costumes_pets_goods_and_event_items_are_sold_for_good() {
        let comes_back = |name: &str, type_ids: [u8; 4]| {
            let mut fields = zeros();
            fields[2] = String::from(name);
            for (field, id) in fields[9..13].iter_mut().zip(type_ids) {
                *field = id.to_string();
            }
            parse_row(fields).can_be_bought_back()
        };
        assert!(comes_back("ITEM_CH_SWORD_01_A", [3, 1, 6, 2]));
        assert!(comes_back("ITEM_ETC_HP_POTION_01", [3, 3, 1, 1]));
        assert!(!comes_back("ITEM_MALL_AVATAR_M_01", [3, 1, 13, 2]));
        assert!(!comes_back("ITEM_COS_P_FLUTE", [3, 2, 1, 1]));
        assert!(!comes_back("ITEM_ETC_TRADE_CH_01", [3, 3, 8, 1]));
        assert!(!comes_back("ITEM_ETC_E051003_GARLIC", [3, 3, 1, 1]));
    }

    #[test]
    fn resource_path_converts_backslashes() {
        assert_eq!(
            row("item\\china\\weapon\\sword_01.bsr").resource_path(),
            Some(String::from("data://res/item/china/weapon/sword_01.bsr"))
        );
    }

    #[test]
    fn a_piece_of_a_set_has_another_model_for_the_whole_set() {
        let piece = row("item\\set_ha.bsr,item\\set_ha_fullset.bsr");
        let paths = [piece.resource_path(), piece.full_set_path()];
        let expected = [
            "data://res/item/set_ha.bsr",
            "data://res/item/set_ha_fullset.bsr",
        ];
        assert_eq!(paths, expected.map(|path| Some(String::from(path))));
        assert_eq!(row("item\\sword.bsr").full_set_path(), None);
    }

    #[test]
    fn resource_path_none_for_placeholder() {
        assert_eq!(row("xxx").resource_path(), None);
        assert_eq!(row("").resource_path(), None);
    }

    fn typed_row(tid: (u32, u32, u32, u32)) -> ItemDataRow {
        let mut fields = zeros();
        fields[9] = tid.0.to_string();
        fields[10] = tid.1.to_string();
        fields[11] = tid.2.to_string();
        fields[12] = tid.3.to_string();
        parse_row(fields)
    }

    #[test]
    fn an_items_class_follows_its_type_ids() {
        let items = ItemData(HashMap::from([
            (1, typed_row((3, 1, 6, 2))),
            (2, typed_row((3, 2, 1, 2))),
            (3, typed_row((3, 3, 1, 1))),
            (4, typed_row((1, 2, 2, 0))),
        ]));
        let container = ItemClass::Container { tid3: 1, tid4: 2 };
        let expendable = ItemClass::Expendable { tid3: 1, tid4: 1 };
        let classes = [1, 2, 3, 4, 5].map(|id| items.item_class(id));
        let unknown = ItemClass::Unknown;
        assert_eq!(
            classes,
            [
                ItemClass::Equipment,
                container,
                expendable,
                unknown,
                unknown
            ]
        );
    }

    /// `ITEM_ETC_SCROLL_RETURN_01` (`itemdata_5000.txt:27`): TypeID 3/3/3/1,
    /// and from `Param1` on 30000 ms, then `RESURRECT` beside `Param3`. With
    /// `THIEFDEN` there it is the thieves' den scroll instead.
    #[test]
    fn a_return_scroll_says_resurrect_beside_param_3() {
        let mut scroll = typed_row((3, 3, 3, 1));
        let params = [
            "30000",
            "????",
            "1",
            "??????",
            "-1",
            "RESURRECT",
            "-1",
            "xxx",
        ];
        scroll.param_pairs[..8].clone_from_slice(&params.map(String::from));
        assert_eq!(scroll.param(1), Some(30000));
        assert_eq!(scroll.param_desc(3), Some("RESURRECT"));
        assert_eq!((scroll.param_desc(4), scroll.param_desc(0)), (None, None));
        assert!(scroll.is_return_scroll());
        assert_eq!(scroll.den_gate(), None);
        scroll.param_pairs[5] = String::from("THIEFDEN");
        scroll.param_pairs[7] = String::from("STORE_TD_GATE");
        assert!(!scroll.is_return_scroll());
        assert_eq!(scroll.den_gate(), Some("STORE_TD_GATE"));
    }

    /// Of the user's 10 rows with TypeID 3/3/3/1, all but the thieves' den
    /// scroll are return scrolls.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, the textdata folder"]
    fn the_users_return_scrolls_are_all_but_the_thieves_den_one() {
        let dir = std::env::var("OPENROAD_TEXTDATA_DIR").expect("OPENROAD_TEXTDATA_DIR");
        let mut scrolls = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("the textdata folder") {
            let name = entry.unwrap().file_name().into_string().unwrap();
            if !name.starts_with("itemdata_") || name.ends_with("enc.txt") {
                continue;
            }
            let bytes = std::fs::read(std::path::Path::new(&dir).join(name)).unwrap();
            let (pairs, _) = bytes[2..].as_chunks::<2>();
            let units: Vec<u16> = pairs.iter().map(|p| u16::from_le_bytes(*p)).collect();
            let shard = ItemData::parse_shard(&String::from_utf16_lossy(&units)).unwrap();
            let typed = shard.0.into_values();
            let typed = typed.filter(|row| row.type_ids() == Some((3, 3, 3, 1)));
            scrolls.extend(typed.map(|row| (row.code_name().clone(), row.is_return_scroll())));
        }
        assert_eq!(scrolls.len(), 10);
        let others: Vec<&str> = scrolls
            .iter()
            .filter(|(_, is_return)| !is_return)
            .map(|(code, _)| code.as_str())
            .collect();
        assert_eq!(others, ["ITEM_ETC_SCROLL_RETURN_THIEFDEN_01"]);
    }

    #[test]
    fn a_weapon_sounds_like_its_class() {
        let sound = |class| typed_row((3, 1, 6, class)).weapon_sound();
        assert_eq!([2, 7].map(sound), [Some("SWORD"); 2]);
        assert_eq!([4, 5].map(sound), [Some("SPEAR"), Some("TBLADE")]);
        assert_eq!(typed_row((3, 1, 1, 1)).weapon_sound(), None);
    }

    #[test]
    fn animation_group_of_weapons() {
        assert_eq!(typed_row((3, 1, 6, 2)).animation_group(), Some("sword"));
        assert_eq!(typed_row((3, 1, 6, 3)).animation_group(), Some("sword"));
        assert_eq!(typed_row((3, 1, 6, 4)).animation_group(), Some("spear"));
        assert_eq!(typed_row((3, 1, 6, 6)).animation_group(), Some("bow"));
        assert_eq!(typed_row((3, 1, 6, 12)).animation_group(), Some("bow"));
        assert_eq!(
            typed_row((3, 1, 6, 8)).animation_group(),
            Some("twohand_sword")
        );
        assert_eq!(typed_row((3, 1, 6, 14)).animation_group(), Some("harf"));
    }

    /// Every row in this test is copied field-for-field from `itemdata*.txt`.
    /// A fabricated `3/3/3/2` scroll with `Param1 = 4320` — a combination that
    /// **exists in no shard** — would "verify" a rent duration on the one
    /// family whose rent column is always 0.
    #[test]
    fn cos_scroll_columns_resolve_summon_target() {
        let row = |tid: (&str, &str, &str, &str), param1: &str, desc1: &str, desc2: &str| {
            let mut fields = zeros();
            for (i, v) in [(9, tid.0), (10, tid.1), (11, tid.2), (12, tid.3)] {
                fields[i] = v.to_string();
            }
            fields[118] = param1.to_string();
            fields[119] = desc1.to_string();
            fields[121] = desc2.to_string();
            parse_row(fields)
        };

        // ITEM_COS_C_OSTRICH_SCROLL, verbatim: a laddered *mount* scroll —
        // 3/3/3/2, Param1 0, ten level tiers in Desc2.
        let ostrich = row(
            ("3", "3", "3", "2"),
            "0",
            "COS_C_OSTRICH",
            "5,10,20,30,45,60,75,90,105,120",
        );
        assert!(ostrich.is_cos_summon_scroll());
        assert_eq!(ostrich.cos_code_name(), Some("COS_C_OSTRICH"));
        // The rent column is 0 on this family — all 44 rows of it.
        assert_eq!(ostrich.param(1), Some(0));

        // ITEM_COS_P_RABBIT_SCROLL, verbatim: the family that really is rented.
        // 3/2/1/2, Param1 4320 = 3 days, no tier list.
        let rabbit = row(("3", "2", "1", "2"), "4320", "COS_P_RABBIT", "xxx");
        assert!(
            !rabbit.is_cos_summon_scroll(),
            "grab-pet scrolls are a different item family (3/2/1/2)"
        );
        assert_eq!(rabbit.param(1), Some(4320));
        // ITEM_COS_P_MYOWON_SCROLL, verbatim: the 28-day period of the pair.
        let myowon = row(("3", "2", "1", "2"), "40320", "COS_P_MYOWON", "xxx");
        assert_eq!(myowon.param(1), Some(40_320));
        assert_eq!(myowon.param(1).map(|m| m / 1440), Some(28));

        // Pet flutes (3/2/1/1) and potions are not summon scrolls; a zero
        // `Desc1` names no COS.
        assert!(!typed_row((3, 2, 1, 1)).is_cos_summon_scroll());
        assert!(!typed_row((3, 3, 1, 1)).is_cos_summon_scroll());
        assert_eq!(typed_row((3, 3, 3, 2)).cos_code_name(), None);
    }

    /// The type ids and the parameters of `ITEM_MALL_OPEN_MARKET_TICKET`, and those of a
    /// scroll that gives a buff.
    #[test]
    fn a_ticket_betters_the_terms_of_the_consignment() {
        let ticket = |tid4: &str| {
            let kind = [(9, "3"), (10, "3"), (11, "13"), (12, tid4)];
            let gives = [(118, "2419200"), (120, "30"), (122, "345600"), (124, "1")];
            let mut fields = zeros();
            for (column, value) in kind.into_iter().chain(gives) {
                fields[column] = value.to_owned();
            }
            parse_row(fields).consignment_ticket()
        };
        let terms = Terms {
            most_goods: 40,
            for_sale: 7 * 24 * 60 * 60,
            percent: 1,
        };
        assert_eq!(ticket("19"), Some((28 * 24 * 60 * 60, terms)));
        assert_eq!(ticket("1"), None);
    }

    /// The six classes whose 0x704C body carries a target slot. Getting this
    /// set wrong either arms an item that should just be used (the cursor
    /// sticks) or sends a 3-byte body for a class that wants four — which is
    /// the disconnect this predicate exists to prevent.
    #[test]
    fn needs_target_slot_covers_the_six_target_slot_classes() {
        // COS revive — "Grass of life".
        assert!(typed_row((3, 3, 1, 6)).needs_target_slot());
        assert!(typed_row((3, 3, 1, 6)).is_cos_revive());
        // transgender, reinforce, COS extension, pet helper, nasrun extension
        for tid4 in [8, 11, 12, 15, 16] {
            let row = typed_row((3, 3, 13, tid4));
            assert!(row.needs_target_slot(), "3,3,13,{tid4}");
            assert!(!row.is_cos_revive(), "only 3,3,1,6 is the revive item");
        }
        // Neighbours that must NOT arm: a plain potion, the COS HP/HGP potion
        // (that class takes a `u32 targetGId`, not a slot), a summon scroll,
        // and an unrelated 3,3,13 member.
        for tids in [(3, 3, 1, 1), (3, 3, 1, 9), (3, 3, 3, 2), (3, 3, 13, 1)] {
            assert!(!typed_row(tids).needs_target_slot(), "{tids:?}");
        }
    }

    #[test]
    fn is_equipment_for_equippable_family() {
        assert!(typed_row((3, 1, 6, 2)).is_equipment()); // sword
        assert!(typed_row((3, 1, 1, 1)).is_equipment()); // armor
        assert!(typed_row((3, 1, 4, 1)).is_equipment()); // shield
        assert!(!typed_row((3, 3, 1, 1)).is_equipment()); // potion (expendable)
        assert!(!row("some.bsr").is_equipment()); // zero type ids
    }

    #[test]
    fn is_gold_matches_gold_codename() {
        fn named(code: &str) -> ItemDataRow {
            let mut fields = zeros();
            fields[2] = String::from(code);
            parse_row(fields)
        }
        assert!(named("ITEM_ETC_GOLD_01").is_gold());
        assert!(named("ITEM_ETC_GOLD_03").is_gold());
        assert!(!named("ITEM_ETC_HP_POTION_01").is_gold());
    }

    fn stat_row() -> ItemDataRow {
        let mut fields = zeros();
        fields[5] = String::from("SN_ITEM_CH_SPEAR_01_A");
        fields[14] = String::from("0");
        fields[33] = String::from("1");
        fields[54] = String::from("item\\china\\weapon\\icon_spear.ddj");
        fields[57] = String::from("1");
        fields[61] = String::from("4"); // ItemClass 4 -> degree 2
        fields[63] = String::from("42");
        fields[64] = String::from("51");
        fields[94] = String::from("18");
        fields[95] = String::from("15");
        fields[96] = String::from("16");
        fields[113] = String::from("24");
        fields[114] = String::from("30");
        parse_row(fields)
    }

    #[test]
    fn the_grade_of_a_stone_is_its_class_and_that_of_equipment_is_not() {
        for (type_ids, grade) in [(["3", "1", "6", "3"], 3), (["3", "3", "11", "1"], 7)] {
            let mut fields = zeros();
            for (field, id) in fields[9..13].iter_mut().zip(type_ids) {
                *field = id.to_owned();
            }
            fields[61] = "7".to_owned();
            assert_eq!(parse_row(fields).grade(), Some(grade), "{type_ids:?}");
        }
    }

    #[test]
    fn icon_path_builds_media_icon_url() {
        assert_eq!(
            stat_row().icon_path(),
            Some(String::from(
                "media://icon/item/china/weapon/icon_spear.ddj"
            ))
        );
        assert_eq!(row("nope").icon_path(), None); // `0` icon column
    }

    #[test]
    fn tooltip_scalar_accessors() {
        let r = stat_row();
        assert_eq!(r.name_key(), Some("SN_ITEM_CH_SPEAR_01_A"));
        assert_eq!(r.required_level(), Some(1));
        assert_eq!(r.degree(), Some(2));
        assert_eq!(r.max_stack(), Some(1));
        assert_eq!(r.country(), Some(0));
        assert_eq!(r.attack_distance(), Some(1.8));
        assert_eq!(r.attack_reach(), Some(18.0));
    }

    /// The spear's col 94 is `18`: eighteen **world** units, which the tooltip
    /// prints as "1.8 m". This pins the ×10 relationship from both ends so the
    /// divisor cannot migrate into [`ItemDataRow::attack_reach`] — combat's
    /// approach consumes the world-unit form, and dividing it there is exactly
    /// what would walk a bow user into melee.
    #[test]
    fn attack_reach_is_world_units_and_distance_is_display_units() {
        // every CH bow / EU crossbow row in the corpus authors 180
        let mut bow = stat_row();
        bow.stats[94 - FIRST_STAT_COLUMN] = 180.0;
        assert_eq!(bow.attack_reach(), Some(180.0));
        assert_eq!(bow.attack_distance(), Some(18.0));

        // 0 = no reach authored (armor, accessories), not a reach of zero
        let mut unarmed = stat_row();
        unarmed.stats[94 - FIRST_STAT_COLUMN] = 0.0;
        assert_eq!(unarmed.attack_reach(), None);
        assert_eq!(unarmed.attack_distance(), None);
    }

    #[test]
    fn stat_range_bounds_and_absence() {
        let r = stat_row();
        assert_eq!(r.stat_range(StatRange::Durability), Some((42.0, 51.0)));
        assert_eq!(r.stat_range(StatRange::AttackRate), Some((24.0, 30.0)));
        assert_eq!(r.stat_range(StatRange::PhyAtkMin), Some((15.0, 16.0)));
        // both-zero columns mean "stat not present"
        assert_eq!(r.stat_range(StatRange::Defense), None);
    }

    /// ITEM_CH_SWORD_01_A_DEF, `itemdata_5000.txt:1683`: 2.4 and 4.1 attack for
    /// each plus. Its hit rate has the column and nothing in it, its durability
    /// has none.
    #[test]
    fn a_plus_raises_both_ends_of_an_attack_alike() {
        let mut fields = zeros();
        for (column, value) in [(63, "62"), (99, "2.4"), (104, "4.1"), (113, "24")] {
            fields[column] = String::from(value);
        }
        let sword = parse_row(fields);
        let growth = |stats: [StatRange; 2]| stats.map(|stat| sword.stat_growth(stat));
        assert_eq!(
            growth([StatRange::PhyAtkMin, StatRange::PhyAtkMax]),
            [2.4; 2]
        );
        assert_eq!(
            growth([StatRange::MagAtkMin, StatRange::MagAtkMax]),
            [4.1; 2]
        );
        assert_eq!(
            growth([StatRange::AttackRate, StatRange::Durability]),
            [0.0; 2]
        );
    }

    #[test]
    fn armor_stat_columns() {
        // armor reinforcement lives at 82-85, shield block rate at 74/75 —
        // distinct from the weapon columns (105-112).
        let mut fields = zeros();
        fields[74] = String::from("10");
        fields[75] = String::from("20");
        fields[82] = String::from("32");
        fields[83] = String::from("39");
        fields[84] = String::from("69");
        fields[85] = String::from("84");
        let r = parse_row(fields);
        assert_eq!(r.stat_range(StatRange::BlockRate), Some((10.0, 20.0)));
        assert_eq!(
            r.stat_range(StatRange::ArmorPhyReinforce),
            Some((32.0, 39.0))
        );
        assert_eq!(
            r.stat_range(StatRange::ArmorMagReinforce),
            Some((69.0, 84.0))
        );
    }

    /// ER and MD of the user's `ITEM_CH_M_HEAVY_01_BA_A_DEF`
    /// (`itemdata_5000.txt:1688`).
    #[test]
    fn evasion_and_magic_defense_columns() {
        let mut fields = zeros();
        fields[68] = String::from("5");
        fields[69] = String::from("7");
        fields[76] = String::from("3.2");
        fields[77] = String::from("3.9");
        let r = parse_row(fields);
        assert_eq!(r.stat_range(StatRange::Evasion), Some((5.0, 7.0)));
        assert_eq!(r.stat_range(StatRange::MagDefense), Some((3.2, 3.9)));
    }

    /// A row of the user's data: its last two type ids and these columns.
    fn piece([tid3, tid4]: [u32; 2], columns: &[(usize, &str)]) -> ItemDataRow {
        let mut fields = zeros();
        let tids = [3, 1, tid3, tid4].map(|tid| tid.to_string());
        fields[9..=12].clone_from_slice(&tids);
        for (column, value) in columns {
            fields[*column] = String::from(*value);
        }
        parse_row(fields)
    }

    /// `ITEM_CH_SWORD_01_A`: one roll moves both ends of the attack, and each plus
    /// adds to them.
    #[test]
    fn a_roll_moves_a_stat_from_its_lower_to_its_upper_bound() {
        let columns = [
            (63, "62"),
            (64, "76"),
            (95, "15"),
            (96, "16"),
            (97, "16"),
            (98, "18"),
            (99, "2.4"),
        ];
        let sword = piece([6, 2], &columns);
        let attack = |variance, plus| {
            [StatRange::PhyAtkMin, StatRange::PhyAtkMax]
                .map(|stat| sword.stat_value(stat, variance, plus).unwrap())
        };
        let full = with_roll(0, 4, HIGHEST_ROLL);
        assert_eq!(attack(0, 0), [15.0, 16.0]);
        assert_eq!(attack(full, 0), [16.0, 18.0]);
        assert_eq!(attack(full, 5), [28.0, 30.0]);
        assert_eq!(attack(with_roll(full, 4, 0), 5), [27.0, 28.0]);
        assert_eq!(sword.roll(StatRange::PhyAtkMax, full), Some(1.0));
        assert_eq!(sword.roll(StatRange::Durability, full), Some(0.0));
        assert_eq!(sword.stat_value(StatRange::Defense, full, 5), None);
    }

    /// The fourth roll is the defence of a garment and the block rate of a shield.
    #[test]
    fn each_kind_of_equipment_has_its_own_rolls() {
        let columns = [(65, "2"), (66, "2.5"), (74, "10"), (75, "20")];
        let moved = |tid3, place| {
            let row = piece([tid3, 1], &columns);
            let stat = |stat| row.stat_value(stat, with_roll(0, place, HIGHEST_ROLL), 0);
            (stat(StatRange::Defense), stat(StatRange::BlockRate))
        };
        assert_eq!(moved(1, 3), (Some(2.5), Some(10.0)));
        assert_eq!(moved(4, 3), (Some(2.0), Some(20.0)));
        assert_eq!(moved(4, 4), (Some(2.5), Some(10.0)));
        let suit = piece([7, 1], &columns);
        assert_eq!(suit.roll(StatRange::Defense, u64::MAX), None);
        assert_eq!(suit.stat_value(StatRange::Defense, u64::MAX, 0), Some(2.0));
    }

    #[test]
    fn gender_and_rarity() {
        fn sexed(code: &str, sex: &str) -> ItemDataRow {
            let mut fields = zeros();
            fields[2] = String::from(code);
            fields[58] = String::from(sex);
            parse_row(fields)
        }
        assert_eq!(sexed("ITEM_CH_M_HEAVY_01_BA_A", "1").gender(), Some("Man"));
        assert_eq!(
            sexed("ITEM_CH_W_HEAVY_01_BA_A", "0").gender(),
            Some("Woman")
        );
        assert_eq!(sexed("ITEM_CH_SWORD_01_A", "2").gender(), None); // universal
        assert!(sexed("ITEM_CH_SWORD_01_A_RARE", "2").is_rare());
        assert!(!sexed("ITEM_CH_SWORD_01_A", "2").is_rare());
    }

    /// The three Seal grades come from the code-name tier letter and nowhere
    /// else — there is no rarity column and no wire field. Pinned because two
    /// surfaces read it now (the tooltip footer and the slot glow), so a drift
    /// here would make them describe the same item differently.
    #[test]
    fn the_seal_grade_comes_from_the_code_name_tier_letter() {
        fn coded(code: &str) -> ItemDataRow {
            let mut fields = zeros();
            fields[2] = String::from(code);
            parse_row(fields)
        }
        assert_eq!(
            coded("ITEM_CH_SWORD_01_B_RARE").seal_tier(),
            Some(SealTier::Moon)
        );
        assert_eq!(
            coded("ITEM_CH_SWORD_01_C_RARE").seal_tier(),
            Some(SealTier::Sun)
        );
        assert_eq!(
            coded("ITEM_CH_SWORD_01_A_RARE").seal_tier(),
            Some(SealTier::Star)
        );
        // a bare `_RARE` with no tier letter is the ungraded one
        assert_eq!(
            coded("ITEM_CH_SWORD_01_RARE").seal_tier(),
            Some(SealTier::Star)
        );
        assert_eq!(coded("ITEM_CH_SWORD_01_A").seal_tier(), None);
        // every grade the suffix names is one `is_rare` also accepts
        for code in [
            "ITEM_CH_SWORD_01_A_RARE",
            "ITEM_CH_SWORD_01_B_RARE",
            "ITEM_CH_SWORD_01_C_RARE",
        ] {
            assert!(coded(code).is_rare(), "{code}");
            assert!(coded(code).seal_tier().is_some(), "{code}");
        }
    }

    /// Every grade prints a name; the labels are what the tooltip footer shows.
    #[test]
    fn each_seal_grade_has_a_label() {
        assert_eq!(SealTier::Star.label(), "Seal of Star");
        assert_eq!(SealTier::Moon.label(), "Seal of Moon");
        assert_eq!(SealTier::Sun.label(), "Seal of Sun");
    }

    #[test]
    fn sell_price_gated_by_can_sell() {
        // degree-1 sword row values from the live archive: CanSell 1 (col
        // 17), SellPrice 427 (col 31)
        fn priced(can_sell: &str, sell: &str) -> ItemDataRow {
            let mut fields = zeros();
            fields[17] = String::from(can_sell);
            fields[31] = String::from(sell);
            parse_row(fields)
        }
        assert_eq!(priced("1", "427").sell_price(), Some(427));
        // mall/quest items (CanSell 0) have no NPC sell value
        assert_eq!(priced("0", "200").sell_price(), None);
    }

    #[test]
    fn animation_group_none_for_non_weapons() {
        // shield (tid3 = 4) and armor (tid3 = 1)
        assert_eq!(typed_row((3, 1, 4, 1)).animation_group(), None);
        assert_eq!(typed_row((3, 1, 1, 1)).animation_group(), None);
        // zero type ids
        assert_eq!(row("some.bsr").animation_group(), None);
    }
}
