//! The quests the server gives, read from the texts of the user's own client.
//! No table of the client names the monsters of a quest or the NPC that gives
//! it; the original server has both in a script. The texts name them: the line
//! of the journal says how many, the description which monsters, and a text of
//! its own who gives it. NPCs and items may also go by the quest's code name.

use std::collections::{BTreeMap, BTreeSet};

use sro_textdata::characterdata::{CharacterData, CharacterDataRow};
use sro_textdata::itemdata::{ItemData, ItemDataRow};
use sro_textdata::names::TextdataNames;
use sro_textdata::quest::{QuestRow, QuestTable};
use sro_textdata::questreward::{QuestRewardItems, QuestRewardRow};
use sro_textdata::{LoadError, Table};

/// The files the quests are read from: the quests, their lines, their rewards,
/// the items among these, and the texts with the lines, what the NPCs say, the
/// descriptions and the names.
pub const QUEST_FILES: [&str; 8] = [
    "questdata.txt",
    "questcontentsdata.txt",
    "refqusetreward.txt",
    "refquestrewarditems.txt",
    "textquest_speech&name.txt",
    "textquest_queststring.txt",
    "textquest_otherstring.txt",
    "textdata_object.txt",
];

/// The quests that are given. Each asks for kills or for what monsters drop,
/// pays in gold, experience, skill points and items, none of them to choose from,
/// and follows only quests that are given, too: the user's files say so of every
/// one.
const GIVEN: [&str; 85] = [
    "QNO_CH_CHEF_1",
    "QNO_CH_EUROPE_1",
    "QNO_CH_FERRY2_1",
    "QNO_CH_GENARAL_SW_1",
    "QNO_CH_POTION_1",
    "QNO_CH_POTION_3",
    "QNO_CH_SOLDIER_EA1_1",
    "QNO_CH_SPECIAL_1",
    "QNO_CH_SPECIAL_2",
    "QNO_CA_HORSE_2",
    "QNO_EU_CONS_5",
    "QNO_EU_CONS_9",
    "QNO_EU_CONS_10",
    "QNO_EU_CONS_12",
    "QNO_EU_EASTEU_6",
    "QNO_EU_EASTEU_7",
    "QNO_EU_GENERAL_4",
    "QNO_EU_SOLDIER_EA2_1",
    "QNO_EU_WAREHOUSE_1",
    "QNO_WC_ACCESSORY_1",
    "QNO_WC_ACCESSORY_2",
    "QNO_WC_DOCTOR_2",
    "QNO_WC_FERRY2_1",
    "QNO_WC_HORSE_2",
    "QNO_WC_HORSE_3",
    "QNO_WC_POTION_1",
    "QNO_WC_SOLDIER_EA1_1",
    "QNO_WC_SOLDIER_EA2_1",
    "QNO_WC_SOLDIER_EA2_2",
    "QNO_WC_SPECIAL_1",
    "QNO_WC_SPECIAL_2",
    "QNO_WC_WAREHOUSE_W_1",
    "QNO_RM_VILLAGECHIEF_2",
    "QNO_KT_PLUS_002",
    "QNO_KT_PLUS_005",
    "QNO_KT_PLUS_006",
    "QNO_KT_PLUS_008",
    "QNO_KT_PLUS_009",
    "QNO_KT_PLUS_010",
    "QNO_KT_PLUS_015",
    "QNO_KT_PLUS_016",
    "QNO_KT_PLUS_019",
    "QNO_KT_PLUS_020",
    "QNO_KT_PLUS_021",
    "QNO_KT_PLUS_022",
    "QNO_KT_PLUS_027",
    "QNO_KT_PLUS_028",
    "QNO_KT_PLUS_031",
    "QNO_KT_PLUS_032",
    "QNO_KT_PLUS_033",
    "QNO_KT_PLUS_034",
    "QNO_KT_PLUS_037",
    "QNO_KT_PLUS_040",
    "QNO_SD_NO_003",
    "QNO_SD_NO_049",
    "QNO_SD_NO_054",
    "QNO_SD_SU_001",
    "QNO_SD_SU_002",
    "QNO_SD_SU_003",
    "QNO_SD_SU_004",
    "QNO_SD_SU_005",
    "QNO_SD_SU_006",
    "QNO_SD_SU_007",
    "QNO_SD_SU_008",
    "QNO_SD_SU_009",
    "QNO_SD_SU_010",
    "QNO_SD_SU_011",
    "QNO_SD_SU_012",
    "QNO_SD_SU_013",
    "QNO_SD_SU_014",
    "QNO_SD_SU_015",
    "QNO_SD_SU_021",
    "QNO_SD_SU_022",
    "QNO_SD_SU_023",
    "QNO_SD_SU_024",
    "QNO_SD_SU_025",
    "QNO_SD_SU_026",
    "QNO_SD_SU_032",
    "QNO_SD_SU_033",
    "QNO_SD_SU_034",
    "QNO_SD_SU_035",
    "QNO_SD_SU_036",
    "QNO_SD_SU_037",
    "QNO_SD_SU_038",
    "QNO_SD_SU_039",
];

/// The quests whose NPC goes neither by their code name nor by the name in their
/// text: "Associate Boss Kapros" is the Association Boss Kapros.
const GIVERS: [(&str, &str); 2] = [
    ("QNO_EU_CONS_9", "NPC_EU_UNION1"),
    ("QNO_EU_CONS_10", "NPC_EU_UNION1"),
];

/// The quest whose description names no monster, with those that have what its
/// line asks for: "bombs of Gun Powder" come from "Gun Powder's Bomb" there.
const PREY: [(&str, &str); 1] = [("QNO_WC_ACCESSORY_1", "Meek Gun Powder/ Gun Powder")];

/// A quest that asks for kills or for what monsters drop, and gives gold,
/// experience, skill points and items.
#[derive(Clone, Debug, PartialEq)]
pub struct Quest {
    pub id: u32,
    /// Its code name, which the keys of its texts are made of.
    pub code: String,
    /// The level it is given from.
    pub level: u8,
    /// How often a character can do it, 0 for as often as it likes.
    pub times: u8,
    /// The quests that a character has to do before it.
    pub after: BTreeSet<u32>,
    /// The NPC that gives it and takes it back.
    pub npc: u32,
    /// The numbers of what its NPC says: that there is this quest, that it is
    /// taken, denied and not done yet, that the bag is too full for the items (0
    /// where it gives none and has no such text), that it is paid, and at last
    /// what the player reads when it is done.
    pub texts: [u8; 7],
    pub goals: Vec<Goal>,
    pub gold: u64,
    pub exp: u32,
    pub skill_exp: u32,
    pub skill_points: u32,
    /// The items it gives, by the slots of the bag they take: which item, and how
    /// many pieces.
    pub items: Vec<(u32, u16)>,
}

/// A line of a quest: `count` kills of any of `monsters`, or as many pieces of
/// the `item` that they drop.
#[derive(Clone, Debug, PartialEq)]
pub struct Goal {
    /// The key of its text in the journal.
    pub line: String,
    pub monsters: Vec<u32>,
    pub count: u32,
    pub item: Option<u32>,
}

/// The quests of [`GIVEN`] that the tables have, by their numbers. A quest whose
/// texts leave something open is an error, like a row that does not read.
pub(crate) fn read(
    tables: [&str; 8],
    characters: &CharacterData,
    items: &ItemData,
) -> Result<Vec<Quest>, String> {
    let failed = |error: LoadError| error.to_string();
    let [quests, lines, rewards, reward_items, texts @ ..] = tables;
    let mut tables = Tables {
        quests: QuestTable::parse(quests, lines).map_err(failed)?,
        rewards: Table::parse(rewards).map_err(failed)?,
        reward_items: QuestRewardItems::parse(reward_items).map_err(failed)?,
        texts: TextdataNames::default(),
        characters,
        items,
    };
    for table in texts {
        let texts = TextdataNames::parse(table).map_err(failed)?;
        tables.texts.0.extend(texts.0);
    }
    let mut given = Vec::new();
    for (id, row) in &tables.quests.by_id {
        if GIVEN.contains(&row.codename.as_str()) {
            let quest = tables.quest(*id, row);
            given.push(quest.map_err(|why| format!("quest {}: {why}", row.codename))?);
        }
    }
    given.sort_by_key(|quest| quest.id);
    Ok(given)
}

struct Tables<'a> {
    quests: QuestTable,
    rewards: Table<QuestRewardRow>,
    reward_items: QuestRewardItems,
    texts: TextdataNames,
    characters: &'a CharacterData,
    items: &'a ItemData,
}

impl Tables<'_> {
    fn quest(&self, id: u32, row: &QuestRow) -> Result<Quest, String> {
        let reward = self.rewards.get(id).ok_or("it has no reward")?;
        let often = self.text(row.times_key.as_deref())?;
        let exp = |amount| u32::try_from(amount).map_err(|_| "it gives too much experience");
        let after = self.before(&row.codename);
        let texts @ [_, _, _, _, no_room, _, _] = self.talk(&row.codename)?;
        let items = self.gifts(id)?;
        if reward.selection > 0 {
            return Err("it has items to choose from".to_owned());
        }
        if no_room == 0 && !items.is_empty() {
            return Err("its NPC never says that the bag is full".to_owned());
        }
        Ok(Quest {
            id,
            code: row.codename.clone(),
            level: row.required_level,
            times: times(often).ok_or_else(|| format!("how often is {often:?}"))?,
            npc: self.giver(row)?,
            texts,
            goals: self.goals(row, &after)?,
            after,
            gold: reward.gold,
            exp: exp(reward.exp)?,
            skill_exp: exp(reward.skill_exp)?,
            skill_points: reward.skill_points,
            items,
        })
    }

    /// [`Quest::items`] of the quest `id`. The pieces of an item count together,
    /// wherever the rows have them, and fill as few slots as they can
    /// [F OpenVSRO, e404152d5].
    fn gifts(&self, id: u32) -> Result<Vec<(u32, u16)>, String> {
        let mut pieces = BTreeMap::new();
        for row in self.reward_items.items(id) {
            *pieces.entry(row.codename.as_str()).or_insert(0) += row.count;
        }
        let mut gifts = Vec::new();
        for (name, mut left) in pieces {
            let mut rows = self.items.0.iter();
            let row = rows.find(|(_, row)| row.code_name() == name);
            let (item, most) = row
                .and_then(|(id, row)| Some((u32::try_from(*id).ok()?, row.max_stack()?)))
                .and_then(|(item, most)| Some((item, u16::try_from(most).ok()?)))
                .filter(|(_, most)| *most > 0)
                .ok_or_else(|| format!("no slot holds the item {name}"))?;
            while left > 0 {
                let stack = u16::try_from(left).map_or(most, |left| left.min(most));
                gifts.push((item, stack));
                left -= u32::from(stack);
            }
        }
        Ok(gifts)
    }

    /// The quests that lead to the quest `code`.
    fn before(&self, code: &str) -> BTreeSet<u32> {
        let leads = |row: &QuestRow| {
            let contents = self.quests.contents(&row.codename);
            contents.is_some_and(|contents| contents.follow_ups.iter().any(|next| next == code))
        };
        let rows = self.quests.by_id.iter().filter(|(_, row)| leads(row));
        rows.map(|(id, _)| *id).collect()
    }

    fn goals(&self, row: &QuestRow, after: &BTreeSet<u32>) -> Result<Vec<Goal>, String> {
        let contents = self.quests.contents(&row.codename);
        let lines = &contents.ok_or("it has no lines")?.objective_keys;
        // Only the line of a hunt says so. Any other asks for items, for those of
        // the quest before it where the quest has none of its own.
        let first = self.text(lines.first().map(String::as_str))?;
        let hunt = first.starts_with("Hunt");
        let mut items = self.items(&row.codename);
        if hunt {
            items.clear();
        } else if items.is_empty() {
            let before = after.iter().filter_map(|id| self.quests.quest(*id));
            items = before
                .flat_map(|quest| self.items(&quest.codename))
                .collect();
        }
        let prey = match PREY.iter().find(|(quest, _)| *quest == row.codename) {
            Some((_, names)) => names,
            None => self
                .text(row.description_key.as_deref())?
                .split_once("• Monster</font></strong><br>")
                .and_then(|(_, rest)| rest.split("<br>").next())
                .ok_or("its description names no monster")?,
        };
        let monsters = prey.split(['/', ',']).map(|name| self.monsters(name));
        let mut monsters = monsters.collect::<Result<Vec<_>, _>>()?;
        // One line counts every monster. Of several each has its own, or one
        // monster drops what they ask for.
        if lines.len() == 1 {
            monsters = vec![monsters.concat()];
        } else if monsters.len() == 1 && !hunt {
            monsters = vec![monsters.concat(); lines.len()];
        }
        if lines.len() != monsters.len() {
            let (lines, monsters) = (lines.len(), monsters.len());
            return Err(format!("it has {lines} lines for {monsters} monsters"));
        }
        if !hunt && items.len() < lines.len() {
            let (lines, items) = (lines.len(), items.len());
            return Err(format!("it has {lines} lines for {items} items"));
        }
        let mut goals = Vec::new();
        for (at, (line, monsters)) in lines.iter().zip(monsters).enumerate() {
            let count = count(self.text(Some(line))?);
            goals.push(Goal {
                line: line.clone(),
                monsters,
                count: count.ok_or_else(|| format!("{line} says no number"))?,
                item: items.get(at).copied(),
            });
        }
        Ok(goals)
    }

    /// What monsters drop for the quest `code`, in the order of its lines. Its
    /// items go by its code name, with a number where there are several.
    fn items(&self, code: &str) -> Vec<u32> {
        let numbered = |rest: &str| {
            let number = rest.strip_prefix('_');
            number.is_some_and(|number| number.parse::<u8>().is_ok())
        };
        let own = |row: &ItemDataRow| {
            let name = row.code_name().strip_prefix("ITEM_");
            let rest = name.and_then(|name| name.strip_prefix(code));
            matches!(row.type_ids(), Some((3, 3, 9, _)))
                && rest.is_some_and(|rest| rest.is_empty() || numbered(rest))
        };
        let rows = self.items.0.iter().filter(|(_, row)| own(row));
        let mut items: Vec<_> = rows.map(|(id, row)| (row.code_name(), *id)).collect();
        items.sort_unstable();
        let ids = items.into_iter().map(|(_, id)| u32::try_from(id));
        ids.filter_map(Result::ok).collect()
    }

    /// [`Quest::texts`] of the quest `code`. The first may have the number 2. Only
    /// where there are seven or nine is one for the full bag, the fifth. Of eight
    /// or nine two offer the quest again, for which we have the first.
    fn talk(&self, code: &str) -> Result<[u8; 7], String> {
        let text = |number: &u8| {
            let key = format!("SN_TALK_{code}_{number:02}");
            self.texts.get(&key).is_some()
        };
        let numbers: Vec<u8> = (1..=9).filter(text).collect();
        match numbers[..] {
            [offer, taken, denied, running, paid, done]
            | [offer, taken, denied, running, paid, _, _, done] => {
                Ok([offer, taken, denied, running, 0, paid, done])
            }
            [offer, taken, denied, running, full, paid, done]
            | [offer, taken, denied, running, full, paid, _, _, done] => {
                Ok([offer, taken, denied, running, full, paid, done])
            }
            _ => Err(format!("its NPC has the texts {numbers:?}")),
        }
    }

    fn text(&self, key: Option<&str>) -> Result<&str, String> {
        let text = key.and_then(|key| self.texts.get(key));
        text.ok_or_else(|| format!("no text for {}", key.unwrap_or("xxx")))
    }

    /// The monsters that go by `name`. Those of an event have the names of
    /// others and do not count.
    fn monsters(&self, name: &str) -> Result<Vec<u32>, String> {
        let monsters = self.models(|row| {
            row.is_monster()
                && !row.code_name().starts_with("MOB_EV")
                && self.name(row).is_some_and(|own| means(name, own))
        });
        if monsters.is_empty() {
            return Err(format!("no monster is called {name:?}"));
        }
        Ok(monsters)
    }

    /// The NPC that gives the quest of `row`: the one that has its code name, else
    /// the one whose name is in its text.
    fn giver(&self, row: &QuestRow) -> Result<u32, String> {
        let text = self.text(row.giver_key.as_deref())?;
        let quest = row.codename.as_str();
        let own = match GIVERS.iter().find(|(of, _)| *of == quest) {
            Some((_, npc)) => (*npc).to_owned(),
            None => {
                let npc = quest.rsplit_once('_').map_or(quest, |(npc, _)| npc);
                npc.replacen("QNO", "NPC", 1)
            }
        };
        let mut npcs = self.models(|row| *row.code_name() == own);
        if npcs.is_empty() {
            npcs = self.models(|row| {
                matches!(row.type_ids(), Some((1, 2, 2, _)))
                    && self.name(row).is_some_and(|name| text.contains(name))
            });
        }
        match npcs[..] {
            [npc] => Ok(npc),
            _ => Err(format!("{} NPCs for {text:?}", npcs.len())),
        }
    }

    fn name(&self, row: &CharacterDataRow) -> Option<&str> {
        self.texts.get(row.name_key()?)
    }

    fn models(&self, wanted: impl Fn(&CharacterDataRow) -> bool) -> Vec<u32> {
        let rows = self.characters.0.iter().filter(|(_, row)| wanted(row));
        let ids = rows.filter_map(|(id, _)| u32::try_from(*id).ok());
        let mut models: Vec<u32> = ids.collect();
        models.sort_unstable();
        models
    }
}

/// Whether `text` calls a monster by its `name`, be it in the plural. Only
/// letters and numbers count: a "Sand Worm" is a Sandworm.
fn means(text: &str, name: &str) -> bool {
    let bare = |s: &str| -> String {
        let letters = s.chars().filter(|c| c.is_alphanumeric());
        letters.flat_map(char::to_lowercase).collect()
    };
    let (text, name) = (bare(text), bare(name));
    let wolves = name.strip_suffix('f').map(|stem| format!("{stem}ves"));
    text == name || text == format!("{name}s") || Some(text) == wolves
}

/// How often a quest can be done: "Available Once", "Available 3 Times", or "Can
/// be repeat" for 0, whatever comes behind a full stop. The client is told in
/// four bits.
fn times(text: &str) -> Option<u8> {
    match text.split('.').next()? {
        "Can be repeat" => Some(0),
        "Available Once" => Some(1),
        often => count(often)?.try_into().ok().filter(|times| *times < 16),
    }
}

/// How many a line asks for: the one number in "Hunt 14 Weasel (%d)".
fn count(line: &str) -> Option<u32> {
    let numbers = line.split(|c: char| !c.is_ascii_digit());
    let mut numbers = numbers.filter(|digits| !digits.is_empty());
    let count = numbers.next()?.parse().ok()?;
    numbers.next().is_none().then_some(count)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::ops::RangeInclusive;
    use std::path::PathBuf;

    use super::*;
    use crate::features::testing::row;
    use crate::refdata::RefData;

    const WEASELS: &str = "QNO_CH_SOLDIER_EA1_1";
    const WOLVES: &str = "QNO_EU_CONS_5";
    const TIGERS: &str = "QNO_CH_SPECIAL_1";

    fn text(key: &str, english: &str) -> String {
        format!("1\t{key}\t\t\t\t\t\t\t\t{english}\n")
    }

    /// What an NPC says of the quest `code`, in texts with these `numbers`.
    fn talk(code: &str, numbers: RangeInclusive<u8>) -> String {
        let texts = numbers.map(|number| text(&format!("SN_TALK_{code}_{number:02}"), "..."));
        texts.collect()
    }

    /// The tables of [`QUEST_FILES`] with three of the quests that are given, as the
    /// user's data has them, and one that is not and has no texts here.
    fn tables() -> [String; 8] {
        let quest = |id: u32, code: &str, level: u8| {
            let keys = format!("SN_{code}\tSN_PAY_{code}\txxx\tSN_PAYCON_{code}\tSN_NN_{code}");
            format!("1\t{id}\t{code}\t{level}\t<KOR>\t{keys}\tSN_NC_{code}\t\n")
        };
        let lines = |code: &str| {
            let none = ["xxx"; 7].join("\t");
            format!("{code}\t<KOR>\t0\txxx\t1\tSN_CON_{code}\t{none}\t0\txxx\txxx\t0\n")
        };
        let reward = |id: u32, code: &str, gives: &str| {
            format!("{id}\t{code}\t1\t1\t0\t0\t0\t0\t0\t0\t{gives}\t0\n")
        };
        let monster = |names: &str| {
            format!("<strong><font>• Monster</font></strong><br>{names}<br><br><font>")
        };
        let (weasels, wolves, tigers) = (WEASELS, WOLVES, TIGERS);
        [
            [
                quest(3, "QNO_CH_SMITH_1", 0),
                quest(5, weasels, 3),
                quest(48, tigers, 13),
                quest(154, wolves, 5),
            ]
            .concat(),
            [lines(weasels), lines(tigers), lines(wolves)].concat(),
            [
                reward(5, weasels, "1000\t2752\t0"),
                reward(48, tigers, "4400\t33660\t5000"),
                reward(154, wolves, "950\t4160\t1500"),
            ]
            .concat(),
            String::new(),
            [
                text(&format!("SN_CON_{weasels}"), "Hunt 14 Weasel (%d)"),
                text(&format!("SN_CON_{tigers}"), "Collect 7 Tiger's Molar (%d)"),
                text(&format!("SN_CON_{wolves}"), "Hunt 20 Baroi Wolves (%d)"),
            ]
            .concat(),
            [
                talk(weasels, 1..=6),
                talk(tigers, 2..=7),
                talk(wolves, 1..=6),
            ]
            .concat(),
            [
                text(
                    &format!("SN_PAYCON_{weasels}"),
                    &monster("Old Weasel/ Weasel"),
                ),
                text(
                    &format!("SN_PAYCON_{tigers}"),
                    &monster("Young Tiger/ Tiger"),
                ),
                text(&format!("SN_PAYCON_{wolves}"), &monster("Baroi Wolves")),
                text(
                    &format!("SN_NN_{weasels}"),
                    "Iyang, solider of Jangan's east gate",
                ),
                text(
                    &format!("SN_NN_{tigers}"),
                    "Jodaesan, specialities merchant of Jangan",
                ),
                text(
                    &format!("SN_NN_{wolves}"),
                    "Constantinople Specialty Trader Tina",
                ),
                text(&format!("SN_NC_{weasels}"), "Available 1 Time Only"),
                text(&format!("SN_NC_{tigers}"), "Available Once."),
                text(&format!("SN_NC_{wolves}"), "Available 1 Time Only"),
            ]
            .concat(),
            [
                text("SN_NPC_CH_SOLDIER_EA1", "Soldier Iyang"),
                text("SN_NPC_EU_SPECIAL", "Specialty Trader Tina"),
                text("SN_MOB_CH_GYO", "Weasel"),
                text("SN_MOB_CH_GYO_CLON", "Old Weasel"),
                text("SN_MOB_CH_TIGER", "Tiger"),
                text("SN_MOB_CH_TIGER_CLON", "Young Tiger"),
                text("SN_MOB_EU_BARUSWOLF_CLON", "Baroi Wolf"),
                text("SN_MOB_EVE_STRONG_EU_BARUSWOLF_CLON", "Baroi Wolf"),
            ]
            .concat(),
        ]
    }

    /// [`tables`] where the hunt for weasels gives 330 potions, too, in two rows, and
    /// its NPC can say that the bag is full.
    fn tables_with_potions() -> [String; 8] {
        let mut tables = tables();
        for count in [200, 130] {
            let item = "ITEM_ETC_HP_POTION_01\txxx\txxx";
            let row = format!("5\t{WEASELS}\t0\t{item}\t0\t{count}\t0\txxx\t0\txxx\t\n");
            tables[3] += &row;
        }
        tables[5] += &talk(WEASELS, 7..=7);
        tables
    }

    /// The quests that are given, with their NPCs and monsters.
    pub(crate) fn given() -> RefData {
        refdata(tables()).unwrap()
    }

    /// The same where the hunt for weasels gives 330 potions, too.
    pub(crate) fn given_with_potions() -> RefData {
        refdata(tables_with_potions()).unwrap()
    }

    /// The same where the tables have `instead` for `said`.
    pub(crate) fn given_with(said: &str, instead: &str) -> RefData {
        refdata(tables().map(|table| table.replace(said, instead))).unwrap()
    }

    /// The row of an item of which a slot holds 250.
    fn item(id: &str, code: &str) -> String {
        let kind = [(9, "3"), (10, "3"), (11, "9")];
        let more = [(1, id), (2, code), (13, "180000"), (21, "1"), (57, "250")];
        row(161, &[&kind[..], &more].concat())
    }

    /// The quests of `tables`, over the monsters, NPCs and items that they name.
    /// The wolf of an event has the name of the ordinary one.
    fn refdata(tables: [String; 8]) -> Result<RefData, String> {
        let mut data = RefData::default();
        for (id, code) in [
            ("4", "ITEM_ETC_HP_POTION_01"),
            ("3955", "ITEM_QNO_CH_SPECIAL_1_01"),
        ] {
            data.add_items(&item(id, code)).unwrap();
        }
        for (id, code, kind) in [
            ("2010", "NPC_CH_SPECIAL", "2"),
            ("2033", "NPC_CH_SOLDIER_EA1", "2"),
            ("7500", "NPC_EU_SPECIAL", "2"),
            ("1936", "MOB_CH_GYO_CLON", "1"),
            ("1937", "MOB_CH_GYO", "1"),
            ("1946", "MOB_CH_TIGER_CLON", "1"),
            ("1947", "MOB_CH_TIGER", "1"),
            ("5854", "MOB_EU_BARUSWOLF_CLON", "1"),
            ("9000", "MOB_EVE_STRONG_EU_BARUSWOLF_CLON", "1"),
        ] {
            let name = format!("SN_{code}");
            let values = [
                (1, id),
                (2, code),
                (5, &*name),
                (9, "1"),
                (10, "2"),
                (11, kind),
                (59, "1"),
            ];
            data.add_characters(&row(105, &values)).unwrap();
        }
        data.add_quests(tables.each_ref().map(String::as_str))?;
        Ok(data)
    }

    fn goal(line: &str, monsters: &[u32], count: u32) -> Goal {
        Goal {
            line: line.to_owned(),
            monsters: monsters.to_vec(),
            count,
            item: None,
        }
    }

    fn the_three() -> [Quest; 3] {
        [
            Quest {
                id: 5,
                code: "QNO_CH_SOLDIER_EA1_1".to_owned(),
                level: 3,
                times: 1,
                after: BTreeSet::new(),
                npc: 2033,
                texts: [1, 2, 3, 4, 0, 5, 6],
                goals: vec![goal("SN_CON_QNO_CH_SOLDIER_EA1_1", &[1936, 1937], 14)],
                gold: 1000,
                exp: 2752,
                skill_exp: 0,
                skill_points: 0,
                items: vec![],
            },
            Quest {
                id: 48,
                code: "QNO_CH_SPECIAL_1".to_owned(),
                level: 13,
                times: 1,
                after: BTreeSet::new(),
                npc: 2010,
                texts: [2, 3, 4, 5, 0, 6, 7],
                goals: vec![Goal {
                    item: Some(3955),
                    ..goal("SN_CON_QNO_CH_SPECIAL_1", &[1946, 1947], 7)
                }],
                gold: 4400,
                exp: 33660,
                skill_exp: 5000,
                skill_points: 0,
                items: vec![],
            },
            Quest {
                id: 154,
                code: "QNO_EU_CONS_5".to_owned(),
                level: 5,
                times: 1,
                after: BTreeSet::new(),
                npc: 7500,
                texts: [1, 2, 3, 4, 0, 5, 6],
                goals: vec![goal("SN_CON_QNO_EU_CONS_5", &[5854], 20)],
                gold: 950,
                exp: 4160,
                skill_exp: 1500,
                skill_points: 0,
                items: vec![],
            },
        ]
    }

    #[test]
    fn a_quest_is_what_its_texts_say() {
        assert_eq!(given().quests(), the_three());
    }

    /// The whole list against the user's own files: none of its quests follows one
    /// that is not in it, and each has its NPC and its monsters in the world.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
    fn the_users_quests_can_be_given() {
        let dir = PathBuf::from(std::env::var("OPENROAD_TEXTDATA_DIR").unwrap());
        let data = RefData::load(&dir).unwrap();
        let placed = |model: &u32| data.nests.iter().any(|nest| nest.ref_id == *model);

        let quests = data.quests();
        assert_eq!(quests.len(), GIVEN.len());
        for quest in quests {
            let code = quest.code.as_str();
            let given = |id: &u32| quests.iter().any(|quest| quest.id == *id);
            assert!(quest.after.iter().all(given), "{code} follows another");
            assert!(placed(&quest.npc), "{code} has no NPC");
            for goal in &quest.goals {
                assert!(goal.monsters.iter().any(placed), "{code} has no monsters");
                let row = goal.item.and_then(|item| data.item(item));
                assert!(row.is_none_or(|row| row.can_pick()), "{code}");
            }
        }
        assert!(the_three().iter().all(|quest| quests.contains(quest)));
    }

    #[test]
    fn of_two_lines_each_has_its_own_monster() {
        let mut tables = tables();
        tables[1] = tables[1].replace(
            "SN_CON_QNO_EU_CONS_5\txxx",
            "SN_CON_QNO_EU_CONS_5\tSN_CON_QNO_EU_CONS_5_2",
        );
        tables[4] += &text("SN_CON_QNO_EU_CONS_5_2", "Hunt 7 Weasels (%d)");
        tables[6] = tables[6].replace("Baroi Wolves", "Baroi Wolves / Weasel");
        let goals = [
            goal("SN_CON_QNO_EU_CONS_5", &[5854], 20),
            goal("SN_CON_QNO_EU_CONS_5_2", &[1937], 7),
        ];
        assert_eq!(refdata(tables).unwrap().quests()[2].goals, goals);
    }

    /// Both lines ask for something that the tigers drop. With an item for only one
    /// of them it is an error.
    #[test]
    fn a_monster_can_drop_something_for_each_line() {
        let mut tables = tables();
        tables[1] = tables[1].replace(
            "SN_CON_QNO_CH_SPECIAL_1\txxx",
            "SN_CON_QNO_CH_SPECIAL_1\tSN_CON_QNO_CH_SPECIAL_1_2",
        );
        tables[4] += &text("SN_CON_QNO_CH_SPECIAL_1_2", "2 Tiger's Claw (%d)");
        tables[6] = tables[6].replace("Young Tiger/ Tiger", "Tiger");
        assert!(refdata(tables.clone()).is_err());

        let mut data = given();
        data.add_items(&item("3956", "ITEM_QNO_CH_SPECIAL_1_02"))
            .unwrap();
        data.add_quests(tables.each_ref().map(String::as_str))
            .unwrap();
        let piece = |line: &str, item, count| Goal {
            item: Some(item),
            ..goal(line, &[1947], count)
        };
        let goals = [
            piece("SN_CON_QNO_CH_SPECIAL_1", 3955, 7),
            piece("SN_CON_QNO_CH_SPECIAL_1_2", 3956, 2),
        ];
        assert_eq!(data.quests()[1].goals, goals);
    }

    /// The pieces of both rows count together, and fill a slot and a part of another.
    #[test]
    fn a_quest_can_give_items() {
        let data = given_with_potions();
        let items = data.quests().iter().map(|quest| quest.items.as_slice());
        let potions: &[(u32, u16)] = &[(4, 250), (4, 80)];
        assert_eq!(items.collect::<Vec<_>>(), [potions, &[], &[]]);
    }

    /// Without a number, with a monster nobody is called or an item there is not,
    /// with one monster for two lines, with an NPC that is not there or does not say
    /// all, or for more times than the client can be told. A quest that gives items
    /// needs a text for the full bag, too, and they must not be to choose from.
    #[test]
    fn a_quest_whose_texts_leave_something_open_is_an_error() {
        let chosen = |of| format!("5\t{WEASELS}\t1\t1\t0\t0\t0\t{of}\t0\t0\t1000");
        for (said, instead) in [
            ("Hunt 14 Weasel (%d)", "Hunt Weasels (%d)"),
            ("Old Weasel/ Weasel", "Old Weasel/ Marten"),
            ("Hunt 20 Baroi Wolves", "Collect 20 Baroi Wolves"),
            (
                "SN_CON_QNO_EU_CONS_5\txxx",
                "SN_CON_QNO_EU_CONS_5\tSN_CON_QNO_EU_CONS_5",
            ),
            (
                "Constantinople Specialty Trader Tina",
                "Specialty Trader Marta",
            ),
            ("SN_TALK_QNO_EU_CONS_5_04", "SN_TALK_QNO_EU_CONS_6_04"),
            ("Available 1 Time Only", "Available 16 Times"),
            ("ITEM_ETC_HP_POTION_01", "ITEM_ETC_HP_POTION_02"),
            (
                "SN_TALK_QNO_CH_SOLDIER_EA1_1_07",
                "SN_TALK_QNO_CH_SOLDIER_EA1_2_07",
            ),
            (&chosen(0), &chosen(1)),
        ] {
            let tables = tables_with_potions();
            assert!(tables.concat().contains(said), "{said}");
            let tables = tables.map(|table| table.replace(said, instead));
            assert!(refdata(tables).is_err(), "{instead}");
        }
    }

    /// That the bag is full, or that the quest is there again.
    #[test]
    fn an_npc_can_say_more() {
        for (last, full, paid) in [(7, 5, 6), (8, 0, 5), (9, 5, 6)] {
            let mut tables = tables();
            tables[5] += &talk(WEASELS, 7..=last);
            let texts = refdata(tables).unwrap().quests()[0].texts;
            assert_eq!(texts, [1, 2, 3, 4, full, paid, last]);
        }
    }

    /// It has no item of its own, so it asks for more of the same.
    #[test]
    fn a_quest_can_follow_another() {
        let mut tables = tables();
        let row = |next: &str| format!("{TIGERS}\t<KOR>\t0\t{next}\t");
        tables[1] = tables[1].replace(&row("xxx"), &row(WOLVES));
        tables[4] = tables[4].replace("Hunt 20", "Collect 20");
        let data = refdata(tables).unwrap();
        let wolves = &data.quests()[2];
        assert_eq!(wolves.after, BTreeSet::from([48]));
        assert_eq!(wolves.goals[0].item, Some(3955));
    }

    #[test]
    fn a_text_says_how_often_a_quest_can_be_done() {
        for (text, often) in [
            ("Available Once", Some(1)),
            ("Available Once. Link (2 Quests)", Some(1)),
            ("Available 1 Time Only", Some(1)),
            ("Available 3 Times", Some(3)),
            ("Can be repeat", Some(0)),
            ("Not available", None),
        ] {
            assert_eq!(times(text), often, "{text}");
        }
    }

    #[test]
    fn a_text_may_call_a_monster_in_the_plural() {
        for (text, name, same) in [
            ("Baroi Wolves", "Baroi Wolf", true),
            ("Desert Bugs", "Desert Bug", true),
            ("Sand Worm", "Sandworm", true),
            ("Weasel", "Old Weasel", false),
        ] {
            assert_eq!(means(text, name), same, "{text}");
        }
    }
}
