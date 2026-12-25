//! The quests the server gives, read from the texts of the user's own client.
//! No table of the client names the monsters of a quest or the NPC that gives
//! it; the original server has both in a script. The texts name them: the line
//! of the journal says how many, the description which monsters, and a text of
//! its own who gives it. NPCs and items may also go by the quest's code name.
//! Which quests there are stands in `server/data/quests.tsv`, with the names and
//! numbers that the texts have wrong or do not say.

use std::collections::{BTreeMap, BTreeSet};

use sro_textdata::characterdata::{CharacterData, CharacterDataRow};
use sro_textdata::itemdata::{ItemData, ItemDataRow};
use sro_textdata::names::TextdataNames;
use sro_textdata::quest::{QuestRow, QuestTable};
use sro_textdata::questreward::{QuestRewardItems, QuestRewardRow};
use sro_textdata::{LoadError, Table};

use crate::tsv;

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
pub const LIST: &str = include_str!("../data/quests.tsv");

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
    /// The numbers of what its NPC says: that there is this quest, for the first
    /// time and to one who has done it, that it is taken, denied and not done yet,
    /// that the bag is too full for the items (0 where it gives none and has no such
    /// text), that it is paid, and at last what the player reads when it is done.
    pub texts: [u8; 8],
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
    /// The rarity they must have, 0 for an ordinary one, if only those count.
    pub rarity: Option<u8>,
    pub count: u32,
    pub item: Option<u32>,
}

/// The quests of `list` that the tables have, by their numbers. A quest whose
/// texts leave something open is an error, like a row that does not read.
pub(crate) fn read(
    list: &str,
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
    let entries = tsv::lines(list).map(|line| {
        let [quest, entry @ ..] = tsv::columns::<4>(line);
        (
            quest,
            entry.map(|column| Some(column).filter(|column| *column != "-")),
        )
    });
    let entries: BTreeMap<_, _> = entries.collect();
    let mut given = Vec::new();
    for (id, row) in &tables.quests.by_id {
        if let Some(entry) = entries.get(row.codename.as_str()) {
            let quest = tables.quest(*id, row, *entry);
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

/// What the list has for a quest where its texts are wrong or say nothing: its
/// NPC, its monsters, and [`Quest::texts`].
type Entry<'a> = [Option<&'a str>; 3];

impl Tables<'_> {
    fn quest(&self, id: u32, row: &QuestRow, entry: Entry) -> Result<Quest, String> {
        let [npc, monsters, texts] = entry;
        let reward = self.rewards.get(id).ok_or("it has no reward")?;
        let often = self.text(row.times_key.as_deref())?;
        // Where the two texts differ, the description agrees with the original server.
        let mut described = self.text(row.description_key.as_deref())?.split("<br>");
        let times = described.find_map(times).or_else(|| times(often));
        let exp = |amount| u32::try_from(amount).map_err(|_| "it gives too much experience");
        let after = self.before(&row.codename);
        let texts @ [_, _, _, _, _, no_room, _, _] = self.talk(&row.codename, texts)?;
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
            times: times.ok_or_else(|| format!("how often is {often:?}"))?,
            npc: self.giver(row, npc)?,
            texts,
            goals: self.goals(row, &after, monsters)?,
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

    fn goals(
        &self,
        row: &QuestRow,
        after: &BTreeSet<u32>,
        listed: Option<&str>,
    ) -> Result<Vec<Goal>, String> {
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
        let mut rarities = Vec::new();
        let monsters: Result<Vec<_>, _> = match listed {
            Some(codes) => {
                let codes = codes.split('/').map(|code| {
                    let (code, rarity) = rarity(code)?;
                    rarities.push(rarity);
                    self.monster(code)
                });
                codes.collect()
            }
            None => {
                let named = self
                    .text(row.description_key.as_deref())?
                    .split_once("• Monster</font></strong><br>")
                    .and_then(|(_, rest)| rest.split("<br>").next())
                    .ok_or("its description names no monster")?;
                let names = named.split(['/', ',']);
                names.map(|name| self.monsters(name)).collect()
            }
        };
        let mut monsters = monsters?;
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
            let own = line.strip_prefix("SN_CON_").and_then(|line| {
                let own = number(line.strip_prefix(row.codename.as_str())?);
                items.iter().find(|(of, _)| own == Some(*of))
            });
            let item = own.or(items.get(at)).map(|(_, item)| *item);
            let text = self.text(Some(line))?;
            // "Collect manho's wedding ring" is one.
            let one = item.is_some() && !text.contains(|c: char| c.is_ascii_digit());
            let count = if one { Some(1) } else { count(text) };
            goals.push(Goal {
                line: line.clone(),
                monsters,
                rarity: rarities.get(at).copied().flatten(),
                count: count.ok_or_else(|| format!("{line} says no number"))?,
                item,
            });
        }
        Ok(goals)
    }

    /// What monsters drop for the quest `code`, by numbers. The items go by its code
    /// name, with the number of their line where there are several.
    fn items(&self, code: &str) -> Vec<(u8, u32)> {
        let numbered = |(id, row): (&i32, &ItemDataRow)| {
            let rest = row.code_name().strip_prefix("ITEM_")?.strip_prefix(code)?;
            let number = if rest.is_empty() { 0 } else { number(rest)? };
            let dropped = matches!(row.type_ids(), Some((3, 3, 9, _)));
            dropped.then_some((number, u32::try_from(*id).ok()?))
        };
        let mut items: Vec<_> = self.items.0.iter().filter_map(numbered).collect();
        items.sort_unstable();
        items
    }

    /// [`Quest::texts`] of the quest `code`, from the list or by how many there are.
    /// The first may have the number 2, and of seven the fifth is for the full bag.
    fn talk(&self, code: &str, listed: Option<&str>) -> Result<[u8; 8], String> {
        let there = |number: &u8| {
            let key = format!("SN_TALK_{code}_{number:02}");
            self.texts.get(&key).is_some()
        };
        let there: Vec<u8> = (1..=9).filter(there).collect();
        let texts = match (listed, &there[..]) {
            (Some(listed), _) => {
                let numbers = listed.split(',').map(|number| number.parse().ok());
                let numbers: Option<Vec<u8>> = numbers.collect();
                numbers.and_then(|numbers| numbers.try_into().ok())
            }
            (None, &[offer, taken, denied, running, paid, done]) => {
                Some([offer, offer, taken, denied, running, 0, paid, done])
            }
            (None, &[offer, taken, denied, running, full, paid, done]) => {
                Some([offer, offer, taken, denied, running, full, paid, done])
            }
            _ => None,
        };
        let known = |number: &u8| *number == 0 || there.contains(number);
        let texts = texts.filter(|texts| texts.iter().all(known));
        texts.ok_or_else(|| format!("its NPC has the texts {there:?}"))
    }

    fn text(&self, key: Option<&str>) -> Result<&str, String> {
        let text = key.and_then(|key| self.texts.get(key));
        text.ok_or_else(|| format!("no text for {}", key.unwrap_or("xxx")))
    }

    /// The monster with the code name `code`.
    fn monster(&self, code: &str) -> Result<Vec<u32>, String> {
        let monsters = self.models(|row| row.is_monster() && row.code_name() == code);
        let found = Some(monsters).filter(|monsters| !monsters.is_empty());
        found.ok_or_else(|| format!("there is no monster {code}"))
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

    /// The NPC that gives the quest of `row`: the one of the list, else the one that
    /// has its code name, else the one whose name is in its text.
    fn giver(&self, row: &QuestRow, listed: Option<&str>) -> Result<u32, String> {
        let text = self.text(row.giver_key.as_deref())?;
        let quest = row.codename.as_str();
        let own = quest.rsplit_once('_').map_or(quest, |(npc, _)| npc);
        let own = listed.map_or_else(|| own.replacen("QNO", "NPC", 1), str::to_owned);
        let mut npcs = self.models(|row| *row.code_name() == own);
        if npcs.is_empty() && listed.is_none() {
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

/// The number at the end of a code name, of which it is the `rest`.
fn number(rest: &str) -> Option<u8> {
    rest.strip_prefix('_')?.parse().ok()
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

/// How often a quest can be done, if the text says it: "Available Once",
/// "Available 3 Times", or "Can be repeat" for 0, whatever comes behind a full
/// stop. The client is told in four bits.
fn times(text: &str) -> Option<u8> {
    match text.split('.').next()? {
        "Can be repeat" => Some(0),
        "Available Once" => Some(1),
        "Available twice" => Some(2),
        often => {
            let often = count(often.strip_prefix("Available ")?)?;
            often.try_into().ok().filter(|times| *times < 16)
        }
    }
}

/// What the list has for a monster: its code name and, after a `=`, the rarity
/// that it must have.
fn rarity(listed: &str) -> Result<(&str, Option<u8>), String> {
    let Some((code, rarity)) = listed.split_once('=') else {
        return Ok((listed, None));
    };
    match rarity {
        "normal" => Ok((code, Some(0))),
        "champion" => Ok((code, Some(1))),
        "giant" => Ok((code, Some(4))),
        _ => Err(format!("no monster is {rarity}")),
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
    use crate::nest::NEST_FILES;
    use crate::refdata::RefData;

    const WEASELS: &str = "QNO_CH_SOLDIER_EA1_1";
    const WOLVES: &str = "QNO_EU_CONS_5";
    const TIGERS: &str = "QNO_CH_SPECIAL_1";

    /// A list of these three, whose texts say all.
    const THREE: &str =
        "QNO_CH_SOLDIER_EA1_1\t-\t-\t-\nQNO_CH_SPECIAL_1\t-\t-\t-\nQNO_EU_CONS_5\t-\t-\t-\n";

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

    /// The same where the hunt for weasels gives 330 potions and no gold.
    pub(crate) fn given_with_potions() -> RefData {
        let tables = tables_with_potions();
        refdata(tables.map(|table| table.replace("1000\t2752", "0\t2752"))).unwrap()
    }

    /// The same where the hunt for weasels can be done without an end, and its NPC
    /// says the text 7 to one who has done it.
    pub(crate) fn given_again() -> RefData {
        let mut tables = tables();
        tables[5] += &talk(WEASELS, 7..=7);
        tables[6] = tables[6].replace("Available 1 Time Only", "Can be repeat");
        let list = THREE.replacen("\t-\n", "\t1,7,2,3,4,0,5,6\n", 1);
        listed(&list, tables).unwrap()
    }

    /// The same where the hunt for weasels asks for ordinary ones, and in a second
    /// line for 5 champions.
    pub(crate) fn given_apart() -> RefData {
        with_a_second_line("MOB_CH_GYO=normal/MOB_CH_GYO=champion").unwrap()
    }

    /// The hunt for weasels has two lines, and the list has `monsters` for them.
    fn with_a_second_line(monsters: &str) -> Result<RefData, String> {
        let mut tables = tables();
        let (first, second) = (format!("SN_CON_{WEASELS}"), format!("SN_CON_{WEASELS}_2"));
        tables[1] = tables[1].replace(&format!("{first}\txxx"), &format!("{first}\t{second}"));
        tables[4] += &text(&second, "Hunt 5 Champion Weasels (%d)");
        let list = THREE.replacen("\t-\t-\t-\n", &format!("\t-\t{monsters}\t-\n"), 1);
        listed(&list, tables)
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

    fn refdata(tables: [String; 8]) -> Result<RefData, String> {
        listed(THREE, tables)
    }

    /// The quests of `list` in `tables`, over the monsters, NPCs and items that they
    /// name. The wolf of an event has the name of the ordinary one.
    fn listed(list: &str, tables: [String; 8]) -> Result<RefData, String> {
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
        data.add_quests(list, tables.each_ref().map(String::as_str))?;
        Ok(data)
    }

    fn goal(line: &str, monsters: &[u32], count: u32) -> Goal {
        Goal {
            line: line.to_owned(),
            monsters: monsters.to_vec(),
            rarity: None,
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
                texts: [1, 1, 2, 3, 4, 0, 5, 6],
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
                texts: [2, 2, 3, 4, 5, 0, 6, 7],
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
                texts: [1, 1, 2, 3, 4, 0, 5, 6],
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
        let champions = dir.join(NEST_FILES[0]).exists();
        let listed = tsv::lines(LIST).filter(|line| champions || !line.contains('='));
        assert_eq!(quests.len(), listed.count());
        for quest in quests {
            let code = quest.code.as_str();
            let given = |id: &u32| quests.iter().any(|quest| quest.id == *id);
            assert!(quest.after.iter().all(given), "{code} follows another");
            assert!(placed(&quest.npc), "{code} has no NPC");
            for goal in &quest.goals {
                assert!(goal.monsters.iter().any(placed), "{code} has no monsters");
                let nests = data.nests.iter();
                let mut nests = nests.filter(|nest| goal.monsters.contains(&nest.ref_id));
                let special = nests.any(|nest| nest.champions.is_some_and(|(share, _)| share > 0));
                assert!(
                    special || goal.rarity.unwrap_or(0) == 0,
                    "{code} has no champions"
                );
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
    /// of them it is an error. A line alone asks for the item with its number, too,
    /// and for one piece if it says no more.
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
        data.add_quests(THREE, tables.each_ref().map(String::as_str))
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

        tables[1] = tables[1].replace("SN_CON_QNO_CH_SPECIAL_1\tSN", "SN");
        tables[1] = tables[1].replace("SPECIAL_1_2\txxx", "SPECIAL_1_2\txxx\txxx");
        tables[4] = tables[4].replace("2 Tiger's Claw", "Tiger's Claw");
        data.add_quests(THREE, tables.each_ref().map(String::as_str))
            .unwrap();
        let claw = piece("SN_CON_QNO_CH_SPECIAL_1_2", 3956, 1);
        assert_eq!(data.quests()[1].goals, [claw]);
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

    /// Its NPC, its monsters, and which of its texts is for what. What the list names
    /// has to be there.
    #[test]
    fn the_list_says_what_the_texts_leave_open() {
        let mut tables = tables();
        tables[5] += &talk(WEASELS, 7..=9);
        let read = |npc: &str, monsters: &str, texts: &str| {
            let list = format!("{WEASELS}\t{npc}\t{monsters}\t{texts}\n");
            listed(&list, tables.clone())
        };
        assert!(read("-", "-", "-").is_err());

        let (npc, tigers) = ("NPC_EU_SPECIAL", "MOB_CH_TIGER/MOB_CH_TIGER_CLON");
        let data = read(npc, tigers, "1,2,4,5,6,8,7,9").unwrap();
        let [quest] = data.quests() else {
            panic!("one quest");
        };
        assert_eq!(quest.npc, 7500);
        assert_eq!(quest.goals[0].monsters, [1947, 1946]);
        assert_eq!(quest.texts, [1, 2, 4, 5, 6, 8, 7, 9]);

        for (npc, monsters, texts) in [
            ("NPC_EU_NOBODY", tigers, "1,2,4,5,6,8,7,9"),
            (npc, "MOB_CH_NOBODY", "1,2,4,5,6,8,7,9"),
            (npc, tigers, "1,2,4,5,6,8,7,10"),
            (npc, tigers, "1,2,4,5,6,7,9"),
        ] {
            assert!(read(npc, monsters, texts).is_err());
        }
    }

    #[test]
    fn the_list_tells_champions_and_giants_from_ordinary_monsters() {
        let rarities = |monsters: &str| {
            let data = with_a_second_line(monsters)?;
            let goals = data.quests()[0].goals.iter();
            Ok::<_, String>(goals.map(|goal| goal.rarity).collect::<Vec<_>>())
        };
        let apart = rarities("MOB_CH_GYO=normal/MOB_CH_GYO=champion").unwrap();
        assert_eq!(apart, [Some(0), Some(1)]);
        let apart = rarities("MOB_CH_GYO/MOB_CH_GYO=giant").unwrap();
        assert_eq!(apart, [None, Some(4)]);
        assert!(rarities("MOB_CH_GYO/MOB_CH_GYO=big").is_err());
    }

    /// Without the tables that are exported for them, no nest has champions.
    #[test]
    fn a_quest_for_champions_is_not_given_where_none_comes_up() {
        let mut data = given_apart();
        assert_eq!(data.quests().len(), 3);
        data.add_nests([""; 3]).unwrap();
        assert_eq!(data.quests().len(), 2);
    }

    #[test]
    fn an_npc_can_say_that_the_bag_is_full() {
        let mut tables = tables();
        tables[5] += &talk(WEASELS, 7..=7);
        let texts = refdata(tables).unwrap().quests()[0].texts;
        assert_eq!(texts, [1, 1, 2, 3, 4, 5, 6, 7]);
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
            ("Available twice", Some(2)),
            ("Can be repeat", Some(0)),
            ("Hunt 14 Weasels", None),
        ] {
            assert_eq!(times(text), often, "{text}");
        }
        let weasels = "Old Weasel/ Weasel<br>";
        let data = given_with(weasels, &format!("{weasels}Available 3 times<br>"));
        assert_eq!(data.quests()[0].times, 3);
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
