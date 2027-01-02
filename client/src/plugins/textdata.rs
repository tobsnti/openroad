use std::collections::HashMap;
use std::hash::Hash;
use std::path::Path;
use std::time::Instant;

use bevy::app::App;
use bevy::log::{debug, error, info, warn};
use bevy::prelude::{OnEnter, Plugin, Res, ResMut, Resource, Vec3};

use crate::assets::resinfo::item_rare::{parse_table as parse_rare_effects, RareEffect};
use crate::assets::textdata::actionwnddata::{ActionCommand, ActionWndData};
use crate::assets::textdata::characterdata::{parse_usable_ids, CharacterData, CharacterDataRow};
use crate::assets::textdata::collectionbook::CollectionBookTable;
use crate::assets::textdata::dungeoninfo::{DungeonEntry, DungeonInfo};
use crate::assets::textdata::effectsound::{EffectSound, EffectSoundTable, SoundAddress};
use crate::assets::textdata::eventguide::HintRow;
use crate::assets::textdata::gameguide::{GuideIndex, GuideNode};
use crate::assets::textdata::itemdata::{ItemData, ItemDataRow};
use crate::assets::textdata::itemkinds::{ItemKindRow, ItemKinds};
use crate::assets::textdata::leveldata::LevelData;
use crate::assets::textdata::magicoption::{MagicOptionData, MagicOptionRow};
use crate::assets::textdata::magicoptionassign::MagicOptionAssign;
use crate::assets::textdata::mall::MallTable;
use crate::assets::textdata::mallmenu::{MallDivision, MallMenuTable, MallTab};
use crate::assets::textdata::masterydata::{MasteryData, MasteryInfo};
use crate::assets::textdata::messagetip::TipRow;
use crate::assets::textdata::names::TextdataNames;
use crate::assets::textdata::npcchat::{NpcChat, NpcChatEntry};
use crate::assets::textdata::npcpos::NpcPositions;
use crate::assets::textdata::optionalteleport::{OptionalTeleport, OptionalTeleportTable};
use crate::assets::textdata::quest::QuestTable;
use crate::assets::textdata::questreward::{
    QuestRewardItem, QuestRewardItems, QuestRewardMode, QuestRewardModes, QuestRewardValue,
    QuestRewardValues,
};
use crate::assets::textdata::regiontitles::RegionTitles;
use crate::assets::textdata::shops::{ShopLayout, ShopTable};
use crate::assets::textdata::siegefortressreward::FortressRewardTable;
use crate::assets::textdata::siegeplaces::FortressPlaces;
use crate::assets::textdata::skillchange::Changes;
use crate::assets::textdata::skilldata::{SkillData, SkillDataRow};
use crate::assets::textdata::skilleffect::{
    parse_skilleffect, CharacterEffects, SkillEffectTable, SkillEntry,
};
use crate::assets::textdata::skillgroup::SkillGroupTable;
use crate::assets::textdata::teleport::{GateBuilding, TeleportInfo, TeleportLink, TeleportTable};
use crate::assets::textdata::tradescale::TradeScale;
use crate::assets::textdata::uisystem::UiSystemText;
use crate::assets::textdata::visualchange::AddedModels;
use crate::assets::textdata::worldmap::WorldMapTable;
use crate::assets::textdata::zonenames::ZoneNames;
use crate::assets::textdata::zonesound::{ZoneSound, ZoneSoundTable};
use crate::features::item_sets::ItemSets;
use crate::plugins::assets::sro::{DataArchive, MediaArchive};
use crate::plugins::config::ClientConfig;
use crate::scenes::SceneState;
use bevy_pk2::prelude::Archive;
use packets::agent::entity_spawn::{RefResolver, RefType};
use sro_textdata::gameworld::{EventZone, WorldGroupSetting};
use sro_textdata::hwanleveldata::BerserkTitle;
use sro_textdata::itemeffect::ItemEffects;
use sro_textdata::optlevel::OptLevelTable;
use sro_textdata::setitem::SetItems;
use sro_textdata::siegefortress::{
    BattleRankTable, ForgeWare, Fortress, FortressBlessing, FortressCave, FortressFlag,
};
use sro_textdata::spawn::SpawnTables;
use sro_textdata::structeffect::StructEffects;
use sro_textdata::{decode_textdata, Table};

#[derive(Default)]
pub struct TextdataPlugin;

#[derive(Default)]
pub struct ClientCharacterData(Option<CharacterData>);

impl ClientCharacterData {
    /// Builds the resource straight from a table, bypassing the asset
    /// pipeline: the headless net check reads the archive itself, and tests
    /// pin data-shape regressions (e.g. #643) to real rows.
    pub(crate) fn from_table(data: CharacterData) -> Self {
        Self(Some(data))
    }

    pub fn get(&self, id: &i32) -> Option<&CharacterDataRow> {
        match &self.0 {
            Some(cd) => cd.get(id),
            None => None,
        }
    }

    /// The whole table, for consumers that scan it (monster pickers).
    pub fn data(&self) -> Option<&CharacterData> {
        self.0.as_ref()
    }

    /// See [`CharacterData::model_path`].
    pub fn model_path(&self, row: &CharacterDataRow) -> Option<String> {
        self.0.as_ref()?.model_path(row)
    }
}

#[derive(Default)]
pub struct ClientItemData(Option<ItemData>);

impl ClientItemData {
    /// Seed the resource directly, bypassing the asset pipeline (the headless
    /// net check and tests).
    pub(crate) fn from_data(data: ItemData) -> Self {
        Self(Some(data))
    }

    pub fn get(&self, id: &i32) -> Option<&ItemDataRow> {
        match &self.0 {
            Some(id_data) => id_data.get(id),
            None => None,
        }
    }

    /// The full table (for pickers/scans), `None` until loaded.
    pub fn data(&self) -> Option<&ItemData> {
        self.0.as_ref()
    }
}

/// Lets the packets crate resolve an item's class from the client-held
/// itemdata, so resolver-driven item parsing (inventory pickups) works with
/// just the item table; [`TextdataResolver`] hands its item lookups here. The
/// mapping is sro_textdata's, the one the server uses too.
impl packets::agent::character_data::ItemClassResolver for ClientItemData {
    fn item_class(&self, ref_id: u32) -> packets::agent::character_data::ItemClass {
        use packets::agent::character_data::ItemClass;
        self.data()
            .map_or(ItemClass::Unknown, |items| items.item_class(ref_id))
    }
}

/// The client's resources as [`SpawnTables`], the one mapping from a ref id
/// to its spawn record that the client and the server share.
pub struct TextdataResolver<'a> {
    pub char_data: &'a ClientCharacterData,
    pub item_data: &'a ClientItemData,
    pub teleport: &'a ClientTeleport,
    pub skill_data: &'a ClientSkillData,
}

impl TextdataResolver<'_> {
    fn tables(&self) -> SpawnTables<'_> {
        SpawnTables {
            characters: self.char_data.data(),
            items: self.item_data.data(),
            gates: self.teleport.buildings(),
            skills: self.skill_data.data(),
        }
    }
}

impl RefResolver for TextdataResolver<'_> {
    fn resolve(&self, ref_id: u32) -> RefType {
        self.tables().resolve(ref_id)
    }

    fn item_is_equipment(&self, ref_id: u32) -> bool {
        self.tables().item_is_equipment(ref_id)
    }
    fn item_is_suit(&self, ref_id: u32) -> bool {
        self.tables().item_is_suit(ref_id)
    }

    fn skill_is_aura(&self, skill_id: u32) -> bool {
        self.tables().skill_is_aura(skill_id)
    }
}

/// The itemdata classification the 0x3013 parser in `packets` asks for.
impl packets::agent::character_data::ItemClassResolver for TextdataResolver<'_> {
    fn item_class(&self, ref_id: u32) -> packets::agent::character_data::ItemClass {
        self.item_data.item_class(ref_id)
    }
}

#[derive(Default)]
pub struct ClientSkillData(Option<SkillData>);

impl ClientSkillData {
    /// Seed the resource directly, bypassing the asset pipeline (the headless
    /// net check).
    pub(crate) fn from_data(data: SkillData) -> Self {
        Self(Some(data))
    }

    pub fn get(&self, id: &i32) -> Option<&SkillDataRow> {
        match &self.0 {
            Some(sd) => sd.get(id),
            None => None,
        }
    }

    /// The code name that `skilleffect.txt` has the look and the sound of a skill under:
    /// that of the skill it is a copy of, else its own [F OpenVSRO, e404152d5].
    pub fn look(&self, id: u32) -> Option<&str> {
        let row = self.get(&(id as i32))?;
        let original = row.original().and_then(|id| self.get(&(id as i32)));
        let row = original.unwrap_or(row);
        Some(row.basic_group().unwrap_or(row.code_name()))
    }

    /// Whether the table has arrived (distinguishes "unknown skill id" from
    /// "table not loaded yet" for consumers that want to retry).
    pub fn is_loaded(&self) -> bool {
        self.0.is_some()
    }

    /// The whole table, for consumers that index/scan it (skill book rules).
    pub fn data(&self) -> Option<&SkillData> {
        self.0.as_ref()
    }

    /// Test-only table built from explicit rows.
    #[cfg(test)]
    pub(crate) fn from_rows(
        rows: impl IntoIterator<Item = (i32, crate::assets::textdata::skilldata::SkillDataRow)>,
    ) -> Self {
        Self(Some(SkillData(rows.into_iter().collect())))
    }
}

#[derive(Default)]
pub struct ClientSkillEffects(Option<SkillEffectTable>);

impl ClientSkillEffects {
    #[cfg(test)]
    pub(crate) fn from_table(table: SkillEffectTable) -> Self {
        Self(Some(table))
    }

    /// A sheet with these emissions, each by its code name, its phase, its file and its bone.
    /// Those that a character keeps, `EFFECT_AM_<codename>`, come with its row.
    #[cfg(test)]
    pub(crate) fn from_emissions(emissions: &[[&str; 4]]) -> Self {
        let row = |width: usize, cells: &[(usize, &str)]| {
            let mut row = vec![""; width];
            for &(at, cell) in cells {
                row[at] = cell;
            }
            row.join("\t")
        };
        let mut sheet = vec!["#section\tcharacterInfo".to_string()];
        let keep = |[of, ..]: &[&str; 4]| Some(row(16, &[(0, of.strip_prefix("EFFECT_AM_")?)]));
        sheet.extend(emissions.iter().filter_map(keep));
        sheet.push("#section\tskillaniset2".to_string());
        sheet.extend(
            emissions
                .iter()
                .map(|[of, ..]| row(27, &[(0, "1"), (2, of)])),
        );
        sheet.push("#section\tskilleffectset".to_string());
        sheet.extend(emissions.iter().map(|[of, phase, file, bone]| {
            row(28, &[(1, of), (2, phase), (18, file), (19, bone)])
        }));
        Self::from_table(parse_skilleffect(&sheet.join("\n")).unwrap())
    }

    /// Animation binding + effect emissions for a skill's basic-group
    /// codename (skilldata col 5), e.g. `SKILL_CH_SWORD_SMASH_A`.
    pub fn get(&self, codename: &str) -> Option<&SkillEntry> {
        let table = self.0.as_ref()?;
        table
            .by_codename
            .get(codename)
            .map(|&idx| &table.skills[idx])
    }

    /// The row of a character. Most copies of a monster have that of the monster they are
    /// copies of. Who has neither, such as a robber, has the first of the sheet, a
    /// player's [F OpenVSRO, e404152d5].
    pub fn character(&self, character: Option<&CharacterDataRow>) -> Option<&CharacterEffects> {
        let characters = &self.0.as_ref()?.characters;
        let own = character.and_then(|row| characters.get(row.code_name()));
        let original = || characters.get(character?.org_obj_code()?);
        own.or_else(original)
            .or_else(|| characters.get("CHAR_CH_MAN_ADVENTURER"))
    }

    /// The unique `.bsr` MODEL paths referenced by skill emissions (bow
    /// arrows). Preloaded so a cast's short-lived projectile doesn't lose
    /// the async load race and silently render nothing.
    pub fn model_paths(&self) -> Vec<String> {
        let Some(table) = self.0.as_ref() else {
            return Vec::new();
        };
        let mut paths: Vec<String> = table
            .skills
            .iter()
            .flat_map(|s| s.emissions.iter())
            .filter(|e| e.efp_path.ends_with(".bsr"))
            .map(|e| e.efp_path.clone())
            .collect();
        paths.sort_unstable();
        paths.dedup();
        paths
    }
}

#[derive(Default)]
pub struct ClientSkillGroups(Option<SkillGroupTable>);

impl ClientSkillGroups {
    /// Display row (skillgroup.txt Row column) of a skill series, matched by
    /// the branch's icon concept occurring in `basic_group`. `None` when no
    /// branch matches or the table has not loaded yet.
    pub fn row_for(&self, mastery: u32, basic_group: &str) -> Option<u32> {
        self.0
            .as_ref()
            .and_then(|t| t.row_for(mastery, basic_group))
    }

    /// The branch's authoritative icon asset path (`media://icon/skillgroup/
    /// <race>/pack_<concept>.ddj`, skillgroup.txt col 6), matched the same way
    /// as [`Self::row_for`]. `None` falls back to the root skill's own icon.
    pub fn icon_for(&self, mastery: u32, basic_group: &str) -> Option<String> {
        self.0
            .as_ref()
            .and_then(|t| t.branch_for(mastery, basic_group))
            .map(|branch| sro_textdata::media_path(&branch.icon))
    }
}

#[derive(Default)]
pub struct ClientMasteryData(Option<MasteryData>);

impl ClientMasteryData {
    /// Seed the resource directly, bypassing the asset pipeline (tests only).
    #[cfg(test)]
    pub(crate) fn from_data(data: MasteryData) -> Self {
        Self(Some(data))
    }

    pub fn get(&self, id: u32) -> Option<&MasteryInfo> {
        self.0.as_ref().and_then(|data| data.get(&id))
    }

    /// All masteries, unordered; callers sort by (group, tab) for the window.
    pub fn iter(&self) -> impl Iterator<Item = &MasteryInfo> {
        self.0.iter().flat_map(|data| data.values())
    }
}

#[derive(Default)]
pub struct ClientLevelData(Option<LevelData>);

impl ClientLevelData {
    /// Seed the resource directly, bypassing the asset pipeline (tests only).
    #[cfg(test)]
    pub(crate) fn from_data(data: LevelData) -> Self {
        Self(Some(data))
    }

    /// Exp required to complete the given level, from leveldata.txt.
    pub fn max_exp(&self, level: u8) -> Option<u64> {
        self.0.as_ref().and_then(|data| data.max_exp(level))
    }

    /// The EXP of a usual monster of `level` (leveldata col 5).
    pub fn mob_exp(&self, level: u8) -> Option<u32> {
        self.0.as_ref().and_then(|data| data.mob_exp(level))
    }

    /// The experience to advance from this rank of a job (leveldata col 6).
    pub fn job_exp(&self, rank: u8) -> Option<u32> {
        self.0.as_ref()?.job_exp.get(&rank).copied()
    }

    /// SP cost of raising a mastery from `level` to `level + 1` (leveldata col 2).
    pub fn mastery_sp_cost(&self, level: u8) -> Option<u32> {
        self.0.as_ref().and_then(|data| data.mastery_sp_cost(level))
    }
}

#[derive(Default)]
pub struct ClientTradeScale(Option<TradeScale>);

impl ClientTradeScale {
    /// Seed the resource directly, bypassing the asset pipeline (tests only).
    #[cfg(test)]
    pub(crate) fn from_data(data: TradeScale) -> Self {
        Self(Some(data))
    }

    /// The most pieces that have this many stars ([`TradeScale::pieces`]).
    pub fn pieces(&self, stars: usize, level: u8, is_rare: bool) -> Option<u64> {
        self.0.as_ref()?.pieces(stars, level, is_rare)
    }

    /// The least gold that a monster of this `level` drops.
    pub fn least_gold(&self, level: u8) -> Option<u32> {
        self.0.as_ref()?.least_gold(level)
    }
}

#[derive(Default)]
pub struct ClientTextNames(Option<TextdataNames>);

impl ClientTextNames {
    /// Seed the resource directly, bypassing the asset pipeline (tests only).
    #[cfg(test)]
    pub(crate) fn from_table(table: TextdataNames) -> Self {
        Self(Some(table))
    }

    /// Localized display string for an `SN_*` key, from the textdataname
    /// tables (item/mob/npc names).
    pub fn name(&self, key: &str) -> Option<&str> {
        self.0.as_ref().and_then(|names| names.get(key))
    }
}

/// Display name for an item ref id, via itemdata's `SN_*` key. Falls back to
/// the ref id so an item missing from the user's tables still has a handle.
pub(crate) fn item_name(
    item_data: &ClientItemData,
    names: &ClientTextNames,
    ref_id: u32,
) -> String {
    item_data
        .get(&(ref_id as i32))
        .and_then(|row| row.name_key())
        .and_then(|key| names.name(key))
        .map(str::to_string)
        .unwrap_or_else(|| format!("#{ref_id}"))
}

/// Tables with these items and nothing else: ref id, name and TypeIDs.
#[cfg(test)]
pub(crate) fn items_named<const N: usize>(
    items: [(u32, &str, [u8; 4]); N],
) -> (ClientItemData, ClientTextNames) {
    let key = |ref_id: u32| format!("SN_{ref_id}");
    let names = items.map(|(ref_id, name, _)| (key(ref_id), name.to_string()));
    let rows = items.map(|(ref_id, _, type_ids)| {
        let mut fields = vec![String::from("0"); 161];
        fields[5] = key(ref_id);
        for (column, id) in (9..).zip(type_ids) {
            fields[column] = id.to_string();
        }
        (ref_id as i32, crate::assets::textdata::test_row(fields))
    });
    (
        ClientItemData::from_data(ItemData(rows.into())),
        ClientTextNames::from_table(TextdataNames(names.into())),
    )
}

/// The game's own teleport destinations (`refoptionalteleport.txt`): zone key
/// plus a server-style position per row. The label comes from the zone key
/// through [`ClientTextNames`], so the list reads in the player's own
/// language and follows the installed data rather than a transcription.
#[derive(Default)]
pub struct ClientOptionalTeleports(Option<OptionalTeleportTable>);

impl ClientOptionalTeleports {
    /// The destinations in service, in the table's own order. Empty until the
    /// table has loaded — the window then offers only its own debug spots.
    pub fn active(&self) -> Vec<&OptionalTeleport> {
        self.0
            .as_ref()
            .map(|table| table.active().collect())
            .unwrap_or_default()
    }
}

#[derive(Default)]
pub struct ClientMagicOptions(Option<MagicOptionData>);

impl ClientMagicOptions {
    /// Seed the resource directly, bypassing the asset pipeline (tests only).
    #[cfg(test)]
    pub(crate) fn from_data(data: MagicOptionData) -> Self {
        Self(Some(data))
    }

    /// Options with these numbers, names and tags (tests only).
    #[cfg(test)]
    pub(crate) fn of(options: &[(u32, &str, [u8; 4])]) -> Self {
        let rows = options.iter().map(|(id, codename, tag)| {
            let mut columns = vec![String::from("0"); 49];
            (columns[0], columns[1]) = ("1".into(), id.to_string());
            (columns[2], columns[3]) = (codename.to_string(), "+".into());
            columns[7] = u32::from_be_bytes(*tag).to_string();
            (*id, crate::assets::textdata::test_row(columns))
        });
        Self::from_data(MagicOptionData(rows.collect()))
    }

    /// Definition of an item magic option by its id (a `MagicParam.kind`).
    pub fn get(&self, id: u32) -> Option<&MagicOptionRow> {
        self.0.as_ref().and_then(|data| data.get(&id))
    }

    /// The option with this code name, of the lowest degree that has one.
    pub fn named(&self, codename: &str) -> Option<&MagicOptionRow> {
        self.0.as_ref()?.degrees(codename).into_iter().next()
    }

    /// What `stone`, a magic stone, gives to equipment of its own degree.
    pub fn given_by(&self, stone: &ItemDataRow) -> Option<&MagicOptionRow> {
        self.0.as_ref()?.given_by(stone)
    }
}

/// The alchemy legality table (`magicoptionassign.txt`).
#[derive(Default)]
pub struct ClientMagicOptionAssign(Option<MagicOptionAssign>);

impl ClientMagicOptionAssign {
    /// Seed the resource directly, bypassing the asset pipeline (tests only).
    #[cfg(test)]
    pub(crate) fn from_table(table: MagicOptionAssign) -> Self {
        Self(Some(table))
    }

    /// Whether this attribute may go on this item class; `None` where the
    /// table does not decide (see [`MagicOptionAssign::permits`]).
    pub fn permits(&self, tid3: u32, tid4: u32, attr: &str) -> Option<bool> {
        self.0
            .as_ref()
            .and_then(|table| table.permits(tid3, tid4, attr))
    }

    /// The attributes an item class may carry, for a window that wants to
    /// show the whole list rather than ask about one stone.
    pub fn allowed(&self, tid3: u32, tid4: u32) -> Option<&[String]> {
        self.0.as_ref().and_then(|table| table.allowed(tid3, tid4))
    }
}

/// Whether this alchemy stone may be fused onto this item, as the player's own
/// tables decide it: the stone names its `MATTR_*`, the target names its class,
/// and `magicoptionassign.txt` holds the pairing.
///
/// `None` is "the data does not say" and keeps its three causes apart only in
/// the sense that all three are undecided: the stone is not a magic stone (an
/// elemental `NATTR_*` attribute stone, or any other item), the target class
/// has no row, or the attribute appears nowhere in the table.
pub fn alchemy_fusion_allowed(
    assign: &ClientMagicOptionAssign,
    stone: &ItemDataRow,
    target: &ItemDataRow,
) -> Option<bool> {
    let attr = stone.magic_stone_attribute()?;
    let (_, _, tid3, tid4) = target.type_ids()?;
    assign.permits(tid3, tid4, attr)
}

#[derive(Default)]
pub struct ClientRareEffects(std::collections::HashMap<String, Vec<RareEffect>>);

impl ClientRareEffects {
    /// The rare auras for an item by its code name — the `ItemRare.txt`
    /// (raretype) aura followed by the `ItemOptionEfp.txt` (enchant) one, both
    /// attached when the item is worn.
    pub fn get(&self, code: &str) -> &[RareEffect] {
        self.0.get(code).map_or(&[], Vec::as_slice)
    }
}

/// The action window's command table (`actionwnddata.txt`). Its slots are keyed
/// on `(group, index)` — the layout's `CommandID` is not unique (see
/// `assets/textdata/actionwnddata.rs`).
#[derive(Default)]
pub struct ClientActionCommands(Option<ActionWndData>);

impl ClientActionCommands {
    #[cfg(test)]
    pub(crate) fn from_table(table: ActionWndData) -> Self {
        Self(Some(table))
    }

    /// The live command with this id.
    pub fn get(&self, command_id: u32) -> Option<&ActionCommand> {
        self.0.as_ref().and_then(|table| table.get(command_id))
    }

    /// The live command in `index` of `group`, or `None` for an unassigned slot.
    pub fn slot(&self, group: u8, index: u8) -> Option<&ActionCommand> {
        self.0.as_ref().and_then(|table| table.slot(group, index))
    }
}

/// The Item Mall's menu table (`mallitemmenulistdata.txt`): which tabs exist,
/// in which order, with which string key and icon, plus the lists of its main
/// page, each with the bit of the goods that stand in it.
#[derive(Default)]
pub struct ClientMallMenu(Option<MallMenuTable>);

impl ClientMallMenu {
    /// Test-only: build the resource from transcribed rows, so a caller's tab
    /// logic is pinned against the table instead of against its own output.
    #[cfg(test)]
    pub(crate) fn from_table(table: MallMenuTable) -> Self {
        Self(Some(table))
    }

    /// The tabs the table puts in service, in authored order. Empty when the
    /// table has not loaded — the window then draws no tabs rather than a
    /// hand-copied list of them.
    pub fn tabs(&self) -> Vec<&MallTab> {
        self.0
            .as_ref()
            .map(|table| table.active_tabs().collect())
            .unwrap_or_default()
    }

    /// The lists of the main page that the table puts in service, in authored
    /// order.
    pub fn lists(&self) -> impl Iterator<Item = &MallDivision> {
        self.0.iter().flat_map(|table| table.active_divisions())
    }
}

/// The talisman collection book (`collectionbook_theme.txt` + its item
/// sibling) — the whole book's content, entirely client-side.
#[derive(Default)]
pub struct ClientCollectionBook(Option<CollectionBookTable>);

impl ClientCollectionBook {
    #[cfg(test)]
    pub(crate) fn from_table(table: CollectionBookTable) -> Self {
        Self(Some(table))
    }

    pub fn table(&self) -> Option<&CollectionBookTable> {
        self.0.as_ref()
    }
}

#[derive(Default)]
pub struct ClientUiStrings(Option<UiSystemText>);

/// The window service looks its text keys up here.
impl sro_ui::windows::UiStringsSource for Tables {
    fn ui_strings(&self) -> &dyn sro_ui::strings::UiStrings {
        &self.ui_strings
    }
}

impl sro_ui::strings::UiStrings for ClientUiStrings {
    fn get(&self, key: &str) -> Option<&str> {
        ClientUiStrings::get(self, key)
    }
}

impl ClientUiStrings {
    /// Test-only table built from explicit rows. Exists so a caller's key logic
    /// can be pinned against **transcribed** keys instead of against its own
    /// output. Asserting that `explanation_key(..)` starts with
    /// `"UIO_NEWCHAR_EXPLANATION_"` only restates `str::replace`.
    #[cfg(test)]
    pub(crate) fn from_rows(rows: &[(&str, &str)]) -> Self {
        Self(Some(crate::assets::textdata::uisystem::UiSystemText(
            rows.iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
        )))
    }

    /// Test-only table parsed from **real** `textuisystem.txt` rows
    /// (`enabled \t KEY \t … \t English`) through the production parser.
    ///
    /// Complements [`from_rows`]: that one pins explicit key/value pairs, this
    /// one pins the *file format* too, so a test cannot pass because it
    /// hand-fed the pairs the code already produces.
    #[cfg(test)]
    pub(crate) fn from_tsv(content: &str) -> Self {
        Self(Some(
            crate::assets::textdata::uisystem::UiSystemText::parse(content).unwrap(),
        ))
    }

    /// Localized UI string for a `UIIT_*`-style key, from textuisystem.txt.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.as_ref().and_then(|strings| strings.get(key))
    }

    /// Lookup with a hardcoded fallback for when the table is missing the key
    /// (or has not loaded, e.g. in offline preview scenes). Fallback hits on a
    /// loaded table are logged so stale keys surface during playtests.
    pub fn get_or<'a>(&'a self, key: &str, fallback: &'a str) -> &'a str {
        match self.get(key) {
            Some(value) => value,
            None => {
                if self.0.is_some() {
                    bevy::log::debug!("textuisystem: no entry for {key}, using \"{fallback}\"");
                }
                fallback
            }
        }
    }

    /// [`Self::get_or`] with the row's markup resolved, for the rows that carry
    /// it — see [`plain_text`]. Use this for message bodies and notices; plain
    /// labels are unaffected either way.
    pub fn get_plain_or(&self, key: &str, fallback: &str) -> String {
        plain_text(self.get_or(key, fallback))
    }

    /// [`Self::get_plain_or`] for rows that have to read as a **sentence**:
    /// an unfilled row is treated as a miss, not as the message.
    ///
    /// Idea: this data set leaves unfilled rows as a bare `0` rather than as an
    /// empty column — 339 of its 5324 rows resolve to exactly `"0"`, among them
    /// `UIIO_CLIENT_START_CONTENT_FAIL_BILLING_FAILED`, the text for login
    /// error `0x0B`. Preferring the row there hands the player the digit `0` as
    /// the explanation of a failed login. Labels keep [`Self::get_plain_or`],
    /// because a bare number is a perfectly good label.
    pub fn get_message_or(&self, key: &str, fallback: &str) -> String {
        match self.get(key) {
            Some(value) if !is_unfilled_row(value) => plain_text(value),
            Some(value) => {
                bevy::log::debug!(
                    "textuisystem: {key} is unfilled ({value:?}), using the fallback"
                );
                plain_text(fallback)
            }
            None => self.get_plain_or(key, fallback),
        }
    }
}

/// A row that carries no sentence: empty, or digits only — the shape this data
/// set uses for an unfilled entry. Deliberately narrow: anything with a letter
/// in it is the data's message, however odd it looks, and stays untouched.
fn is_unfilled_row(value: &str) -> bool {
    let value = value.trim();
    value.is_empty() || value.chars().all(|c| c.is_ascii_digit())
}

/// Flatten one textuisystem row's markup into text a Bevy `Text` node can show.
///
/// Idea: a large minority of textuisystem's rows are authored for the original's
/// `CIFPML` rich-text control, not for a plain label — they carry `<sml2>`,
/// `<br>` and `<font …>` tags (93 rows use
/// the `sml2` dialect). A plain `Text` node renders those tags **literally**, so
/// the user sees the markup. We do not implement CIFPML; the honest reduction is
/// to keep the authored line breaks (`<br>`) and drop the rest of the markup,
/// which leaves markup-free rows byte-identical.
///
/// Deliberately not a general HTML parser: the dialect is a closed set of tags
/// in shipped data, and anything unterminated is passed through untouched rather
/// than swallowed.
pub fn plain_text(pml: &str) -> String {
    let mut out = String::with_capacity(pml.len());
    let mut rest = pml;
    while let Some(open) = rest.find('<') {
        let Some(len) = rest[open..].find('>') else {
            break;
        };
        out.push_str(&rest[..open]);
        let tag = rest[open + 1..open + len].trim_end_matches('/');
        let tail = &rest[open + len + 1..];
        if tag.eq_ignore_ascii_case("br") {
            out.push('\n');
        } else if tag.eq_ignore_ascii_case("/sml2") && !tail.trim().is_empty() {
            // `</sml2>` closes a size run, and the next run starts a new line.
            // Only when text actually follows: of the 91 shipped rows that carry
            // the tag, 90 END with it, so an unconditional break would append a
            // trailing newline to all ninety.
            out.push('\n');
        } else if tag.eq_ignore_ascii_case("/font") || tag.eq_ignore_ascii_case("/strong") {
            // Ours: the shipped rows leave out the space where a word in another colour
            // or in bold ends, and here nothing else tells the two words apart.
            let word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
            if word(out.chars().next_back()) && word(tail.chars().next()) {
                out.push(' ');
            }
        }
        rest = tail;
    }
    out.push_str(rest);
    out
}

#[derive(Default)]
pub struct ClientShops(Option<ShopTable>);

impl ClientShops {
    /// Seed the resource directly, bypassing the asset pipeline (tests only).
    #[cfg(test)]
    pub(crate) fn from_table(table: ShopTable) -> Self {
        Self(Some(table))
    }

    /// The denormalized inventory of a shop that has no NPC, by its store
    /// codename — the item mall's five storefronts (`MALL_CONSUME`,
    /// `MALL_AVATAR`, `MALL_PET`, `MALL_PREMIUM`, `MALL_ARCHEMY`), which is
    /// the same key `mallitemmenulistdata.txt` gives the mall's menu entries.
    pub fn shop_for_store(&self, store_codename: &str) -> Option<&ShopLayout> {
        self.0
            .as_ref()
            .and_then(|shops| shops.store(store_codename))
    }

    /// The denormalized shop inventory of an NPC, by its characterdata
    /// codename.
    pub fn shop_for_npc(&self, npc_codename: &str) -> Option<&ShopLayout> {
        self.0.as_ref().and_then(|table| table.get(npc_codename))
    }
}

/// Itemdata codename → ref id, built once when the item table arrives (the
/// shop chain references items by codename; scanning 40k rows per lookup
/// would be silly).
#[derive(Default)]
pub struct ClientItemIndex(std::collections::HashMap<String, i32>);

impl ClientItemIndex {
    /// Seed the index directly, bypassing the asset pipeline (tests only).
    #[cfg(test)]
    pub(crate) fn from_pairs<I: IntoIterator<Item = (String, i32)>>(pairs: I) -> Self {
        Self(pairs.into_iter().collect())
    }

    pub fn id(&self, codename: &str) -> Option<i32> {
        self.0.get(codename).copied()
    }
}

/// Characterdata codename → ref id, the mirror of [`ClientItemIndex`] for the
/// character table.
///
/// Built for the same reason: the GM commands name a monster by codename
/// (`/loadmonster`, `/zoe2`), and without an index that is a linear scan of
/// ~14k rows per lookup — which is what `ClientCharacterData::model_path`
/// still does for its one-off resolve.
#[derive(Default)]
pub struct ClientCharacterIndex(std::collections::HashMap<String, i32>);

impl ClientCharacterIndex {
    /// Seed the index directly, bypassing the asset pipeline (tests only).
    #[cfg(test)]
    pub(crate) fn from_pairs<I: IntoIterator<Item = (String, i32)>>(pairs: I) -> Self {
        Self(pairs.into_iter().collect())
    }

    pub fn id(&self, codename: &str) -> Option<i32> {
        self.0.get(codename).copied()
    }
}

#[derive(Default)]
pub struct ClientWorldMap(Option<WorldMapTable>);

impl ClientWorldMap {
    /// Seed the resource directly, bypassing the asset pipeline (tests only).
    #[cfg(test)]
    pub(crate) fn from_table(table: WorldMapTable) -> Self {
        Self(Some(table))
    }

    pub fn table(&self) -> Option<&WorldMapTable> {
        self.0.as_ref()
    }
}

/// `regioninfo.txt` x `effectenvsnd.txt` — which zone a region id belongs to
/// and what that zone sounds like (EP-22.1). Playback lives elsewhere.
#[derive(Default)]
pub struct ClientZoneSounds(pub(crate) Option<ZoneSoundTable>);

// Consumed by the playback half (#771).
#[allow(dead_code)]
impl ClientZoneSounds {
    /// Zone at a sector-local position; `RECT` claims beat the sector's `ALL`
    /// background (`assets::textdata::zonesound`).
    pub fn zone_at(&self, region_id: u16, local_x: f32, local_z: f32) -> Option<&ZoneSound> {
        self.0
            .as_ref()
            .and_then(|t| t.zone_at(region_id, local_x, local_z))
    }

    /// Zone owning a whole sector, for callers that only have a region id.
    pub fn zone_for_region(&self, region_id: u16) -> Option<&ZoneSound> {
        self.0.as_ref().and_then(|t| t.zone_for_region(region_id))
    }
}

/// `effectsound.txt` — the SFX registry (EP-22.2): an address tuple resolves
/// to a `.wav` under `Data.pk2:prim/snd/` plus the row's own volume, so a call
/// site plays what the data says instead of a hard-coded path.
#[derive(Default)]
pub struct ClientEffectSounds(Option<EffectSoundTable>);

impl ClientEffectSounds {
    /// Wrap a parsed table. The loader uses it, and so does any test that
    /// needs the registry answered without standing up the asset pipeline —
    /// the tuple field is private, so without this the only reachable state
    /// from another module was "table not loaded", which is exactly the arm a
    /// sound test must *not* take.
    pub fn from_table(table: EffectSoundTable) -> Self {
        Self(Some(table))
    }

    /// First row registered at an address, or `None` while the table is still
    /// loading / when the data does not name that sound.
    pub fn first(&self, address: &SoundAddress) -> Option<&EffectSound> {
        self.0.as_ref().and_then(|t| t.first(address))
    }

    /// Every variant at an address, in file order (the equip/skill wiring of
    /// the follow-up tickets picks among them).
    pub fn sounds(&self, address: &SoundAddress) -> &[EffectSound] {
        self.0.as_ref().map(|t| t.sounds(address)).unwrap_or(&[])
    }

    pub fn is_loaded(&self) -> bool {
        self.0.is_some()
    }
}

#[derive(Default)]
pub struct ClientDungeonInfo(Option<DungeonInfo>);

impl ClientDungeonInfo {
    /// Dungeon entry for a dungeon-flagged region id (`0x8000 | id`).
    pub fn by_region(&self, region_id: u16) -> Option<&DungeonEntry> {
        self.0.as_ref().and_then(|info| info.by_region(region_id))
    }

    /// All dungeons, ordered by id (for pickers).
    pub fn entries(&self) -> impl Iterator<Item = &DungeonEntry> {
        self.0.iter().flat_map(|info| info.entries())
    }
}

#[derive(Default)]
pub struct ClientTeleport(Option<TeleportTable>);

impl ClientTeleport {
    /// The resource from a parsed table, for the headless net check.
    pub(crate) fn from_table(table: TeleportTable) -> Self {
        Self(Some(table))
    }

    /// The teleporter id + outgoing links of the teleporter owned by an NPC/
    /// building characterdata ref id.
    pub fn destinations(&self, owner_ref: i32) -> Option<(u32, &[TeleportLink])> {
        self.0
            .as_ref()
            .and_then(|table| table.destinations(owner_ref))
    }

    /// Display info of a teleporter id (destination naming).
    pub fn info(&self, id: u32) -> Option<&TeleportInfo> {
        self.0.as_ref().and_then(|table| table.info.get(&id))
    }

    /// Display key (`SN_NPC_*_GATE`) of a gate building's ref id — gate refs
    /// have no characterdata rows, so the spawn path names them from here.
    pub fn owner_name_key(&self, owner_ref: i32) -> Option<&str> {
        self.0
            .as_ref()
            .and_then(|table| table.buildings.get(&owner_ref))
            .map(|building| building.name_key.as_str())
    }

    /// Codename (`STORE_CH_GATE`) of a gate building's ref id — the dialog's
    /// npcchat/speech lookup key when characterdata has no row.
    pub fn owner_codename(&self, owner_ref: i32) -> Option<&str> {
        self.0
            .as_ref()
            .and_then(|table| table.buildings.get(&owner_ref))
            .map(|building| building.codename.as_str())
    }

    /// The model of a gate building that does not stand on the map.
    pub fn owner_model(&self, owner_ref: i32) -> Option<&str> {
        let buildings = &self.0.as_ref()?.buildings;
        buildings.get(&owner_ref)?.model.as_deref()
    }

    /// How high a gate building is, and how far it reaches to each side.
    pub fn owner_size(&self, owner_ref: i32) -> Option<(f32, f32)> {
        let building = self.0.as_ref()?.buildings.get(&owner_ref)?;
        Some((building.height, building.radius))
    }

    /// The fortress that the building belongs to, by its codename.
    pub fn owner_fortress(&self, owner_ref: i32) -> Option<&str> {
        let table = self.0.as_ref()?;
        table.buildings.get(&owner_ref)?.fortress.as_deref()
    }

    /// The whole table, for consumers that scan rows (the offline dungeon
    /// gates walk every owner-ref-0 circle gate).
    pub fn table(&self) -> Option<&TeleportTable> {
        self.0.as_ref()
    }

    /// The gate buildings by ref id, `None` until loaded.
    pub fn buildings(&self) -> Option<&std::collections::HashMap<i32, GateBuilding>> {
        self.0.as_ref().map(|table| &table.buildings)
    }
}

#[derive(Default)]
pub struct ClientSpeechText(Option<UiSystemText>);

impl ClientSpeechText {
    #[cfg(test)]
    pub(crate) fn from_rows(rows: &[(&str, &str)]) -> Self {
        let rows = rows.iter();
        let rows = rows.map(|(key, text)| (key.to_string(), text.to_string()));
        Self(Some(UiSystemText(rows.collect())))
    }

    /// The text of an `SN_*` key: a name or a greeting
    /// (`textquest_speech&name.txt`), or what an NPC says about a quest
    /// (`textquest_queststring.txt`).
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.as_ref().and_then(|strings| strings.get(key))
    }
}

#[derive(Default)]
pub struct ClientNpcChat(Option<NpcChat>);

impl ClientNpcChat {
    /// The dialog speech string ids of an NPC, by its characterdata codename.
    pub fn get(&self, codename: &str) -> Option<&NpcChatEntry> {
        self.0.as_ref().and_then(|chat| chat.get(codename))
    }
}

/// The tree of item kinds that the merchant for consigned goods is searched by
/// (`fmncategorytreedata.txt`).
#[derive(Default)]
pub struct ClientItemKinds(Option<ItemKinds>);

impl ClientItemKinds {
    pub fn kinds(&self) -> impl Iterator<Item = &ItemKindRow> {
        self.0.iter().flat_map(|tree| tree.kinds())
    }

    /// The parts of the kind with this key.
    pub fn parts<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a ItemKindRow> {
        self.0.iter().flat_map(move |tree| tree.parts(kind))
    }
}

/// The authored NPC spawn positions (`npcpos.txt`).
#[derive(Default)]
pub struct ClientNpcPos(Option<NpcPositions>);

impl ClientNpcPos {
    /// Seed the resource directly, bypassing the asset pipeline (tests only).
    #[cfg(test)]
    pub(crate) fn from_table(table: NpcPositions) -> Self {
        Self(Some(table))
    }

    /// The region of an NPC or a monster, and its place in it.
    pub fn get(&self, ref_id: i32) -> Option<(u16, Vec3)> {
        self.0.as_ref()?.get(ref_id)
    }
}

/// Quest reward tables (`refqusetreward.txt` + `refquestrewarditems.txt`).
#[derive(Default)]
pub struct ClientQuestRewards(Option<(QuestRewardModes, QuestRewardValues, QuestRewardItems)>);

impl ClientQuestRewards {
    fn mode(&self, quest: u32) -> QuestRewardMode {
        let modes = self.0.as_ref().map(|(modes, _, _)| modes.get(quest));
        modes.unwrap_or_default()
    }

    /// Whether the player gets one of the items, which it chooses, and not all.
    pub fn choose_one(&self, quest: u32) -> bool {
        self.mode(quest).choose_one
    }

    /// What the quest pays (`refqusetreward.txt` columns 10 to 14), `None` for
    /// an id the table does not carry.
    pub fn values(&self, quest: u32) -> Option<QuestRewardValue> {
        self.0.as_ref().and_then(|(_, values, _)| values.get(quest))
    }

    /// All items of the quest, of both countries; [`Tables::quest_items`] has those of
    /// a character.
    pub fn items(&self, quest: u32) -> &[QuestRewardItem] {
        match &self.0 {
            Some((_, _, items)) => items.items(quest),
            None => &[],
        }
    }
}

/// The quest structure tables (`questdata.txt` + `questcontentsdata.txt`) —
/// journal decoration only: the active set itself comes off the wire, and this
/// table does not cover every id the server can send.
#[derive(Default)]
pub struct ClientQuestTable(Option<QuestTable>);

impl ClientQuestTable {
    /// Seed the resource directly, bypassing the asset pipeline (tests only).
    #[cfg(test)]
    pub(crate) fn from_table(table: QuestTable) -> Self {
        Self(Some(table))
    }

    /// The parsed table, `None` until `questdata.txt` has loaded. Read by the
    /// quest journal (`hud::quest`).
    pub fn table(&self) -> Option<&QuestTable> {
        self.0.as_ref()
    }
}

/// The in-game help book (#575): the `gameguidedata.txt` tree and the
/// `texthelp.txt` bodies behind it. Two files, one resource, because a guide
/// node without its body is not usable on its own.
#[derive(Default)]
pub struct ClientGameGuide {
    index: Option<GuideIndex>,
    bodies: Option<UiSystemText>,
}

impl ClientGameGuide {
    #[cfg(test)]
    pub(crate) fn from_index(index: GuideIndex) -> Self {
        Self {
            index: Some(index),
            bodies: None,
        }
    }

    /// The guide tree in file order, empty until `gameguidedata.txt` loads.
    pub fn nodes(&self) -> &[GuideNode] {
        self.index
            .as_ref()
            .map(|i| i.nodes.as_slice())
            .unwrap_or(&[])
    }

    /// The page body for a node, with the CIFPML markup reduced the same way
    /// every other markup-carrying table is ([`plain_text`]).
    pub fn body(&self, node: &GuideNode) -> Option<String> {
        self.text(node.body_key.as_deref()?)
    }

    /// The text that `texthelp.txt` has for `key`, a page or a tip, without its markup.
    pub fn text(&self, key: &str) -> Option<String> {
        self.bodies.as_ref()?.get(key).map(plain_text)
    }

    /// The drawer label for a node: the `SRO_GGW_MENU_*` string when
    /// `texthelp.txt` carries one, else the row's own authored title — which
    /// is Korean, and is all the data has for a row whose menu key is missing.
    /// Falling back to the title rather than to an empty row keeps an
    /// unresolved key visible instead of silently deleting a navigation entry.
    pub fn menu_label(&self, node: &GuideNode) -> String {
        node.menu_key
            .as_deref()
            .and_then(|key| self.bodies.as_ref()?.get(key))
            .map(plain_text)
            .unwrap_or_else(|| node.title.clone())
    }
}

/// The tips of the system window (`messagetipdata.txt`).
#[derive(Default)]
pub struct ClientTips(Vec<TipRow>);

impl ClientTips {
    /// The keys of those for a character of `country` (0 China, 1 Europe) at `level`.
    pub fn of(&self, country: u32, level: u8) -> Vec<&str> {
        let tips = self.0.iter().filter(|tip| tip.is_for(country, level));
        tips.map(|tip| tip.text.as_str()).collect()
    }
}

/// What the hints for new players come with (`eventguidedata.txt`).
#[derive(Default)]
pub struct ClientHints(Vec<HintRow>);

impl ClientHints {
    #[cfg(test)]
    pub(crate) fn from_rows(rows: Vec<HintRow>) -> Self {
        Self(rows)
    }

    /// The hint that comes with `which` of the things of `kind`.
    pub fn of(&self, kind: u8, which: &str) -> Option<&HintRow> {
        let mut rows = self.0.iter();
        rows.find(|row| row.kind == kind && row.which == which)
    }
}

#[derive(Default)]
pub struct ClientZoneNames(Option<ZoneNames>);

impl ClientZoneNames {
    #[cfg(test)]
    pub(crate) fn from_table(table: ZoneNames) -> Self {
        Self(Some(table))
    }

    /// Area name for a region id, from textzonename.txt.
    pub fn name(&self, region: u16) -> Option<&str> {
        self.0.as_ref().and_then(|names| names.name(region))
    }
}

/// The client's tables: one resource, read once from the
/// player's PK2 archives when the app enters its loading scene. A field is the
/// table's access type with the lookups its callers use. A table whose files
/// do not read stays empty and says why in the log, as a failed asset did.
#[derive(Resource, Default)]
pub struct Tables {
    pub action_commands: ClientActionCommands,
    pub added_models: AddedModels,
    pub changes: Changes,
    pub character_data: ClientCharacterData,
    pub character_index: ClientCharacterIndex,
    pub battle_ranks: BattleRankTable,
    pub berserk_titles: Table<BerserkTitle>,
    pub collection_book: ClientCollectionBook,
    pub dungeon_info: ClientDungeonInfo,
    pub effect_sounds: ClientEffectSounds,
    /// The places of a world where something stands that can change, as a door.
    pub event_zones: Table<EventZone>,
    /// What the smiths and the trainers of the fortresses make.
    pub forge_wares: Table<ForgeWare>,
    pub fortress_blessings: Table<FortressBlessing>,
    pub fortress_caves: Table<FortressCave>,
    pub fortress_flags: Table<FortressFlag>,
    pub fortress_places: FortressPlaces,
    pub fortress_rewards: FortressRewardTable,
    pub fortresses: Table<Fortress>,
    pub game_guide: ClientGameGuide,
    pub hints: ClientHints,
    pub item_data: ClientItemData,
    pub item_effects: ItemEffects,
    pub item_index: ClientItemIndex,
    pub item_kinds: ClientItemKinds,
    pub item_sets: ItemSets,
    pub level_data: ClientLevelData,
    // Read by `alchemy_fusion_allowed` once the alchemy window asks it.
    #[allow(dead_code)]
    pub magic_option_assign: ClientMagicOptionAssign,
    pub magic_options: ClientMagicOptions,
    /// Its shops as a buy names them, and its packages. Their goods are in
    /// [`Self::shops`].
    pub mall: MallTable,
    pub mall_menu: ClientMallMenu,
    pub mastery_data: ClientMasteryData,
    pub npc_chat: ClientNpcChat,
    pub npc_pos: ClientNpcPos,
    pub opt_levels: OptLevelTable,
    pub optional_teleports: ClientOptionalTeleports,
    pub quest_rewards: ClientQuestRewards,
    pub quest_table: ClientQuestTable,
    pub rare_effects: ClientRareEffects,
    pub region_titles: RegionTitles,
    pub shops: ClientShops,
    pub skill_data: ClientSkillData,
    pub skill_effects: ClientSkillEffects,
    pub skill_groups: ClientSkillGroups,
    pub speech_text: ClientSpeechText,
    pub struct_effects: StructEffects,
    pub teleport: ClientTeleport,
    pub text_names: ClientTextNames,
    pub tips: ClientTips,
    pub trade_scale: ClientTradeScale,
    pub ui_strings: ClientUiStrings,
    /// What a wait for worlds that belong together looks like and is called.
    pub world_groups: Table<WorldGroupSetting>,
    pub world_map: ClientWorldMap,
    pub zone_names: ClientZoneNames,
    pub zone_sounds: ClientZoneSounds,
}

type Read<T> = Result<T, Box<dyn std::error::Error>>;

/// `read`'s table, or `None` with the reason in the log.
fn table<T>(name: &str, read: impl FnOnce() -> Read<T>) -> Option<T> {
    read()
        .inspect_err(|why| error!("table {name} not read: {why}"))
        .ok()
}

/// One file of an archive.
fn bytes(archive: &Archive, path: &str) -> Read<Vec<u8>> {
    Ok(archive
        .read_file_bytes(Path::new(path))
        .ok_or_else(|| format!("{path} is not in the archive"))?)
}

/// One text file of an archive, decoded.
fn text(archive: &Archive, path: &str) -> Read<String> {
    Ok(decode_textdata(&bytes(archive, path)?))
}

/// A table split over the files its master file lists, one name a line. A
/// shard that does not read is left out with a warning, as the asset chain did.
fn sharded<K: Eq + Hash, V>(
    textdata: &impl Fn(&str) -> Read<String>,
    master: &str,
    parse: impl Fn(&str) -> Read<HashMap<K, V>>,
) -> Read<HashMap<K, V>> {
    let mut rows = HashMap::new();
    for shard in textdata(master)?
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        let shard = shard.to_lowercase();
        match textdata(shard.as_str()).and_then(|content| parse(&content)) {
            Ok(part) => rows.extend(part),
            Err(why) => warn!("{master}: shard {shard} not read ({why}); its rows are absent"),
        }
    }
    Ok(rows)
}

impl Tables {
    /// The fortress whose town the part of the world `part` of `regioncode.txt` is.
    pub fn fortress_of_town(&self, part: &str) -> Option<&Fortress> {
        self.fortress(&self.fortress_rewards.of_town(part)?.codename)
    }

    pub fn fortress(&self, codename: &str) -> Option<&Fortress> {
        let mut fortresses = self.fortresses.rows().iter();
        fortresses.find(|row| row.codename == codename)
    }

    /// The fortress whose tax is on what this NPC or gate sells.
    pub fn taxed_by(&self, ref_id: i32) -> Option<&Fortress> {
        let npc = self.character_data.get(&ref_id);
        let npc = npc.and_then(|row| row.fortress());
        self.fortress(npc.or_else(|| self.teleport.owner_fortress(ref_id))?)
    }

    /// The title that a character of the `model` has with this level of the berserk.
    pub fn berserk_title(&self, level: u8, model: u32) -> Option<&str> {
        let model = self.character_data.get(&(model as i32))?;
        let title = self.berserk_titles.get(level.into())?;
        self.ui_strings
            .get(title.texts.get(model.country()? as usize)?)
    }

    /// The items of a quest for a character of `country`, which gets them all or chooses one
    /// of them. A quest with items for both countries shows it those of its own [F OpenVSRO,
    /// e404152d5].
    pub fn quest_items(&self, quest: u32, country: u32) -> Vec<QuestRewardItem> {
        let all = self.quest_rewards.items(quest).iter();
        if !self.quest_rewards.mode(quest).own_country {
            return all.cloned().collect();
        }
        let is_own = |item: &QuestRewardItem| {
            let id = self.item_index.id(&item.codename);
            let row = id.and_then(|id| self.item_data.get(&id));
            row.and_then(|row| row.country()) == Some(country)
        };
        all.filter(|item| is_own(item)).cloned().collect()
    }

    /// The models of a worn item: its own, and what it brings on top, such as wings.
    pub fn models(&self, item: &ItemDataRow) -> Vec<String> {
        let own = item.resource_path();
        let added = self.added_models.of(item.code_name());
        let added = added.map(|path| format!("data://{path}"));
        // Some rows only name the item's own model once more.
        let added = added.filter(|added| {
            let is_own = own.as_ref().map(|own| own.eq_ignore_ascii_case(added));
            is_own != Some(true)
        });
        own.into_iter().chain(added).collect()
    }

    /// Every table from the player's archives: `media` holds the textdata
    /// folder, `data` the two tables that sit outside it.
    pub fn read(media: &Archive, data: &Archive, fill_european_players: bool) -> Self {
        let textdata = |name: &str| text(media, &format!("server_dep/silkroad/textdata/{name}"));
        let action_commands = table("actionwnddata", || {
            Ok(ActionWndData::parse(&textdata("actionwnddata.txt")?)?)
        });
        let added_models = table("charactervisualchange", || {
            Ok(AddedModels::parse(&textdata("charactervisualchange.txt")?)?)
        });
        let changes = table("charactervisualchange", || {
            Ok(Changes::parse(&textdata("charactervisualchange.txt")?)?)
        });
        let character_data = table("characterdata", || {
            let mut rows = CharacterData(sharded(&textdata, "characterdata.txt", |content| {
                Ok(CharacterData::parse_shard(content)?.0)
            })?);
            if fill_european_players {
                let usable = parse_usable_ids(&textdata("usableresobjiddata.txt")?);
                let added = rows.fill_european_players(&usable);
                info!("characterdata: {added} European player rows filled from the usable ids");
            }
            Ok(rows)
        });
        // The theme file and its item sibling are one table, as the original reads them.
        let collection_book = table("collectionbook", || {
            Ok(CollectionBookTable::parse(
                &textdata("collectionbook_theme.txt")?,
                &textdata("collectionbook_item.txt")?,
            )?)
        });
        let dungeon_info = table("dungeoninfo", || {
            Ok(DungeonInfo::parse(&text(data, "dungeon/dungeoninfo.txt")?)?)
        });
        let effect_sounds = table("effectsound", || {
            Ok(EffectSoundTable::parse(&textdata("effectsound.txt")?)?)
        });
        let guide_index = table("gameguidedata", || {
            Ok(GuideIndex::parse(&textdata("gameguidedata.txt")?)?)
        });
        let hints = table("eventguidedata", || {
            Ok(Table::<HintRow>::parse(&textdata("eventguidedata.txt")?)?.into_rows())
        });
        let tips = table("messagetipdata", || {
            Ok(Table::<TipRow>::parse(&textdata("messagetipdata.txt")?)?.into_rows())
        });
        let guide_bodies = table("texthelp", || {
            Ok(UiSystemText::parse(&textdata("texthelp.txt")?)?)
        });
        let item_data = table("itemdata", || {
            Ok(ItemData(sharded(&textdata, "itemdata.txt", |content| {
                Ok(ItemData::parse_shard(content)?.0)
            })?))
        });
        let item_effects = table("itemeffect", || {
            Ok(ItemEffects::parse(&textdata("itemeffect.txt")?)?)
        });
        let item_kinds = table("fmncategorytreedata", || {
            Ok(ItemKinds::parse(&textdata("fmncategorytreedata.txt")?)?)
        });
        let level_data = table("leveldata", || {
            Ok(LevelData::parse(&textdata("leveldata.txt")?)?)
        });
        let trade_scale = table("maxtradescaledata", || {
            let steps = textdata("maxtradescaledata.txt")?;
            Ok(TradeScale::parse(&steps, &textdata("levelgold.txt")?)?)
        });
        let magic_option_assign = table("magicoptionassign", || {
            Ok(MagicOptionAssign::parse(&textdata(
                "magicoptionassign.txt",
            )?)?)
        });
        let magic_options = table("magicoption", || {
            Ok(MagicOptionData::parse(&textdata("magicoption.txt")?)?)
        });
        let mall = table("refpackageitem", || {
            Ok(MallTable::parse([
                &textdata("refshopgroup.txt")?,
                &textdata("refmappingshopgroup.txt")?,
                &textdata("refpackageitem.txt")?,
                &textdata("refshopitemstockperiod.txt")?,
            ])?)
        });
        let mall_menu = table("mallitemmenulistdata", || {
            Ok(MallMenuTable::parse(&textdata(
                "mallitemmenulistdata.txt",
            )?)?)
        });
        let mastery_data = table("skillmasterydata", || {
            Ok(MasteryData::parse(&textdata("skillmasterydata.txt")?)?)
        });
        let npc_chat = table("npcchat", || Ok(NpcChat::parse(&textdata("npcchat.txt")?)?));
        let npc_pos = table("npcpos", || {
            Ok(NpcPositions::parse(&textdata("npcpos.txt")?)?)
        });
        let opt_levels = table("refabilitybyitemoptleveldata", || {
            let [levels, options, skills] = OptLevelTable::FILES.map(textdata);
            Ok(OptLevelTable::parse([&levels?, &options?, &skills?])?)
        });
        let optional_teleports = table("refoptionalteleport", || {
            Ok(OptionalTeleportTable::parse(&textdata(
                "refoptionalteleport.txt",
            )?)?)
        });
        // The mode table names no items and the item table names no mode, so
        // the pair is read together. "quset" is the archive's own spelling.
        let quest_rewards = table("refqusetreward", || {
            let modes = textdata("refqusetreward.txt")?;
            Ok((
                QuestRewardModes::parse(&modes)?,
                QuestRewardValues::parse(&modes)?,
                QuestRewardItems::parse(&textdata("refquestrewarditems.txt")?)?,
            ))
        });
        // questdata keys by quest id, questcontentsdata by codename; a journal
        // needs both because the wire carries ids our questdata does not have.
        let quest_table = table("questdata", || {
            Ok(QuestTable::parse(
                &textdata("questdata.txt")?,
                &textdata("questcontentsdata.txt")?,
            )?)
        });
        // Two aura layers per rare item: the raretype glow, then the enchant.
        let rare_effects = table("itemrare", || {
            let mut merged: HashMap<String, Vec<RareEffect>> = HashMap::new();
            for path in ["resinfo/ItemRare.txt", "resinfo/ItemOptionEfp.txt"] {
                for (code, effects) in parse_rare_effects(&bytes(media, path)?)? {
                    merged.entry(code).or_default().extend(effects);
                }
            }
            Ok(merged)
        });
        // The ref-shop chain, denormalized into one table.
        let shops = table("refshopgroup", || {
            Ok(ShopTable::assemble(
                &textdata("refshopgroup.txt")?,
                &textdata("refmappingshopgroup.txt")?,
                &textdata("refmappingshopwithtab.txt")?,
                &textdata("refshoptab.txt")?,
                &textdata("refshopgoods.txt")?,
                &textdata("refscrapofpackageitem.txt")?,
                &textdata("refpricepolicyofitem.txt")?,
            )?)
        });
        let skill_data = table("skilldata", || {
            Ok(SkillData(sharded(&textdata, "skilldata.txt", |content| {
                Ok(SkillData::parse_shard(content)?.0)
            })?))
        });
        let skill_effects = table("skilleffect", || {
            Ok(parse_skilleffect(&textdata("skilleffect.txt")?)?)
        });
        let skill_groups = table("skillgroup", || {
            Ok(SkillGroupTable::parse(&textdata("skillgroup.txt")?)?)
        });
        let speech_text = table("textquest_speech&name", || {
            let mut speech = UiSystemText::parse(&textdata("textquest_speech&name.txt")?)?;
            let quests = UiSystemText::parse(&textdata("textquest_queststring.txt")?)?;
            speech.0.extend(quests.0);
            Ok(speech)
        });
        let struct_effects = table("atstructeffect", || {
            Ok(StructEffects::parse(&textdata("atstructeffect.txt")?)?)
        });
        let teleport = table("teleportdata", || {
            Ok(TeleportTable::parse(
                &textdata("teleportdata.txt")?,
                &textdata("teleportlink.txt")?,
                &textdata("teleportbuilding.txt")?,
            )?)
        });
        let text_names = table("textdataname", || {
            Ok(TextdataNames(sharded(
                &textdata,
                "textdataname.txt",
                |content| Ok(TextdataNames::parse(content)?.0),
            )?))
        });
        let ui_strings = table("textuisystem", || {
            Ok(UiSystemText::parse(&textdata("textuisystem.txt")?)?)
        });
        let world_groups = table("groupworld_config_forclient", || {
            Ok(Table::parse(&textdata("groupworld_config_forclient.txt")?)?)
        });
        let world_map = table("worldmap_mapinfo", || {
            Ok(WorldMapTable::parse(
                &textdata("worldmap_mapinfo.txt")?,
                &textdata("worldmap_localinfo.txt")?,
            )?)
        });
        let zone_names = table("textzonename", || {
            Ok(ZoneNames::parse(&textdata("textzonename.txt")?)?)
        });
        let region_titles = table("regioncode", || {
            Ok(RegionTitles::parse(
                &textdata("regioncode.txt")?,
                &textdata("textzonename.txt")?,
            )?)
        });
        let fortresses = table("siegefortress", || {
            Ok(Table::parse(&textdata("siegefortress.txt")?)?)
        });
        let event_zones = table("eventzonedata", || {
            Ok(Table::parse(&textdata("eventzonedata.txt")?)?)
        });
        let forge_wares = table("siegefortressitemforge", || {
            Ok(Table::parse(&textdata("siegefortressitemforge.txt")?)?)
        });
        let fortress_blessings = table("refsiegeblessbuff", || {
            Ok(Table::parse(&textdata("refsiegeblessbuff.txt")?)?)
        });
        let fortress_caves = table("refsiegedungeon", || {
            Ok(Table::parse(&textdata("refsiegedungeon.txt")?)?)
        });
        let battle_ranks = table("siegefortressbattlerank", || {
            Ok(BattleRankTable::parse(&textdata(
                "siegefortressbattlerank.txt",
            )?)?)
        });
        let berserk_titles = table("hwanleveldata", || {
            Ok(Table::parse(&textdata("hwanleveldata.txt")?)?)
        });
        let fortress_flags = table("force_addobject", || {
            Ok(Table::parse(&textdata("force_addobject.txt")?)?)
        });
        let fortress_rewards = table("siegefortressreward", || {
            Ok(FortressRewardTable::parse(&textdata(
                "siegefortressreward.txt",
            )?)?)
        });
        // The places of the structures that a player builds, with where the map has them.
        let fortress_places = table("siegeplaces", || {
            let known = fortresses
                .as_ref()
                .ok_or("siegefortress.txt did not read")?;
            Ok(FortressPlaces::parse(
                [
                    &textdata("eventzonedata.txt")?,
                    &textdata("gameworlddata.txt")?,
                    &textdata("gameworldconfigdata.txt")?,
                    &textdata("siegestructupgradedata.txt")?,
                    &textdata("refregion.txt")?,
                ],
                &text(data, "navmesh/objectstring.ifo")?,
                known,
            )?)
        });
        // regioninfo names the zones and their sectors at the root of
        // Data.pk2; effectenvsnd keys its sounds off the same names (EP-22.1).
        let zone_sounds = table("regioninfo", || {
            Ok(ZoneSoundTable::parse(
                &text(data, "regioninfo.txt")?,
                &textdata("effectenvsnd.txt")?,
            )?)
        });
        // Codename -> ref id, so a lookup by codename is no scan of the table.
        let character_index = ClientCharacterIndex(
            character_data
                .iter()
                .flat_map(|data| &data.0)
                .map(|(id, row)| (row.code_name().clone(), *id))
                .collect(),
        );
        let item_sets = item_data.as_ref().map(|items| {
            let rows = table("refsetitemgroup", || {
                let [sets, gifts] = SetItems::FILES.map(textdata);
                Ok(SetItems::parse([&sets?, &gifts?])?)
            });
            ItemSets::of(items, rows.unwrap_or_default())
        });
        let item_index = ClientItemIndex(
            item_data
                .iter()
                .flat_map(|data| &data.0)
                .map(|(id, row)| (row.code_name().clone(), *id))
                .collect(),
        );

        let tables = Tables {
            action_commands: ClientActionCommands(action_commands),
            added_models: added_models.unwrap_or_default(),
            changes: changes.unwrap_or_default(),
            character_data: ClientCharacterData(character_data),
            character_index,
            battle_ranks: battle_ranks.unwrap_or_default(),
            berserk_titles: berserk_titles.unwrap_or_default(),
            collection_book: ClientCollectionBook(collection_book),
            dungeon_info: ClientDungeonInfo(dungeon_info),
            effect_sounds: ClientEffectSounds(effect_sounds),
            event_zones: event_zones.unwrap_or_default(),
            forge_wares: forge_wares.unwrap_or_default(),
            fortress_blessings: fortress_blessings.unwrap_or_default(),
            fortress_caves: fortress_caves.unwrap_or_default(),
            fortress_flags: fortress_flags.unwrap_or_default(),
            fortress_places: fortress_places.unwrap_or_default(),
            fortress_rewards: fortress_rewards.unwrap_or_default(),
            fortresses: fortresses.unwrap_or_default(),
            game_guide: ClientGameGuide {
                index: guide_index,
                bodies: guide_bodies,
            },
            hints: ClientHints(hints.unwrap_or_default()),
            item_data: ClientItemData(item_data),
            item_effects: item_effects.unwrap_or_default(),
            item_index,
            item_kinds: ClientItemKinds(item_kinds),
            item_sets: item_sets.unwrap_or_default(),
            level_data: ClientLevelData(level_data),
            magic_option_assign: ClientMagicOptionAssign(magic_option_assign),
            magic_options: ClientMagicOptions(magic_options),
            mall: mall.unwrap_or_default(),
            mall_menu: ClientMallMenu(mall_menu),
            mastery_data: ClientMasteryData(mastery_data),
            npc_chat: ClientNpcChat(npc_chat),
            npc_pos: ClientNpcPos(npc_pos),
            opt_levels: opt_levels.unwrap_or_default(),
            optional_teleports: ClientOptionalTeleports(optional_teleports),
            quest_rewards: ClientQuestRewards(quest_rewards),
            quest_table: ClientQuestTable(quest_table),
            rare_effects: ClientRareEffects(rare_effects.unwrap_or_default()),
            region_titles: region_titles.unwrap_or_default(),
            shops: ClientShops(shops),
            skill_data: ClientSkillData(skill_data),
            skill_effects: ClientSkillEffects(skill_effects),
            skill_groups: ClientSkillGroups(skill_groups),
            speech_text: ClientSpeechText(speech_text),
            struct_effects: struct_effects.unwrap_or_default(),
            teleport: ClientTeleport(teleport),
            text_names: ClientTextNames(text_names),
            tips: ClientTips(tips.unwrap_or_default()),
            trade_scale: ClientTradeScale(trade_scale),
            ui_strings: ClientUiStrings(ui_strings),
            world_groups: world_groups.unwrap_or_default(),
            world_map: ClientWorldMap(world_map),
            zone_names: ClientZoneNames(zone_names),
            zone_sounds: ClientZoneSounds(zone_sounds),
        };
        tables.report();
        tables
    }

    /// What was read, one line per table, as the asset path logged it.
    fn report(&self) {
        if let Some(table) = &self.action_commands.0 {
            info!("loaded {} action-window commands", table.0.len());
        }
        if let Some(table) = &self.collection_book.0 {
            info!(
                "loaded {} collection themes, {} talismans",
                table.themes.len(),
                table.items.len()
            );
        }
        if let Some(dungeons) = &self.dungeon_info.0 {
            info!("loaded {} dungeon info rows", dungeons.0.len());
        }
        if let Some(sounds) = &self.effect_sounds.0 {
            info!(
                "loaded {} effect sound rows ({} addresses, {} mute)",
                sounds.row_count(),
                sounds.len(),
                sounds.mute_rows()
            );
        }
        if let Some(index) = &self.game_guide.index {
            info!("loaded {} game-guide nodes", index.nodes.len());
            for mismatch in index.child_count_mismatches() {
                debug!(
                    "gameguidedata: category {} states {} children, {} rows point at it",
                    mismatch.category, mismatch.stated, mismatch.actual
                );
            }
        }
        if let Some(bodies) = &self.game_guide.bodies {
            info!("loaded {} game-guide bodies", bodies.0.len());
        }
        if let Some(assign) = &self.magic_option_assign.0 {
            info!("loaded {} magic-option item classes", assign.len());
        }
        if let Some(magic_options) = &self.magic_options.0 {
            info!("loaded {} magic-option rows", magic_options.len());
        }
        if let Some(item_data) = &self.item_data.0 {
            info!("loaded {} itemdata rows", item_data.len());
        }
        if let Some(table) = &self.mall_menu.0 {
            info!(
                "loaded {} mall tabs ({} in service), {} division bits",
                table.tabs.len(),
                table.active_tabs().count(),
                table.divisions.len()
            );
        }
        if let Some(masteries) = &self.mastery_data.0 {
            info!("loaded {} masteries", masteries.len());
        }
        if let Some(kinds) = &self.item_kinds.0 {
            info!("loaded {} item kinds", kinds.len());
        }
        if let Some(chat) = &self.npc_chat.0 {
            info!("loaded {} npc chat entries", chat.0.len());
        }
        if let Some(positions) = &self.npc_pos.0 {
            info!("loaded {} authored npc positions", positions.len());
        }
        if let Some(table) = &self.optional_teleports.0 {
            info!(
                "loaded {} teleport destinations ({} in service)",
                table.0.len(),
                table.active().count()
            );
        }
        if let Some((modes, _, items)) = &self.quest_rewards.0 {
            info!(
                "loaded {} quest reward modes, {} quests with reward rows",
                modes.0.len(),
                items.0.len()
            );
        }
        if let Some(table) = &self.quest_table.0 {
            info!(
                "loaded {} questdata rows, {} questcontentsdata rows",
                table.by_id.len(),
                table.contents.len()
            );
        }
        info!("loaded {} rare-item aura sets", self.rare_effects.0.len());
        if let Some(shops) = &self.shops.0 {
            info!("loaded {} npc shops", shops.by_npc.len());
        }
        if let Some(skill_data) = &self.skill_data.0 {
            info!("loaded {} skilldata rows", skill_data.len());
        }
        if let Some(table) = &self.skill_effects.0 {
            info!("loaded {} skilleffect entries", table.skills.len());
        }
        if let Some(groups) = &self.skill_groups.0 {
            info!("loaded {} skill-group branches", groups.len());
        }
        if let Some(strings) = &self.speech_text.0 {
            info!("loaded {} speech strings", strings.0.len());
        }
        if let Some(teleport) = &self.teleport.0 {
            info!(
                "loaded {} teleporters ({} linked)",
                teleport.info.len(),
                teleport.links.len()
            );
        }
        if let Some(names) = &self.text_names.0 {
            info!("loaded {} display names", names.0.len());
        }
        if let Some(strings) = &self.ui_strings.0 {
            info!("loaded {} UI strings", strings.0.len());
        }
        if let Some(worldmap) = &self.world_map.0 {
            info!(
                "loaded {} world maps, {} POIs",
                worldmap.maps.len(),
                worldmap.pois.len()
            );
        }
        if let Some(names) = &self.zone_names.0 {
            info!("loaded {} zone names", names.0.len());
        }
        if let Some(zones) = &self.zone_sounds.0 {
            info!(
                "loaded {} sound zones ({} with a BGM track)",
                zones.zones().len(),
                zones.zones().iter().filter(|z| z.bgm.is_some()).count()
            );
            if !zones.unmatched_zones.is_empty() {
                debug!(
                    "zone sounds: {} zone names in only one of regioninfo/effectenvsnd: {}",
                    zones.unmatched_zones.len(),
                    zones.unmatched_zones.join(", ")
                );
            }
        }
    }
}

/// Reads [`Tables`] when the app enters its loading scene. Without the
/// archives (a test app) they stay empty.
fn load_tables(
    media: Option<Res<MediaArchive>>,
    data: Option<Res<DataArchive>>,
    config: Option<Res<ClientConfig>>,
    mut tables: ResMut<Tables>,
) {
    let (Some(media), Some(data)) = (media, data) else {
        return;
    };
    let fill_european_players = config.is_none_or(|config| config.fill_european_players);
    let start = Instant::now();
    *tables = Tables::read(&media.0, &data.0, fill_european_players);
    info!("tables read in {} ms", start.elapsed().as_millis());
}

impl Plugin for TextdataPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Tables>()
            .add_systems(OnEnter(SceneState::Loading), load_tables);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two rows in the shape of `media://server_dep/silkroad/textdata/textuisystem.txt`
    /// (:3969 and :1753): 10 tab-separated columns with the English text last. The
    /// first is for the original's `CIFPML` control and carries markup; the
    /// second does not.
    const TEXTUISYSTEM_ROWS: &str = concat!(
        "1\tUIIT_STT_GLOBAL_AUTHENTICATION_NOTICE\t\t\t\t\t\t\t\t",
        "<sml2>To show that you are not a program,<br>type the numbers or letters you see.</sml2>\r\n",
        "1\tUIIT_MSG_LOGOUT_REMAIN_TIME\t\t\t\t\t\t\t\t",
        "The game closes in %d seconds.\r\n",
    );

    fn strings() -> ClientUiStrings {
        ClientUiStrings(Some(
            crate::assets::textdata::uisystem::UiSystemText::parse(TEXTUISYSTEM_ROWS).unwrap(),
        ))
    }

    /// A markup row must reach a `Text` node as text, not as tags — this is the
    /// only markup handling we have (93 rows use the `sml2` dialect).
    #[test]
    fn get_plain_or_resolves_markup_rows() {
        assert_eq!(
            strings().get_plain_or("UIIT_STT_GLOBAL_AUTHENTICATION_NOTICE", "fallback"),
            "To show that you are not a program,\ntype the numbers or letters you see."
        );
    }

    /// ...and a markup-free row, a `%d` template and a fallback must all come
    /// through byte-identical, so adopting `get_plain_or` at a call site can
    /// never change a plain string.
    #[test]
    fn get_plain_or_leaves_plain_rows_and_fallbacks_untouched() {
        let strings = strings();
        assert_eq!(
            strings.get_plain_or("UIIT_MSG_LOGOUT_REMAIN_TIME", "fallback"),
            "The game closes in %d seconds."
        );
        assert_eq!(
            strings.get_plain_or("NO_SUCH_KEY", "verbatim <fallback"),
            "verbatim <fallback"
        );
    }

    /// The message path and the label path part company on an unfilled row:
    /// the message path treats it as a miss, the label path keeps it, because
    /// a bare number is a perfectly good label (a count, a level, a price).
    #[test]
    fn only_the_message_path_steps_over_an_unfilled_row() {
        let strings = ClientUiStrings::from_rows(&[("UNFILLED", "0"), ("EMPTY", "  ")]);
        assert_eq!(
            strings.get_message_or("UNFILLED", "a sentence"),
            "a sentence"
        );
        assert_eq!(strings.get_message_or("EMPTY", "a sentence"), "a sentence");
        assert_eq!(strings.get_plain_or("UNFILLED", "a sentence"), "0");
    }

    /// The rule stops at the first letter: an odd-looking row that carries one
    /// is still the data's message and must not be replaced by our prose.
    #[test]
    fn a_row_with_letters_is_never_treated_as_unfilled() {
        let strings = ClientUiStrings::from_rows(&[("ODD", "0 of 6"), ("SHORT", "OK")]);
        assert_eq!(strings.get_message_or("ODD", "ours"), "0 of 6");
        assert_eq!(strings.get_message_or("SHORT", "ours"), "OK");
    }

    /// The dialect is a closed tag set in shipped data, so anything malformed is
    /// passed through rather than swallowed.
    #[test]
    fn plain_text_passes_through_unterminated_markup() {
        assert_eq!(plain_text("unterminated <tag"), "unterminated <tag");
        assert_eq!(plain_text("a<br/>b<BR>c"), "a\nb\nc");
    }

    /// `</sml2>` ends a size run, so a run that is followed by more text starts a
    /// new line. The row below is the shipped `UIIT_STT_ALCHEMYBOX_REINFORCE_TEXT`
    /// shortened to its two runs — the one row in the corpus where the tag is not
    /// the last thing on the line.
    #[test]
    fn plain_text_breaks_a_closing_size_run_only_when_text_follows() {
        assert_eq!(
            plain_text("<sml2>combined with + options.</sml2>Warning: all used items"),
            "combined with + options.\nWarning: all used items"
        );
        // 90 of the 91 shipped rows end with the tag: no trailing newline there
        assert_eq!(plain_text("<sml2>a single run</sml2>"), "a single run");
        assert_eq!(
            plain_text("<sml2>trailing space</sml2>  "),
            "trailing space  "
        );
        // the opening tag never breaks, and an unknown tag still just vanishes
        assert_eq!(plain_text("<sml2>a<font color=\"x\">b</font></sml2>"), "ab");
    }

    #[test]
    fn plain_text_keeps_a_coloured_word_apart_from_the_next() {
        assert_eq!(
            plain_text("<strong><font color=\"x\">Equipment Enhance</strong></font>when equipment"),
            "Equipment Enhance when equipment"
        );
        let punctuated = "<font color=\"x\">%d</font>%, <font color=\"x\">Silk</font><br>can";
        assert_eq!(plain_text(punctuated), "%d%, Silk\ncan");
    }

    /// The two `UI / SND_BUTTON_CLICK` rows verbatim from the user's
    /// `media://server_dep/silkroad/textdata/effectsound.txt` (2026-08-16),
    /// preceded by the file's own legend line.
    const EFFECTSOUND_ROWS: &str = concat!(
        "//\tobject\thandle\tskill_ID\tevent1\tevent2\tevent3\tblank\tfolder\tfilename\tvolume\tdescription1\t\r\n",
        "\tUI\tSND_BUTTON_CLICK\t-\t-\t-\t-\t0\tui\\\tuibutton_a.wav\t80\tclick#1\t\r\n",
        "\tUI\tSND_BUTTON_CLICK\t-\t-\t-\t-\t0\tui\\\tuibutton_b.wav\t80\tclick#2\t\r\n",
    );

    /// The registry resource is what the UI click reads (#773): it must resolve
    /// the row's own asset path and volume, and answer `None` (never panic)
    /// while the table has not loaded yet.
    #[test]
    fn client_effect_sounds_resolves_the_ui_click_row() {
        let click = SoundAddress::new("UI", "SND_BUTTON_CLICK");

        let empty = ClientEffectSounds::default();
        assert!(empty.first(&click).is_none());
        assert!(empty.sounds(&click).is_empty());

        let loaded = ClientEffectSounds(Some(EffectSoundTable::parse(EFFECTSOUND_ROWS).unwrap()));
        let row = loaded.first(&click).expect("UI/SND_BUTTON_CLICK");
        assert_eq!(row.asset_path(), "data://prim/snd/ui/uibutton_a.wav");
        assert_eq!(row.gain(), 0.8);
        assert_eq!(loaded.sounds(&click).len(), 2);
    }

    /// The alchemy question end to end, every link a literal row of the
    /// player's own files: the `ITEM_ETC_ARCHEMY_MAGICSTONE_STR_01` columns
    /// that name its option (`itemdata_10000.txt:1227`), two target items with
    /// the `TID3/TID4` their rows carry, and the two
    /// `magicoptionassign.txt` lines for those classes. `MATTR_STR` is legal
    /// on both; the hit-ratio stone is the one the classes separate.
    #[test]
    fn a_stone_and_a_target_decide_fusion_from_their_own_rows() {
        // 26 attribute slots: the rows' own three, padded with `xxx`.
        let pad = "\txxx".repeat(23);
        let assign = ClientMagicOptionAssign::from_table(
            MagicOptionAssign::parse(&format!(
                "1\t0\t6\t2\tMATTR_STR\tMATTR_HR\tMATTR_REPAIR{pad}\n\
                 1\t0\t1\t1\tMATTR_STR\tMATTR_HP\tMATTR_MP{pad}\n",
            ))
            .unwrap(),
        );
        let item = |tid3: &str, tid4: &str, desc: &str| {
            let mut row = vec![String::from("0"); 161];
            row[9] = "3".to_string();
            row[10] = "1".to_string();
            row[11] = tid3.to_string();
            row[12] = tid4.to_string();
            row[119] = desc.to_string();
            crate::assets::textdata::test_row::<ItemDataRow>(row)
        };
        let stone = item("11", "1", "MATTR_STR");
        let hr_stone = item("11", "1", "MATTR_HR");
        // an elemental attribute stone, same column, different mechanic
        let attr_stone = item("11", "2", "NATTR_PA");
        let sword = item("6", "2", "");
        let armour = item("1", "1", "");

        assert_eq!(alchemy_fusion_allowed(&assign, &stone, &sword), Some(true));
        assert_eq!(alchemy_fusion_allowed(&assign, &stone, &armour), Some(true));
        assert_eq!(
            alchemy_fusion_allowed(&assign, &hr_stone, &sword),
            Some(true)
        );
        assert_eq!(
            alchemy_fusion_allowed(&assign, &hr_stone, &armour),
            Some(false)
        );
        // not a magic stone: the table is not asked at all
        assert_eq!(alchemy_fusion_allowed(&assign, &attr_stone, &sword), None);
    }

    /// One weapon of each country from `QNO_CH_SHAMAN_1`, which has the player choose, and a
    /// scroll of `QNO_EU_EASTEU_5`, which does so with items that are for both.
    #[test]
    fn a_quest_shows_a_character_the_items_of_its_own_country() {
        let items = [
            (9, "ITEM_CH_SWORD_02_B", "0"),
            (9, "ITEM_EU_SWORD_02_B", "1"),
            (167, "ITEM_QNO_EU_EASTEU_5_02", "3"),
        ];
        let listed =
            items.map(|(quest, code, _)| format!("{quest}\tQNO\t0\t{code}\txxx\txxx\t0\t1\n"));
        let modes = "9\tQNO_CH_SHAMAN_1\t1\t0\t1\t1\t1\t1\t0\t0\t0\t0\t0\t0\t0\txxx\t0\t0\t1\n\
                     167\tQNO_EU_EASTEU_5\t1\t1\t1\t0\t0\t1\t0\t0\t0\t5100\t1800\t0\t0\txxx\t0\t0\t1\n";
        let rows = (1..).zip(items).map(|(id, (_, _, country))| {
            let mut row = vec![String::from("0"); 161];
            row[14] = country.to_string();
            (id, crate::assets::textdata::test_row(row))
        });
        let ids = (1..)
            .zip(items)
            .map(|(id, (_, code, _))| (code.to_string(), id));
        let tables = Tables {
            item_data: ClientItemData::from_data(ItemData(rows.collect())),
            item_index: ClientItemIndex::from_pairs(ids),
            quest_rewards: ClientQuestRewards(Some((
                QuestRewardModes::parse(modes).unwrap(),
                QuestRewardValues::default(),
                QuestRewardItems::parse(&listed.concat()).unwrap(),
            ))),
            ..Default::default()
        };
        let seen = |quest, country| {
            let items = tables.quest_items(quest, country).into_iter();
            items.map(|item| item.codename).collect::<Vec<_>>()
        };
        assert_eq!(seen(9, 0), ["ITEM_CH_SWORD_02_B"]);
        assert_eq!(seen(9, 1), ["ITEM_EU_SWORD_02_B"]);
        assert_eq!(seen(167, 1), ["ITEM_QNO_EU_EASTEU_5_02"]);
    }
}
