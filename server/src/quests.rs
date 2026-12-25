//! The quests the server gives, read from the texts of the user's own client.
//! No table of the client names the monsters of a quest or the NPC that gives
//! it; the original server has both in a script. The texts name them for a quest
//! that asks for kills: the line of the journal says how many, the description
//! which monsters, and a text of its own who gives it.

use sro_textdata::characterdata::{CharacterData, CharacterDataRow};
use sro_textdata::names::TextdataNames;
use sro_textdata::quest::{QuestRow, QuestTable};
use sro_textdata::questreward::QuestRewardRow;
use sro_textdata::{LoadError, Table};

/// The files the quests are read from: the quests, their lines, their rewards,
/// and the texts with the lines, the descriptions and the names.
pub const QUEST_FILES: [&str; 6] = [
    "questdata.txt",
    "questcontentsdata.txt",
    "refqusetreward.txt",
    "textquest_speech&name.txt",
    "textquest_otherstring.txt",
    "textdata_object.txt",
];

/// The quests that are given. Each asks for kills, pays in gold, experience and
/// skill points and follows no other: the user's files say so of every one.
const GIVEN: [&str; 27] = [
    "QNO_CH_SOLDIER_EA1_1",
    "QNO_EU_CONS_5",
    "QNO_WC_SOLDIER_EA2_1",
    "QNO_WC_HORSE_3",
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
];

/// The quests whose text does not call the NPC by its name, with that NPC:
/// "Iyang, solider of Jangan's east gate" is the Soldier Iyang.
const GIVERS: [(&str, &str); 3] = [
    ("QNO_CH_SOLDIER_EA1_1", "NPC_CH_SOLDIER_EA1"),
    ("QNO_WC_SOLDIER_EA2_1", "NPC_WC_SOLDIER_EA2"),
    ("QNO_WC_HORSE_3", "NPC_WC_HORSE"),
];

/// A quest that asks for kills and gives gold, experience and skill points.
#[derive(Clone, Debug, PartialEq)]
pub struct Quest {
    pub id: u32,
    /// Its code name, which the keys of its texts are made of.
    pub code: String,
    /// The level it is given from.
    pub level: u8,
    /// How often a character can do it, 0 for as often as it likes.
    pub times: u8,
    /// The NPC that gives it and takes it back.
    pub npc: u32,
    pub goals: Vec<Goal>,
    pub gold: u64,
    pub exp: u32,
    pub skill_exp: u32,
    pub skill_points: u32,
}

/// A line of a quest: `count` kills of any of `monsters`.
#[derive(Clone, Debug, PartialEq)]
pub struct Goal {
    /// The key of its text in the journal.
    pub line: String,
    pub monsters: Vec<u32>,
    pub count: u32,
}

/// The quests of [`GIVEN`] that the tables have, by their numbers. A quest whose
/// texts leave something open is an error, like a row that does not read.
pub(crate) fn read(tables: [&str; 6], characters: &CharacterData) -> Result<Vec<Quest>, String> {
    let failed = |error: LoadError| error.to_string();
    let [quests, lines, rewards, texts @ ..] = tables;
    let mut tables = Tables {
        quests: QuestTable::parse(quests, lines).map_err(failed)?,
        rewards: Table::parse(rewards).map_err(failed)?,
        texts: TextdataNames::default(),
        characters,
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
    texts: TextdataNames,
    characters: &'a CharacterData,
}

impl Tables<'_> {
    fn quest(&self, id: u32, row: &QuestRow) -> Result<Quest, String> {
        let contents = self.quests.contents(&row.codename);
        let lines = &contents.ok_or("it has no lines")?.objective_keys;
        let reward = self.rewards.get(id).ok_or("it has no reward")?;
        let monsters = self
            .text(row.description_key.as_deref())?
            .split_once("• Monster</font></strong><br>")
            .and_then(|(_, after)| after.split("<br>").next())
            .ok_or("its description names no monster")?;
        let monsters = monsters.split(['/', ',']).map(|name| self.monsters(name));
        let mut monsters = monsters.collect::<Result<Vec<_>, _>>()?;
        // One line counts every monster, of several each has its own.
        if lines.len() == 1 {
            monsters = vec![monsters.concat()];
        }
        if lines.len() != monsters.len() {
            let (lines, monsters) = (lines.len(), monsters.len());
            return Err(format!("it has {lines} lines for {monsters} monsters"));
        }
        let mut goals = Vec::new();
        for (line, monsters) in lines.iter().zip(monsters) {
            let count = count(self.text(Some(line))?);
            goals.push(Goal {
                line: line.clone(),
                monsters,
                count: count.ok_or_else(|| format!("{line} says no number"))?,
            });
        }
        let often = self.text(row.times_key.as_deref())?;
        let exp = |amount| u32::try_from(amount).map_err(|_| "it gives too much experience");
        Ok(Quest {
            id,
            code: row.codename.clone(),
            level: row.required_level,
            times: times(often).ok_or_else(|| format!("how often is {often:?}"))?,
            npc: self.giver(row)?,
            goals,
            gold: reward.gold,
            exp: exp(reward.exp)?,
            skill_exp: exp(reward.skill_exp)?,
            skill_points: reward.skill_points,
        })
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

    /// The NPC that gives the quest of `row`.
    fn giver(&self, row: &QuestRow) -> Result<u32, String> {
        let text = self.text(row.giver_key.as_deref())?;
        let known = GIVERS.iter().find(|(quest, _)| *quest == row.codename);
        let npcs = self.models(|row| match known {
            Some((_, npc)) => row.code_name() == npc,
            None => {
                matches!(row.type_ids(), Some((1, 2, 2, _)))
                    && self.name(row).is_some_and(|name| text.contains(name))
            }
        });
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
/// be repeat" for 0. The client is told in four bits.
fn times(text: &str) -> Option<u8> {
    match text {
        "Can be repeat" => Some(0),
        "Available Once" => Some(1),
        _ => count(text)?.try_into().ok().filter(|times| *times < 16),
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
    use std::path::PathBuf;

    use sro_textdata::decode_textdata;
    use sro_textdata::questreward::QuestRewardItems;

    use super::*;
    use crate::features::testing::row;
    use crate::refdata::RefData;

    const WEASELS: &str = "QNO_CH_SOLDIER_EA1_1";
    const WOLVES: &str = "QNO_EU_CONS_5";

    fn text(key: &str, english: &str) -> String {
        format!("1\t{key}\t\t\t\t\t\t\t\t{english}\n")
    }

    /// The tables of [`QUEST_FILES`] with two of the quests that are given, as the
    /// user's data has them, and one that is not and has no texts here.
    fn tables() -> [String; 6] {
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
        let (weasels, wolves) = (WEASELS, WOLVES);
        [
            [
                quest(3, "QNO_CH_SMITH_1", 0),
                quest(5, weasels, 3),
                quest(154, wolves, 5),
            ]
            .concat(),
            [lines(weasels), lines(wolves)].concat(),
            [
                reward(5, weasels, "1000\t2752\t0"),
                reward(154, wolves, "950\t4160\t1500"),
            ]
            .concat(),
            [
                text(&format!("SN_CON_{weasels}"), "Hunt 14 Weasel (%d)"),
                text(&format!("SN_CON_{wolves}"), "Hunt 20 Baroi Wolves (%d)"),
            ]
            .concat(),
            [
                text(
                    &format!("SN_PAYCON_{weasels}"),
                    &monster("Old Weasel/ Weasel"),
                ),
                text(&format!("SN_PAYCON_{wolves}"), &monster("Baroi Wolves")),
                text(
                    &format!("SN_NN_{weasels}"),
                    "Iyang, solider of Jangan's east gate",
                ),
                text(
                    &format!("SN_NN_{wolves}"),
                    "Constantinople Specialty Trader Tina",
                ),
                text(&format!("SN_NC_{weasels}"), "Available 1 Time Only"),
                text(&format!("SN_NC_{wolves}"), "Available 1 Time Only"),
            ]
            .concat(),
            [
                text("SN_NPC_CH_SOLDIER_EA1", "Soldier Iyang"),
                text("SN_NPC_EU_SPECIAL", "Specialty Trader Tina"),
                text("SN_MOB_CH_GYO", "Weasel"),
                text("SN_MOB_CH_GYO_CLON", "Old Weasel"),
                text("SN_MOB_EU_BARUSWOLF_CLON", "Baroi Wolf"),
                text("SN_MOB_EVE_STRONG_EU_BARUSWOLF_CLON", "Baroi Wolf"),
            ]
            .concat(),
        ]
    }

    /// The quests that are given, with their NPCs and monsters.
    pub(crate) fn given() -> RefData {
        refdata(tables()).unwrap()
    }

    /// The same where the tables have `instead` for `said`.
    pub(crate) fn given_with(said: &str, instead: &str) -> RefData {
        refdata(tables().map(|table| table.replace(said, instead))).unwrap()
    }

    /// The quests of `tables`, over the monsters and NPCs that they name. The
    /// wolf of an event has the name of the ordinary one.
    fn refdata(tables: [String; 6]) -> Result<RefData, String> {
        let mut data = RefData::default();
        for (id, code, kind) in [
            ("2033", "NPC_CH_SOLDIER_EA1", "2"),
            ("7500", "NPC_EU_SPECIAL", "2"),
            ("1936", "MOB_CH_GYO_CLON", "1"),
            ("1937", "MOB_CH_GYO", "1"),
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
        }
    }

    fn the_two() -> [Quest; 2] {
        [
            Quest {
                id: 5,
                code: "QNO_CH_SOLDIER_EA1_1".to_owned(),
                level: 3,
                times: 1,
                npc: 2033,
                goals: vec![goal("SN_CON_QNO_CH_SOLDIER_EA1_1", &[1936, 1937], 14)],
                gold: 1000,
                exp: 2752,
                skill_exp: 0,
                skill_points: 0,
            },
            Quest {
                id: 154,
                code: "QNO_EU_CONS_5".to_owned(),
                level: 5,
                times: 1,
                npc: 7500,
                goals: vec![goal("SN_CON_QNO_EU_CONS_5", &[5854], 20)],
                gold: 950,
                exp: 4160,
                skill_exp: 1500,
                skill_points: 0,
            },
        ]
    }

    #[test]
    fn a_quest_is_what_its_texts_say() {
        assert_eq!(given().quests(), the_two());
    }

    /// The whole list against the user's own files: none of its quests gives an item
    /// or follows another, and each has its NPC and its monsters in the world.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
    fn the_users_quests_can_be_given() {
        let dir = PathBuf::from(std::env::var("OPENROAD_TEXTDATA_DIR").unwrap());
        let file = |name: &str| decode_textdata(&std::fs::read(dir.join(name)).unwrap());
        let data = RefData::load(&dir).unwrap();
        let table = QuestTable::parse(&file(QUEST_FILES[0]), &file(QUEST_FILES[1])).unwrap();
        let items = QuestRewardItems::parse(&file("refquestrewarditems.txt")).unwrap();

        let rows = table.by_id.values();
        let contents = rows.filter_map(|row| table.contents(&row.codename));
        let next = contents.filter_map(|contents| contents.follow_up.as_deref());
        let next: Vec<&str> = next.flat_map(|quests| quests.split(',')).collect();
        let placed = |model: &u32| data.nests.iter().any(|nest| nest.ref_id == *model);

        let quests = data.quests();
        assert_eq!(quests.len(), GIVEN.len());
        for quest in quests {
            let code = quest.code.as_str();
            assert!(items.items(quest.id).is_empty(), "{code} gives an item");
            assert!(!next.contains(&code), "{code} follows another quest");
            assert!(placed(&quest.npc), "{code} has no NPC");
            for goal in &quest.goals {
                assert!(goal.monsters.iter().any(placed), "{code} has no monsters");
            }
        }
        assert!(the_two().iter().all(|quest| quests.contains(quest)));
    }

    #[test]
    fn of_two_lines_each_has_its_own_monster() {
        let mut tables = tables();
        tables[1] = tables[1].replace(
            "SN_CON_QNO_EU_CONS_5\txxx",
            "SN_CON_QNO_EU_CONS_5\tSN_CON_QNO_EU_CONS_5_2",
        );
        tables[3] += &text("SN_CON_QNO_EU_CONS_5_2", "Hunt 7 Weasels (%d)");
        tables[4] = tables[4].replace("Baroi Wolves", "Baroi Wolves / Weasel");
        let goals = [
            goal("SN_CON_QNO_EU_CONS_5", &[5854], 20),
            goal("SN_CON_QNO_EU_CONS_5_2", &[1937], 7),
        ];
        assert_eq!(refdata(tables).unwrap().quests()[1].goals, goals);
    }

    /// Without a number, with a monster nobody is called, with one monster for
    /// two lines, with an NPC that is not there, or for more times than the client
    /// can be told.
    #[test]
    fn a_quest_whose_texts_leave_something_open_is_an_error() {
        for (said, instead) in [
            ("Hunt 14 Weasel (%d)", "Hunt Weasels (%d)"),
            ("Old Weasel/ Weasel", "Old Weasel/ Marten"),
            (
                "SN_CON_QNO_EU_CONS_5\txxx",
                "SN_CON_QNO_EU_CONS_5\tSN_CON_QNO_EU_CONS_5",
            ),
            (
                "Constantinople Specialty Trader Tina",
                "Specialty Trader Marta",
            ),
            ("Available 1 Time Only", "Available 16 Times"),
        ] {
            let tables = tables().map(|table| table.replace(said, instead));
            assert!(refdata(tables).is_err(), "{instead}");
        }
    }

    #[test]
    fn a_text_says_how_often_a_quest_can_be_done() {
        for (text, often) in [
            ("Available Once", Some(1)),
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
