#[cfg(feature = "bevy")]
use bevy::asset::Asset;
#[cfg(feature = "bevy")]
use bevy::prelude::TypePath;
use packets::agent::pet::CosKind;
use std::collections::HashMap;
use std::ops::Deref;

use crate::{LoadError, Row, Table};

/// The id of the first European player model; the 26 follow without a gap, the 13 men
/// before the 13 women [F go-sro-framework@aaac1e2, _RefObjCommon.csv:14877-14902].
const EUROPEAN_FIRST_ID: u32 = 14875;

/// Sex and class of the 26 European player models, in id order, as `CHAR_EU_<sex>_<class>`.
const EUROPEAN_PLAYERS: [(&str, &str); 26] = [
    ("MAN", "NOBLE"),
    ("MAN", "EXORCIST"),
    ("MAN", "NECROMENCER"),
    ("MAN", "MERCHANT"),
    ("MAN", "PRIEST"),
    ("MAN", "KNIGHT"),
    ("MAN", "WARRIOR"),
    ("MAN", "GLADIATOR"),
    ("MAN", "BARBARIAN"),
    ("MAN", "ADVENTURER"),
    ("MAN", "ANGEL"),
    ("MAN", "DEVIL"),
    ("MAN", "WEREWOLF"),
    ("WOMAN", "NOBLE"),
    ("WOMAN", "WITCH"),
    ("WOMAN", "SUMMONER"),
    ("WOMAN", "MERCHANT"),
    ("WOMAN", "ORACLE"),
    ("WOMAN", "CRUSADER"),
    ("WOMAN", "AMAZONESS"),
    ("WOMAN", "KNIGHT"),
    ("WOMAN", "ADVENTURER"),
    ("WOMAN", "GLADIATOR"),
    ("WOMAN", "ANGEL"),
    ("WOMAN", "DEVIL"),
    ("WOMAN", "SUCCUBUS"),
];

/// The ids of `usableresobjiddata.txt` (two columns: service, id), the models and items
/// the character-creation screen may use. Lines that are no two numbers are skipped.
pub fn parse_usable_ids(content: &str) -> Vec<u32> {
    let id = |line: &str| line.split_whitespace().nth(1)?.parse().ok();
    content.lines().filter_map(id).collect()
}

#[cfg_attr(feature = "bevy", derive(Asset, TypePath))]
#[derive(Debug, Clone)]
pub struct CharacterData(pub HashMap<i32, CharacterDataRow>);

impl CharacterData {
    /// One `characterdata_*.txt` shard, keyed by the id column.
    pub fn parse_shard(content: &str) -> Result<Self, LoadError> {
        let rows = Table::<CharacterDataRow>::parse(content)?.into_rows();
        Ok(Self(
            rows.into_iter().map(|row| (row.id as i32, row)).collect(),
        ))
    }

    /// Adds the European player rows that the data announces but does not carry.
    ///
    /// The idea: the player's `usableresobjiddata.txt` calls ids 14875..=14900 creatable
    /// (the original's character-creation list), yet a PK2 such as the Evolin one has no
    /// `characterdata` row for them. Each missing row is the Chinese player row of the
    /// same sex, with only the columns that differ for Europe changed: id, code name,
    /// country and model path. Present rows are never touched. Returns the rows added.
    ///
    /// Not copied: the nine EU `DefaultSkill` ids, the `CreepType` of 14893 and the last
    /// column; nothing in this repository reads them.
    /// Source: [F go-sro-framework@aaac1e2, docs/db/table_data/_RefObjCommon.csv:14877-14902]
    /// (DBAD) for id -> code name and for which columns differ from China; the ids
    /// themselves are in the player's own `usableresobjiddata.txt`.
    pub fn fill_european_players(&mut self, usable_ids: &[u32]) -> usize {
        let template = |prefix: &str| {
            let mut chinese = self
                .values()
                .filter(|row| row.code_name.starts_with(prefix));
            chinese.min_by_key(|row| row.id).cloned()
        };
        let (man, woman) = (template("CHAR_CH_MAN_"), template("CHAR_CH_WOMAN_"));
        let mut added = 0;
        for (index, (sex, class)) in EUROPEAN_PLAYERS.iter().enumerate() {
            let id = EUROPEAN_FIRST_ID + index as u32;
            let (Some(template), true) = (
                if *sex == "MAN" { &man } else { &woman },
                usable_ids.contains(&id) && !self.contains_key(&(id as i32)),
            ) else {
                continue;
            };
            let mut row = template.clone();
            row.id = id;
            row.code_name = format!("CHAR_EU_{sex}_{class}");
            row.country = 1;
            row.resource_path = format!(
                "char\\europe\\europe{}_{}.bsr",
                sex.to_lowercase(),
                class.to_lowercase()
            );
            self.0.insert(id as i32, row);
            added += 1;
        }
        added
    }

    /// The path of a creature's model: its own ([`CharacterDataRow::resource_path`]), or that of
    /// the one it is a copy of, as a summoned water ghost's. The data's copies are at most two
    /// away from it; the end is for a row that is a copy of itself.
    pub fn model_path(&self, row: &CharacterDataRow) -> Option<String> {
        let originals = std::iter::successors(Some(row), |copy| {
            let code = copy.org_obj_code()?;
            self.values().find(|row| row.code_name() == code)
        });
        originals.take(5).find_map(CharacterDataRow::resource_path)
    }
}

/// One row of a `characterdata_*.txt` shard: the columns the game reads,
/// named once here (RefObjCommon / RefObjChar names in the accessors).
#[derive(Debug, Clone, Row)]
#[row(
    files = [
        "characterdata_5000.txt",
        "characterdata_10000.txt",
        "characterdata_15000.txt",
        "characterdata_20000.txt",
        "characterdata_25000.txt",
        "characterdata_30000.txt",
        "characterdata_35000.txt",
        "characterdata_40000.txt",
        "characterdata_45000.txt"
    ],
    columns = 105
)]
pub struct CharacterDataRow {
    #[row(skip = 1, key)]
    id: u32,
    code_name: String,
    /// RefObjCommon OrgObjCodeOfObjName128: the code name of the base object a
    /// variant reuses the model of. `xxx` for base objects; a code name (e.g.
    /// `MOB_CH_WATERGHOST`) for summon clones/variants that carry no own model.
    #[row(skip = 1)]
    org_obj_code: String,
    /// RefObjCommon NameStrID: the `SN_*` key resolved against textdataname to a
    /// localized display name (shared column with itemdata, see `itemdata.rs`).
    name_str_id: String,
    /// RefObjCommon DescStrID: for a growth pet the code name of its next level,
    /// which is a row of its own, and `xxx` for the last.
    desc_str_id: String,
    /// RefObjCommon CashItem(7): 1 on the 24 transports that a scroll of the silk shop
    /// calls, 0 on every other of the 13,685 rows.
    cash_item: u8,
    /// TypeID1..4 (RefObjCommon schema, shared with itemdata): the character
    /// family and its subtype. TID1 == 1 is the bionic/character family.
    #[row(skip = 1)]
    type_ids: [u32; 4],
    /// RefObjCommon: ... DecayTime(13), Country(14), Rarity(15)
    #[row(skip = 1)]
    country: u32,
    rarity: u8,
    /// RefObjCommon CanSell(17) and SellPrice(31): a stable takes the 39 transports back,
    /// 15 of them for gold; see [`CharacterDataRow::sell_price`].
    #[row(skip = 1)]
    can_sell: u8,
    /// RefObjCommon CanRevive(23), CostRepair(27), CostRevive(28) and ReqLevel1(33), see
    /// [`StructureCosts`].
    #[row(skip = 5)]
    can_revive: u8,
    #[row(skip = 3)]
    cost_repair: u32,
    cost_revive: u32,
    #[row(skip = 2)]
    sell_price: u64,
    #[row(skip = 1)]
    needs_level: u32,
    /// RefObjCommon MaxContain(40): on a monster the HP it regains every 4 s
    /// (101 of 108 regains, the others filled it up) [V capture, peer vSRO], 3 on
    /// MOB_CH_MANGNYANG; -1 on the players and some NPCs.
    #[row(skip = 6)]
    max_contain: i32,
    /// RefObjChar Speed1/Speed2: walk/run speed in world units per second
    /// (players are 16/50; COS_C mounts run 90-150, COS_T transports 36-50).
    /// Column numbers per docs/formats/textdata-characterdata.md §3
    /// (SR_Db2Media/Settings.cs:43-51).
    #[row(skip = 5)]
    speed1: f32,
    speed2: f32,
    /// RefObjChar Scale, the column right after the two speeds: the character's
    /// size as a **percentage**, 100 = normal. Across every shipped
    /// `characterdata*.txt`, all 26 `CHAR_*` player rows are exactly 100, and the
    /// file-wide spread is 25 … 400 with the `MOB_THIEF_NPC_*` families forming a
    /// clean size ladder 94/96/98/100/102/104/106 — which is what a percentage
    /// looks like and a flag or an id does not. The original client reads the
    /// same value and converts it in exactly the shape
    /// [`CharacterDataRow::scale_factor`] copies.
    scale: f32,
    /// RefObjCommon BCRadius(50): how far the body reaches from its centre, in
    /// world units: 4 for every player model, 6 for MOB_CH_MANGNYANG.
    #[row(skip = 1)]
    radius: u32,
    #[row(skip = 1)]
    resource_path: String,
    /// RefObjCommon AssocFileIcon_128 — the object's own 32x32 UI icon, the
    /// third of the `52-56 AssocFile{Obj,Drop,Icon,1,2}_128` run
    /// (docs/formats/textdata-characterdata.md §3, SR_Db2Media/Settings.cs).
    /// Corpus-checked against the user's Media.pk2: 5,579 of the 5,587 COS rows
    /// (TID 1/2/3/*) carry one, e.g. ref 6106 `COS_P_WOLF_001` ->
    /// `cos\cos_p_wolf_01.ddj`. This is the only per-COS icon source there is —
    /// the summon *item*'s icon does not reach the laddered growth stages,
    /// which have no 1:1 item.
    #[row(skip = 1)]
    assoc_file_icon: String,
    /// RefObjCommon AssocFile1_128, the fourth of that run; see
    /// [`CharacterDataRow::fortress`].
    assoc_file1: String,
    /// RefObjChar tail (after the shared RefObjCommon columns): Lvl(57),
    /// CharGender(58), MaxHP(59). Verified against Media.pk2 characterdata:
    /// MOB_CH_MANGNYANG lvl 1 / 54 HP, MOB_CH_TIGERWOMAN lvl 20 / 598720 HP,
    /// NPCs 0 / 0. CharGender: CHAR_CH_MAN_* = 1, CHAR_CH_WOMAN_* = 0, 2 on
    /// gender-neutral monsters — matches itemdata's Sex encoding.
    #[row(skip = 1)]
    level: u32,
    gender: u8,
    max_hp: u32,
    /// RefObjChar: InventorySize(61) — the COS cargo-grid capacity for
    /// transports (COS_T_DONKEY 32 ... COS_T_COW3 135; 0 for ride-only mounts);
    /// CanBeVehicle(66) — 1 on rideable/commandable COS.
    #[row(skip = 1)]
    inventory_size: u8,
    #[row(skip = 4)]
    can_be_vehicle: u8,
    /// RefObjChar PD(71), PAR(73), ER(75), BR(76): physical defence, physical
    /// absorption in percent, parry ratio and block ratio, what a hit on the
    /// character reckons with; MD(72) and MAR(74) are the pair for a magical
    /// hit. Plain
    /// integers in all 13,685 rows of the user's data: MOB_CH_MANGNYANG 7 / 1 /
    /// 27 / 0, and 939 of the 7,261 monster rows have a block ratio. HR(77) and
    /// CHR(78) are its own: hit ratio, equal to ER in every monster row, and
    /// critical ratio, 2 in 7,203 of them.
    #[row(skip = 4)]
    pd: u32,
    md: u32,
    par: u32,
    mar: u32,
    er: u32,
    br: u32,
    hr: u32,
    chr: u32,
    /// RefObjChar ExpToGive, the base of what killing the monster gives. For
    /// a normal monster it equals leveldata col 5 at its level (Mangnyang 24
    /// at 1, Yeoha 235 at 10, Chakji 470 at 20); col 80 is a packed value
    /// (0x14141414 for the Mangnyang), not EXP.
    exp_to_give: u32,
    /// RefObjChar Knockdown (col 81): whether a hit may knock the body down (bit 1) or
    /// push it back (bit 2). 6,342 of the 7,261 monsters and all 26 characters have both.
    #[row(skip = 1)]
    knockdown: u32,
    /// RefObjChar KO_RecoverTime (col 82): how long it lies then, in ms, which the original
    /// adds to the duration of the skill [F OpenVSRO, e404152d5]. It is 3000 in all but one
    /// of the 6,376 rows with the first bit.
    ko_recover_time: u32,
    /// RefObjChar DefaultSkill_1 to _10 (83 to 92): the skills a monster has of
    /// itself. All 12,623 entries of the 7,261 monster rows name a skilldata
    /// row, without a gap from the first on: MOB_CH_MANGNYANG 160 and 161,
    /// MSKILL_CH_MANGNYANG_ATTACK01 and 02.
    default_skills: [u32; 10],
    /// RefObjChar TextureType (93), see [`Self::material_set`].
    texture_type: u32,
    /// RefObjChar Except_1 to _3 (94 to 96): of a structure its [`StructureCosts`].
    except: [u32; 3],
}

impl Deref for CharacterData {
    type Target = HashMap<i32, CharacterDataRow>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// How many times its row's MaxHP a monster has, by the rarity byte its spawn
/// carries. The low half-byte is the class: 2 for 1, 20 for 4, 100 for 5, 4
/// for 6 and 30 for 7; the others keep the row's HP. A high half-byte of 1
/// marks a party monster, which has ten times that [V original server,
/// original client].
pub fn hp_factor(rarity: u8) -> u32 {
    let class = match rarity & 0x0F {
        1 => 2,
        4 => 20,
        5 => 100,
        6 => 4,
        7 => 30,
        _ => 1,
    };
    if rarity >> 4 == 1 {
        class * 10
    } else {
        class
    }
}

/// What a structure of a fortress is. The rows without HP are places where a defence or a command
/// post can be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructureKind {
    /// `STRUCTURE_FORT_STONE_*`: the guild that destroys it takes the fortress.
    Heart,
    Tower,
    Gate,
    Defence,
    CommandPost,
    Barricade,
}

/// What a guild can put into a fortress that it holds or attacks [V PK2].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardKind {
    /// `COS_GUARD_*`: it stays until it dies or its guild sends it away.
    Guard,
    /// `STRUCTURE_*_FLAG`: only in a war and not for long.
    Flag,
    /// `MOB_FW_*`: only in a war, for longer.
    Monster,
}

/// What the structure of a fortress costs its guild [V PK2]. What the columns mean is
/// [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StructureCosts {
    /// The gold to mend it from nothing until it is whole.
    pub repair: u32,
    /// The gold besides if it lies in ruins, and `None` if it stays so.
    pub revive: Option<u32>,
    /// What it takes to build it up to its next step: gold, guild points, and for how many
    /// minutes it has to have stood.
    pub gold: u32,
    pub guild_points: u32,
    pub minutes: u32,
    /// The level that a character needs to build it up to this one.
    pub level: u32,
}

impl StructureCosts {
    /// The gold to mend a structure with `hp` left of `most`. Each HP that is missing has the
    /// same price, at least 1, and ruins count as 1 HP [F OpenVSRO, e404152d5].
    pub fn to_repair(&self, hp: u32, most: u32) -> u64 {
        let each = (self.repair / most.max(1)).max(1);
        let missing = most.saturating_sub(hp.max(1));
        let again = self.revive.filter(|_| hp == 0).unwrap_or(0);
        u64::from(again) + u64::from(each) * u64::from(missing)
    }
}

impl CharacterDataRow {
    /// The path of the model, a `.bsr` or a `.cpd`.
    ///
    /// `None` when the row has no own model — the
    /// column is `xxx`/blank for summon clones and invisible helpers (e.g.
    /// `MOB_CH_WATERGHOST_CLON`, the "water ghost slave"). Loading `xxx`
    /// produced spurious `Path not found: res/xxx` errors, so callers skip
    /// the model when this is `None` (the entity still spawns, indexed).
    pub fn resource_path(&self) -> Option<String> {
        self.resource_paths().next()
    }

    /// The same for each of its shapes. Haroeris and Seth have several, and come in the first
    /// [F OpenVSRO, e404152d5].
    pub fn resource_paths(&self) -> impl Iterator<Item = String> + '_ {
        let paths = self.resource_path.split(',');
        let paths = paths.filter(|path| !matches!(*path, "" | "xxx"));
        paths.map(|path| format!("data://res/{}", path.replace('\\', "/")))
    }

    /// The row's size as a plain multiplier: `Scale` is a percentage with 100 =
    /// normal, so this is `percent / 100`.
    ///
    /// The original does the same division and shortcuts the common case
    /// literally — `v == 100 ? 1.0 : v / 100.0` — before handing the factor to
    /// its model scale setter, whose product *model extent × scale × 20* is the
    /// camera's character height (`camera::character_height`).
    ///
    /// A non-positive column falls back to 1.0 rather than
    /// collapsing a character to nothing: this feeds a transform scale, and a
    /// bad row must not make a model disappear.
    ///
    /// Do **not** confuse this with the `scale` byte on the wire (character
    /// create/list and the player spawn record): that one is two nibbles,
    /// Height and Volume of the creation sliders, 0..4 each
    /// (`packets::agent::lobby::CharacterCreate::scale`). Feeding `0x11`
    /// through this conversion would draw a 17 % character.
    pub fn scale_factor(&self) -> f32 {
        let percent = self.scale;
        if percent == 100.0 || !percent.is_finite() || percent <= 0.0 {
            return 1.0;
        }
        percent / 100.0
    }

    pub fn code_name(&self) -> &String {
        &self.code_name
    }

    /// The object's own UI icon as an asset path (`media://icon/...`), or
    /// `None` when the column is blank or a placeholder.
    pub fn icon_path(&self) -> Option<String> {
        let path = self.assoc_file_icon.trim();
        if path.is_empty() || path == "xxx" {
            return None;
        }
        Some(crate::media_path(&format!("icon/{path}")))
    }

    /// Code name of the base object this row reuses the model of (a summon
    /// clone / variant), or `None` for a base object (`xxx`/blank).
    pub fn org_obj_code(&self) -> Option<&str> {
        let code = &self.org_obj_code;
        (!code.is_empty() && code != "xxx").then_some(code.as_str())
    }

    /// The code name of what a growth pet is at its next level, or `None` at the last.
    pub fn next_level(&self) -> Option<&str> {
        let code = &self.desc_str_id;
        (!code.is_empty() && code != "xxx").then_some(code.as_str())
    }

    /// The `SN_*` name key (RefObjCommon NameStrID), or `None` when the column is
    /// blank. Resolve it to a localized display name via `ClientTextNames::name`,
    /// mirroring how the inventory tooltip names items.
    pub fn name_key(&self) -> Option<&str> {
        let key = &self.name_str_id;
        (!key.is_empty()).then_some(key.as_str())
    }

    /// The character's SRO type tuple `(TypeID1..4)`; always `Some` since the
    /// table reads whole rows. `TID1 == 1` is the character family; `TID2` splits it
    /// into player (1) vs NPC/monster (2).
    pub fn type_ids(&self) -> Option<(u32, u32, u32, u32)> {
        let [tid1, tid2, tid3, tid4] = self.type_ids;
        Some((tid1, tid2, tid3, tid4))
    }

    /// A player character (`TID1/2 == 1/1`): uses the full player spawn record
    /// (inventory/avatar lists, name, guild, ...).
    pub fn is_player(&self) -> bool {
        matches!(self.type_ids(), Some((1, 1, _, _)))
    }

    /// Monster rarity class: 0 normal, 1 champion, 3 unique, 4 giant, ...
    /// (verified against Media.pk2 characterdata: MOB_CH_TIGERWOMAN = 3).
    pub fn rarity(&self) -> u8 {
        self.rarity
    }

    /// The character's level (RefObjChar `Lvl`), or `None` when the column is
    /// zero — NPCs carry 0 there, so "no level" and "NPC" coincide.
    pub fn level(&self) -> Option<u32> {
        (self.level > 0).then_some(self.level)
    }

    /// The character's maximum HP (RefObjChar `MaxHP`), or `None` when the
    /// column is zero (NPCs).
    pub fn max_hp(&self) -> Option<u32> {
        (self.max_hp > 0).then_some(self.max_hp)
    }

    /// The HP this monster regains every 4 s (RefObjCommon `MaxContain`), or
    /// `None` where it is not above zero.
    pub fn regeneration(&self) -> Option<u32> {
        u32::try_from(self.max_contain).ok().filter(|hp| *hp > 0)
    }

    /// What killing this monster gives (RefObjChar `ExpToGive`), or `None`
    /// when the column is zero.
    pub fn exp_to_give(&self) -> Option<u32> {
        (self.exp_to_give > 0).then_some(self.exp_to_give)
    }

    /// RefObjChar `PD` (col 71); always `Some` since the table reads whole rows.
    pub fn physical_defence(&self) -> Option<u32> {
        Some(self.pd)
    }

    /// RefObjChar `PAR` (col 73) in percent; always `Some`.
    pub fn physical_absorption(&self) -> Option<u32> {
        Some(self.par)
    }

    /// RefObjChar `MD` (col 72).
    pub fn magical_defence(&self) -> u32 {
        self.md
    }

    /// RefObjChar `MAR` (col 74) in percent.
    pub fn magical_absorption(&self) -> u32 {
        self.mar
    }

    /// RefObjChar `ER` (col 75); always `Some`.
    pub fn parry_ratio(&self) -> Option<u32> {
        Some(self.er)
    }

    /// RefObjChar `BR` (col 76); always `Some`.
    pub fn block_ratio(&self) -> Option<u32> {
        Some(self.br)
    }

    /// RefObjCommon `BCRadius` (col 50).
    pub fn radius(&self) -> u32 {
        self.radius
    }

    /// RefObjChar `HR` (col 77).
    pub fn hit_ratio(&self) -> u32 {
        self.hr
    }

    /// RefObjChar `CHR` (col 78) in percent.
    pub fn critical_ratio(&self) -> u32 {
        self.chr
    }

    /// The skills a monster has of itself (RefObjChar `DefaultSkill_1` to
    /// `_10`), by their skilldata ids.
    pub fn default_skills(&self) -> impl Iterator<Item = u32> + '_ {
        self.default_skills.iter().copied().filter(|id| *id != 0)
    }

    /// The number of the material set of its model that this body wears: 0 the model's own,
    /// 1, 3 and 4 those of its clones [F OpenVSRO, e404152d5]. A champion's is 2, which
    /// no row asks for: the three that carry a 2 wear their own.
    pub fn material_set(&self) -> u32 {
        match self.texture_type {
            clone @ (1 | 3 | 4) => clone,
            _ => 0,
        }
    }

    /// How long this body lies once a hit knocked it down (`KO_RecoverTime`, col 82), in ms,
    /// or `None` if none does (`Knockdown`, col 81).
    pub fn knockdown_recover_ms(&self) -> Option<u32> {
        (self.knockdown & 1 != 0).then_some(self.ko_recover_time)
    }

    /// Whether a hit can push this body back (`Knockdown`, col 81).
    pub fn can_be_pushed(&self) -> bool {
        self.knockdown & 2 != 0
    }

    /// The player character's sex (RefObjChar `CharGender`): `"Woman"` (0) or
    /// `"Man"` (1); `None` for gender-neutral rows (2 — monsters/NPCs). Encoded
    /// like itemdata's Sex column, so it compares directly against
    /// `ItemDataRow::gender()` for equip checks.
    pub fn gender(&self) -> Option<&'static str> {
        match self.gender {
            0 => Some("Woman"),
            1 => Some("Man"),
            _ => None,
        }
    }

    /// The character's race: 0 Chinese, 1 European, as itemdata has it.
    pub fn country(&self) -> Option<u32> {
        Some(self.country)
    }

    /// A monster (`TID1/2/3 == 1/2/1`): NPC record plus a trailing rarity byte.
    /// Non-player, non-monster, non-COS character-family rows (plain NPCs) use
    /// the plain NPC record.
    pub fn is_monster(&self) -> bool {
        matches!(self.type_ids(), Some((1, 2, 1, _)))
    }

    /// A COS (callable object summon): `TID1/2/3 == 1/2/3`, subtype in TID4.
    /// The tid3 gate is load-bearing — `1/2/4/*` holds `COS_GUARD_*` fortress
    /// guards *and* `STRUCTURE_*`/`MOB_FW_*` rows, so tid4 alone is ambiguous
    /// (corpus census 2026-08-14, docs/re/systems/pet-growth-cos.md).
    pub fn cos_kind(&self) -> Option<CosKind> {
        match self.type_ids() {
            Some((1, 2, 3, tid4)) => CosKind::from_type_id4(tid4 as u8),
            _ => None,
        }
    }

    /// What structure of a fortress the row is (`TID1/2/3 == 1/2/5`).
    pub fn structure_kind(&self) -> Option<StructureKind> {
        match self.type_ids()? {
            (1, 2, 5, 1) => Some(StructureKind::Heart),
            (1, 2, 5, 2) => Some(StructureKind::Tower),
            (1, 2, 5, 3) => Some(StructureKind::Gate),
            (1, 2, 5, 4) => Some(StructureKind::Defence),
            (1, 2, 5, 5) => Some(StructureKind::CommandPost),
            (1, 2, 5, 6) => Some(StructureKind::Barricade),
            _ => None,
        }
    }

    /// What the row is that a guild can put into a fortress (`TID1/2/3 == 1/2/4`). The two kinds
    /// of guards differ in nothing here.
    pub fn guard_kind(&self) -> Option<GuardKind> {
        match self.type_ids()? {
            (1, 2, 4, 1 | 4) => Some(GuardKind::Guard),
            (1, 2, 4, 2) => Some(GuardKind::Flag),
            (1, 2, 4, 3) => Some(GuardKind::Monster),
            _ => None,
        }
    }

    /// What it costs, of a structure of a fortress.
    pub fn structure_costs(&self) -> Option<StructureCosts> {
        self.structure_kind()?;
        let [gold, guild_points, minutes] = self.except;
        Some(StructureCosts {
            repair: self.cost_repair,
            revive: (self.can_revive == 1).then_some(self.cost_revive),
            gold,
            guild_points,
            minutes,
            level: self.needs_level,
        })
    }

    /// The fortress the row belongs to. On an NPC row (TID 1/2/2) and a TID1 4
    /// row the original client reads `AssocFile1_128` as a fortress codename
    /// and looks it up in `siegefortress.txt` (`crate::siegefortress`)
    /// [V original handler]: `FORTRESS_JANGAN` on the Jangan smith. `None` for
    /// `xxx`.
    pub fn fortress(&self) -> Option<&str> {
        let name = self.assoc_file1.trim();
        (name != "xxx").then_some(name)
    }

    /// RefObjChar `Speed1` — walk speed in world units/s, `None` when 0.
    pub fn walk_speed(&self) -> Option<f32> {
        (self.speed1 > 0.0).then_some(self.speed1)
    }

    /// RefObjChar `Speed2` — run speed in world units/s, `None` when 0.
    pub fn run_speed(&self) -> Option<f32> {
        (self.speed2 > 0.0).then_some(self.speed2)
    }

    /// RefObjChar `InventorySize` — transport cargo capacity, `None` when 0.
    ///
    /// **Not dead code, keep it:** its consumer is the transport cargo grid
    /// — a 7×4 = 28-cell lattice with
    /// `ceil(size / 28)` pages, which is the only way job goods can be carried
    /// (`UIIT_MSG_COS_CANNOT_BUY_SPECIALTY_TO_INVENTORY`). The column is also
    /// not COS-only: across `characterdata*.txt` (all 10 shards, 13,685 rows)
    /// the 39 transports hold 32…177 (→ 2…7 pages), the 13 grab
    /// pets a uniform 140 (→ 5 pages), the 26 `CHAR_CH_*` player rows 45 (the
    /// 5×9 player inventory) and two `MOB_SD_*` rows 255; every other row is 0.
    pub fn inventory_size(&self) -> Option<u8> {
        (self.inventory_size > 0).then_some(self.inventory_size)
    }

    /// Whether a scroll of the silk shop calls it.
    pub fn is_sold_for_silk(&self) -> bool {
        self.cash_item == 1
    }

    /// What a stable pays for it: `None` for what it does not take, 0 for what it takes
    /// for nothing, as it does the transports of the silk shop.
    pub fn sell_price(&self) -> Option<u64> {
        (self.can_sell == 1).then_some(self.sell_price)
    }

    /// RefObjChar `CanBeVehicle` — whether players can board this character.
    ///
    /// **Kept although [`CosKind::is_rideable`] looks equivalent**: in the
    /// shipped tables the flag is 1 on exactly the 63 tid4-1 and 39 tid4-2 rows
    /// and 0 on all other 13,583 rows (all 10 `characterdata*.txt` shards) — so
    /// today the two agree, but that
    /// is a property of *this* data, not of the format. The column is the
    /// client's own ride gate (`UIIT_MSG_COSERR_CANT_RIDE`); a vSRO shard that
    /// clears it on a `COS_C_*` row would still be answered correctly here,
    /// while deriving rideability from the type nibble alone could not see it.
    pub fn can_be_vehicle(&self) -> bool {
        self.can_be_vehicle == 1
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// A full row of zeros, the columns as wide as the data's.
    fn zeros() -> Vec<String> {
        vec![String::from("0"); 105]
    }

    /// A row from its columns, read the way the table reads it.
    fn parse_row(columns: Vec<String>) -> CharacterDataRow {
        let table = Table::<CharacterDataRow>::parse(&columns.join("\t")).unwrap();
        table.into_rows().remove(0)
    }

    #[test]
    fn the_fortress_is_column_55_unless_it_reads_xxx() {
        let row = |value: &str| {
            let mut fields = zeros();
            fields[55] = value.to_string();
            parse_row(fields)
        };
        assert_eq!(row("FORTRESS_JANGAN").fortress(), Some("FORTRESS_JANGAN"));
        assert_eq!(row("xxx").fortress(), None);
    }

    #[test]
    fn a_creature_comes_in_the_first_of_its_shapes() {
        let mut fields = zeros();
        fields[52] = r"mob\sd\seth.bsr,mob\sd\seth_t2.bsr".to_string();
        let model = parse_row(fields).resource_path();
        assert_eq!(model.as_deref(), Some("data://res/mob/sd/seth.bsr"));
    }

    #[test]
    fn a_copy_has_the_model_of_its_original() {
        let row = |id: &str, code: &str, original: &str, model: &str| {
            let mut fields = zeros();
            for (column, value) in [(1, id), (2, code), (4, original), (52, model)] {
                fields[column] = value.to_string();
            }
            fields.join("\t")
        };
        let rows = [
            row("1", "MOB_GHOST", "xxx", r"mob\ghost.bsr"),
            row("2", "MOB_GHOST_CLON", "MOB_GHOST", "xxx"),
            row("3", "MOB_ITSELF", "MOB_ITSELF", "xxx"),
        ];
        let table = CharacterData::parse_shard(&rows.join("\n")).unwrap();
        let model = |id: i32| table.model_path(&table[&id]);
        assert_eq!(model(2).as_deref(), Some("data://res/mob/ghost.bsr"));
        assert_eq!(model(3), None);
    }

    fn typed_row(tid: (u32, u32, u32, u32)) -> CharacterDataRow {
        let mut fields = zeros();
        fields[9] = tid.0.to_string();
        fields[10] = tid.1.to_string();
        fields[11] = tid.2.to_string();
        fields[12] = tid.3.to_string();
        parse_row(fields)
    }

    /// The shape of the column (see the enum comment): players are exactly 100,
    /// the thief-NPC ladder walks around it in steps of 2, and the file-wide
    /// spread is 25 … 400.
    #[test]
    fn the_scale_column_is_a_percentage_with_100_as_normal() {
        let row = |percent: &str| {
            let mut fields = zeros();
            fields[48] = percent.to_string();
            parse_row(fields)
        };

        // Every shipped CHAR_* row: 100, and the original shortcuts this case.
        assert_eq!(row("100").scale_factor(), 1.0);

        // The MOB_THIEF_NPC_* ladder and the extremes of the corpus.
        assert_eq!(row("94").scale_factor(), 0.94);
        assert_eq!(row("106").scale_factor(), 1.06);
        assert_eq!(row("25").scale_factor(), 0.25);
        assert_eq!(row("400").scale_factor(), 4.0);

        // A broken row must not make a character vanish.
        for broken in ["0", "-5"] {
            assert_eq!(
                row(broken).scale_factor(),
                1.0,
                "'{broken}' must fall back to normal size"
            );
        }
    }

    #[test]
    fn regeneration_is_column_40_when_above_zero() {
        let row = |value: &str| {
            let mut fields = zeros();
            fields[40] = value.to_string();
            parse_row(fields)
        };
        assert_eq!(row("3").regeneration(), Some(3));
        assert_eq!(row("0").regeneration(), None);
        assert_eq!(row("-1").regeneration(), None);
    }

    #[test]
    fn exp_to_give_is_column_79_when_above_zero() {
        let row = |value: &str| {
            let mut fields = zeros();
            fields[79] = value.to_string();
            parse_row(fields)
        };
        assert_eq!(row("24").exp_to_give(), Some(24));
        assert_eq!(row("0").exp_to_give(), None);
    }

    #[test]
    fn the_defences_are_columns_71_to_76() {
        let mut fields = zeros();
        for (at, value) in [
            (71, "7"),
            (72, "10"),
            (73, "1"),
            (74, "2"),
            (75, "27"),
            (76, "40"),
        ] {
            fields[at] = value.to_string();
        }
        let row = parse_row(fields);
        let read = (
            row.physical_defence(),
            row.physical_absorption(),
            row.parry_ratio(),
            row.block_ratio(),
        );
        assert_eq!(read, (Some(7), Some(1), Some(27), Some(40)));
        assert_eq!((row.magical_defence(), row.magical_absorption()), (10, 2));
    }

    /// A party monster (high half-byte 1) has ten times its class's HP:
    /// 0x10 ×10, 0x11 ×20, 0x14 ×200 [V original client].
    #[test]
    fn a_rarity_multiplies_the_hp_by_its_factor() {
        let factors: Vec<u32> = (0..=8).map(hp_factor).collect();
        assert_eq!(factors, [1, 2, 1, 1, 20, 100, 4, 30, 1]);
        assert_eq!([0x10, 0x11, 0x14].map(hp_factor), [10, 20, 200]);
    }

    /// 1 and 3 have the bit for a fall, 2 and 3 the one for a push.
    #[test]
    fn a_body_falls_with_the_first_bit_and_slides_with_the_second() {
        let thrown = |knockdown: &str| {
            let mut fields = zeros();
            fields[81] = knockdown.to_string();
            fields[82] = "3000".to_string();
            let row = parse_row(fields);
            (row.knockdown_recover_ms(), row.can_be_pushed())
        };
        let how = ["0", "1", "2", "3"].map(thrown);
        let (stays, lies) = (None, Some(3000));
        assert_eq!(
            how,
            [(stays, false), (lies, false), (stays, true), (lies, true)]
        );
    }

    #[test]
    fn only_a_clones_number_picks_another_material_set() {
        let set = |texture_type: usize| {
            let mut fields = zeros();
            fields[93] = texture_type.to_string();
            parse_row(fields).material_set()
        };
        assert_eq!([0, 1, 2, 3, 4, 5].map(set), [0, 1, 0, 3, 4, 0]);
    }

    #[test]
    fn classifies_character_subtypes() {
        let player = typed_row((1, 1, 1, 1));
        assert!(player.is_player() && !player.is_monster());

        let monster = typed_row((1, 2, 1, 0));
        assert!(monster.is_monster() && !monster.is_player());

        // Plain NPCs are neither player nor monster (the resolver's NPC fallback).
        let npc = typed_row((1, 2, 2, 0));
        assert!(!npc.is_player() && !npc.is_monster());
    }

    #[test]
    fn cos_kind_requires_the_tid3_gate() {
        assert_eq!(typed_row((1, 2, 3, 1)).cos_kind(), Some(CosKind::Vehicle));
        assert_eq!(typed_row((1, 2, 3, 2)).cos_kind(), Some(CosKind::Transport));
        assert_eq!(typed_row((1, 2, 3, 3)).cos_kind(), Some(CosKind::GrowthPet));
        assert_eq!(typed_row((1, 2, 3, 4)).cos_kind(), Some(CosKind::GrabPet));
        assert_eq!(typed_row((1, 2, 3, 5)).cos_kind(), Some(CosKind::Fellow));

        // 1/2/4/* is COS_GUARD_*/STRUCTURE_* territory — tid4 alone would
        // misclassify these as Vehicle/PickPet.
        assert_eq!(typed_row((1, 2, 4, 1)).cos_kind(), None);
        assert_eq!(typed_row((1, 2, 4, 4)).cos_kind(), None);
        assert_eq!(typed_row((1, 2, 3, 6)).cos_kind(), Some(CosKind::Captured));
        // Unknown tid4 and non-character families classify as nothing.
        assert_eq!(typed_row((1, 2, 3, 9)).cos_kind(), None);
        assert_eq!(typed_row((3, 3, 3, 2)).cos_kind(), None);
        // COS rows are neither player nor monster.
        let cos = typed_row((1, 2, 3, 2));
        assert!(!cos.is_player() && !cos.is_monster());
    }

    #[test]
    fn a_guild_puts_guards_monsters_and_flags_into_a_fortress() {
        let kind = |tid3, tid4| typed_row((1, 2, tid3, tid4)).guard_kind();
        assert_eq!(
            [1, 4].map(|tid4| kind(4, tid4)),
            [Some(GuardKind::Guard); 2]
        );
        assert_eq!(kind(4, 2), Some(GuardKind::Flag));
        assert_eq!(kind(4, 3), Some(GuardKind::Monster));
        assert_eq!([kind(3, 1), kind(4, 5)], [None; 2]);
    }

    #[test]
    fn speeds_and_inventory_read_their_columns() {
        // COS_T_HORSE1-shaped row: walk 24 / run 48 / cargo 33 / vehicle 1.
        let mut fields = zeros();
        fields[46] = "24".to_string();
        fields[47] = "48".to_string();
        fields[61] = "33".to_string();
        fields[66] = "1".to_string();
        let row = parse_row(fields);
        assert_eq!(row.walk_speed(), Some(24.0));
        assert_eq!(row.run_speed(), Some(48.0));
        assert_eq!(row.inventory_size(), Some(33));
        assert!(row.can_be_vehicle());

        // Zero columns read as absent, not as 0-speed.
        let short = parse_row(zeros());
        assert_eq!(short.walk_speed(), None);
        assert_eq!(short.run_speed(), None);
        assert_eq!(short.inventory_size(), None);
        assert!(!short.can_be_vehicle());
    }

    #[test]
    fn level_and_max_hp_read_refobjchar_tail() {
        let mut fields = zeros();
        fields[57] = "20".to_string();
        fields[59] = "598720".to_string();
        let row = parse_row(fields);
        assert_eq!(row.level(), Some(20));
        assert_eq!(row.max_hp(), Some(598720));

        // NPC rows carry 0/0 there.
        let mut npc = zeros();
        npc[57] = "0".to_string();
        npc[59] = "0".to_string();
        let npc = parse_row(npc);
        assert_eq!(npc.level(), None);
        assert_eq!(npc.max_hp(), None);
    }

    #[test]
    fn name_key_reads_col_5_and_skips_blanks() {
        let mut fields = zeros();
        fields[5] = "SN_MOB_THIEF_NPC".to_string();
        let row = parse_row(fields);
        assert_eq!(row.name_key(), Some("SN_MOB_THIEF_NPC"));

        let mut blank = zeros();
        blank[5] = String::new();
        assert_eq!(parse_row(blank).name_key(), None);
    }

    /// `STRUCTURE_BIG_GATE_JA_02` of the client's data [V PK2].
    #[test]
    fn a_structure_says_what_it_costs() {
        let mut fields = zeros();
        assert_eq!(parse_row(fields.clone()).structure_costs(), None);

        let cells = [
            (9, 1),
            (10, 2),
            (11, 5),
            (12, 3),
            (23, 1),
            (27, 193_200),
            (33, 40),
        ];
        for (column, value) in cells {
            fields[column] = value.to_string();
        }
        fields[94..97].clone_from_slice(&["20000", "2000", "20160"].map(String::from));
        let costs = StructureCosts {
            repair: 193_200,
            revive: Some(0),
            gold: 20_000,
            guild_points: 2000,
            minutes: 20_160,
            level: 40,
        };
        assert_eq!(parse_row(fields.clone()).structure_costs(), Some(costs));

        fields[23] = "0".into();
        let costs = parse_row(fields).structure_costs().expect("it is a gate");
        assert_eq!(costs.revive, None);
    }

    /// A Chinese player row of the given sex and id, as far as the fill reads it.
    fn chinese(id: u32, name: &str) -> CharacterDataRow {
        let mut fields = zeros();
        fields[1] = id.to_string();
        fields[2] = name.to_string();
        fields[52] = r"char\china\chinaman_x.bsr".to_string();
        parse_row(fields)
    }

    fn chinese_players() -> CharacterData {
        CharacterData(
            [
                (1907, chinese(1907, "CHAR_CH_MAN_WARRIOR")),
                (1908, chinese(1908, "CHAR_CH_MAN_ROGUE")),
                (1920, chinese(1920, "CHAR_CH_WOMAN_WARRIOR")),
            ]
            .into(),
        )
    }

    #[test]
    fn the_announced_european_players_get_the_row_of_their_sex() {
        let mut data = chinese_players();
        assert_eq!(data.fill_european_players(&[14875, 14888, 14889]), 3);
        let man = &data[&14875];
        assert_eq!(man.code_name(), "CHAR_EU_MAN_NOBLE");
        assert_eq!(man.country(), Some(1));
        assert_eq!(
            man.resource_path().as_deref(),
            Some("data://res/char/europe/europeman_noble.bsr")
        );
        assert_eq!(data[&14888].code_name(), "CHAR_EU_WOMAN_NOBLE");
        assert_eq!(data[&14889].code_name(), "CHAR_EU_WOMAN_WITCH");
        assert!(
            !data.contains_key(&14876),
            "an id the data does not announce stays out"
        );
    }

    #[test]
    fn a_row_the_data_has_is_left_alone() {
        let mut data = chinese_players();
        data.0.insert(14875, chinese(14875, "CHAR_EU_MAN_NOBLE"));
        assert_eq!(data.fill_european_players(&[14875]), 0);
        assert_eq!(data[&14875].country(), Some(0));
    }

    #[test]
    fn without_a_chinese_row_of_the_sex_nothing_is_made() {
        let mut data = CharacterData(HashMap::new());
        assert_eq!(data.fill_european_players(&[14875, 14888]), 0);
    }

    #[test]
    fn the_usable_ids_are_the_second_column() {
        assert_eq!(
            parse_usable_ids("1\t14875\n1\t14876\r\nx\ty\n\n"),
            [14875, 14876]
        );
    }

    #[test]
    fn the_european_names_are_26_and_in_id_order() {
        assert_eq!(EUROPEAN_PLAYERS.len(), 26);
        assert_eq!(EUROPEAN_PLAYERS[12], ("MAN", "WEREWOLF"));
        assert_eq!(EUROPEAN_PLAYERS[13], ("WOMAN", "NOBLE"));
    }
}
