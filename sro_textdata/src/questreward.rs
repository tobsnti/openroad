//! Quest reward tables: `refqusetreward.txt` (note the original's typo) and
//! `refquestrewarditems.txt`.
//!
//! Idea: the reward UI's mode is a **data** switch, not a UI variant. Column 7
//! of `refqusetreward.txt` is `SelectionCnt`: `0` in 678 of the 695 data rows
//! (receive every listed item) and `1` in 17 (pick exactly one); the corpus
//! never carries a value above 1. `refquestrewarditems.txt` then lists the
//! per-quest reward rows — for a `SelectionCnt=1` quest those rows are the
//! candidate pool (at most 14 in this corpus), for a `SelectionCnt=0` quest
//! they are all granted.
//!
//! Neither file has a header row, so only the columns are read that a second
//! source names: the client's own reward texts do for gold and experience
//! ([`QuestRewardRow`]).
//! `refquestrewarditems.txt` also carries the literal comment line
//! `//DBtoMedia`, which is why a line count of that file is one more than its
//! row count (`docs/re/ui/quest-reward-window.md` §3).

use std::collections::HashMap;

use crate::{LoadError, Row, Table};

/// A row of `refqusetreward.txt`. Column 7 is `SelectionCnt`; columns 10 and
/// 11 **[V]** are gold and experience, named against the client's *own*
/// pre-rendered reward text (`SN_PAYCON_*` in `textquest_otherstring.txt`):
/// `[10]` appears in its quest's reward sentence in 399 of the 402 rows where
/// it is non-zero, `[11]` in 502 of 610, and every miss inspected is the
/// text's thousands separator (`186,120` for `186120`), not a disagreement.
/// `QNO_CH_SMITH_1`: `[10]=205 [11]=270` vs "Exp 270 / GOLD 205".
/// Column 12 **[V]** is skill experience by the same texts: 244 of the 252
/// rows where it is non-zero say so, 3 have no text and 5 say it otherwise.
/// `QNO_EU_CONS_5`: `[12]=1500` vs "Skill Exp 1500".
/// Column 13 **[V]** is skill points: the texts of all 252 rows where it is
/// non-zero say so. `QNO_SD_NO_003`: `[13]=1600`.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["refqusetreward.txt"], columns = 25)]
pub struct QuestRewardRow {
    #[row(key)]
    pub quest: u32,
    #[row(skip = 6)]
    pub selection: u32,
    #[row(skip = 2)]
    pub gold: u64,
    pub exp: u64,
    pub skill_exp: u64,
    pub skill_points: u32,
}

/// A row of `refquestrewarditems.txt`: quest id, item codename, count.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["refquestrewarditems.txt"], columns = 12)]
pub struct QuestRewardItemRow {
    pub quest: u32,
    #[row(skip = 2)]
    pub codename: String,
    #[row(skip = 3)]
    pub count: u32,
}

/// Per-quest `SelectionCnt` (`true` = the player picks exactly one).
#[derive(Debug, Clone, Default)]
pub struct QuestRewardModes(pub HashMap<u32, bool>);

/// What a quest pays (columns 10 to 13).
#[derive(Debug, Clone, Default)]
pub struct QuestRewardValues(pub HashMap<u32, QuestRewardValue>);

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct QuestRewardValue {
    pub gold: u64,
    pub exp: u64,
    pub skill_exp: u64,
    pub skill_points: u32,
}

impl QuestRewardValues {
    pub fn parse(content: &str) -> Result<Self, LoadError> {
        let rows = Table::<QuestRewardRow>::parse(content)?.into_rows();
        let values = rows.into_iter().map(|row| {
            let value = QuestRewardValue {
                gold: row.gold,
                exp: row.exp,
                skill_exp: row.skill_exp,
                skill_points: row.skill_points,
            };
            (row.quest, value)
        });
        Ok(QuestRewardValues(values.collect()))
    }

    /// What a quest pays, `None` for an id the table does not carry (ids
    /// 220 and 399 have no row here either).
    pub fn get(&self, quest: u32) -> Option<QuestRewardValue> {
        self.0.get(&quest).copied()
    }
}

/// Per-quest reward rows, in file order.
#[derive(Debug, Clone, Default)]
pub struct QuestRewardItems(pub HashMap<u32, Vec<QuestRewardItem>>);

#[derive(Debug, Clone, PartialEq)]
pub struct QuestRewardItem {
    pub codename: String,
    /// Column 7. `1` for every pick-one candidate in this corpus and larger
    /// for stacked consumables (28 HP potions on `QNO_CH_POTION_1`), so it
    /// reads as a quantity — **[S]**, the column is unnamed in the data.
    pub count: u32,
}

impl QuestRewardModes {
    pub fn parse(content: &str) -> Result<Self, LoadError> {
        let rows = Table::<QuestRewardRow>::parse(content)?.into_rows();
        let modes = rows.into_iter().map(|row| (row.quest, row.selection > 0));
        Ok(QuestRewardModes(modes.collect()))
    }

    /// `true` when the quest's reward is a choose-one pick.
    pub fn choose_one(&self, quest: u32) -> bool {
        self.0.get(&quest).copied().unwrap_or(false)
    }
}

impl QuestRewardItems {
    /// The rows that name an item; `xxx` names none (5 rows in the v1.188
    /// data).
    pub fn parse(content: &str) -> Result<Self, LoadError> {
        let mut map: HashMap<u32, Vec<QuestRewardItem>> = HashMap::new();
        for row in Table::<QuestRewardItemRow>::parse(content)?.into_rows() {
            let codename = row.codename.trim();
            if codename.is_empty() || codename == "xxx" {
                continue;
            }
            map.entry(row.quest).or_default().push(QuestRewardItem {
                codename: codename.to_owned(),
                count: row.count,
            });
        }
        Ok(QuestRewardItems(map))
    }

    pub fn items(&self, quest: u32) -> &[QuestRewardItem] {
        self.0.get(&quest).map(Vec::as_slice).unwrap_or(&[])
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// Real rows from `refqusetreward.txt`: `QNO_CH_SMITH_1` (id 3) is a
    /// receive-all quest and `QNO_CH_SHAMAN_1` (id 9) is one of the 17
    /// pick-one quests — the two shapes the mode switch has to separate.
    #[test]
    fn selection_cnt_decides_the_mode() {
        let content = "3\tQNO_CH_SMITH_1\t1\t1\t0\t0\t0\t0\t0\t0\t205\t270\t0\t0\r\n\
                       9\tQNO_CH_SHAMAN_1\t1\t0\t1\t1\t1\t1\t0\t0\t0\t0\t0\t0\r\n\
                       //comment";
        let modes = QuestRewardModes::parse(content).unwrap();
        assert_eq!(modes.0.len(), 2);
        assert!(!modes.choose_one(3), "678 quests receive every item");
        assert!(modes.choose_one(9), "17 quests pick exactly one");
        // an unknown quest is not a picker
        assert!(!modes.choose_one(12345));
    }

    /// The columns of what a quest pays, on four rows that the client's own
    /// reward text agrees with.
    #[test]
    fn what_a_quest_pays_comes_from_columns_ten_to_thirteen() {
        let content = "3\tQNO_CH_SMITH_1\t1\t1\t0\t0\t0\t0\t0\t0\t205\t270\t0\t0\r\n\
                       11\tQNO_CH_GENARAL_SP_1\t1\t1\t0\t0\t0\t0\t0\t0\t0\t14500\t0\t0\r\n\
                       154\tQNO_EU_CONS_5\t1\t1\t0\t0\t0\t0\t0\t0\t950\t4160\t1500\t0\r\n\
                       426\tQNO_SD_NO_003\t1\t1\t0\t0\t0\t0\t0\t0\t9362\t28015403\t0\t1600\r\n\
                       //comment";
        let values = QuestRewardValues::parse(content).unwrap();
        assert_eq!(
            values.get(3),
            Some(QuestRewardValue {
                gold: 205,
                exp: 270,
                skill_exp: 0,
                skill_points: 0,
            }),
            "\"Exp 270 / GOLD 205\" in the quest's own SN_PAYCON text"
        );
        assert_eq!(
            values.get(11),
            Some(QuestRewardValue {
                gold: 0,
                exp: 14500,
                skill_exp: 0,
                skill_points: 0,
            }),
            "\"Experience 14500 / 50 Vigor recovery herbs\" — no gold"
        );
        assert_eq!(
            values.get(154).unwrap().skill_exp,
            1500,
            "\"Skill Exp 1500\""
        );
        assert_eq!(
            values.get(426).unwrap().skill_points,
            1600,
            "\"Skill Points 1600\""
        );
        // an id the table has no row for stays absent instead of reading 0/0
        assert_eq!(values.get(220), None);
    }

    /// Real rows from `refquestrewarditems.txt`, including the `//DBtoMedia`
    /// comment line that makes the file's line count one more than its row
    /// count — a distinction `docs/re/systems/quest.md:113` got wrong.
    #[test]
    fn reward_items_skip_the_comment_line() {
        let content = "6\tQNO_CH_POTION_1\t0\tITEM_ETC_HP_POTION_01\txxx\txxx\t0\t28\t0\txxx\r\n\
                       9\tQNO_CH_SHAMAN_1\t0\tITEM_CH_SWORD_02_B\txxx\txxx\t0\t1\t0\txxx\r\n\
                       9\tQNO_CH_SHAMAN_1\t0\tITEM_CH_BLADE_02_B\txxx\txxx\t0\t1\t0\txxx\r\n\
                       //DBtoMedia";
        let items = QuestRewardItems::parse(content).unwrap();
        assert_eq!(items.0.len(), 2, "the comment line is not a row");
        assert_eq!(
            items.items(6),
            [QuestRewardItem {
                codename: "ITEM_ETC_HP_POTION_01".into(),
                count: 28,
            }]
        );
        // candidates keep file order
        let shaman: Vec<&str> = items
            .items(9)
            .iter()
            .map(|item| item.codename.as_str())
            .collect();
        assert_eq!(shaman, ["ITEM_CH_SWORD_02_B", "ITEM_CH_BLADE_02_B"]);
        assert_eq!(items.items(999), []);
    }
}
