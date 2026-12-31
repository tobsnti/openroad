//! Quest structure tables: `questdata.txt` (quest **id** → codename, level,
//! title key) and `questcontentsdata.txt` (**codename** → objective keys and
//! follow-up quest).
//!
//! Idea: these two tables are the *decoration* of a journal, never its spine.
//! The server sends the active set on the wire (`packets::agent::quest`), and
//! two of the nine ids our own server sends for one character (220, 399) have
//! **no row** in this 706-row `questdata.txt` at all — verified lookup, with
//! the other seven ids of the same packet as the positive control. So the
//! tables are joined by two
//! *independent* keys on purpose:
//!
//! * `by_id` — what `questdata.txt` can say about a wire id (may be nothing).
//! * `contents` — keyed by **codename**, which the wire itself always carries
//!   inside the objective key `SN_CON_<codename>[_NN]`. Both missing ids do
//!   have a `questcontentsdata.txt` row, so the codename route decorates a
//!   quest the id route cannot ([`QuestTable::codename_for_objective_key`]).
//!
//! Columns consumed, and the ones deliberately left alone (a journal needs four
//! of the 29):
//!
//! `questdata.txt` (12 columns): `[1] id`, `[2] codename`, `[3] required
//! level`, `[5] SN_<codename>` = title key, `[8] SN_PAYCON_*` = description key,
//! `[9] SN_NN_*` = the key of who gives it and `[10] SN_NC_*` = the key of how
//! often it can be done; the texts of the last three are in
//! `textquest_otherstring.txt`. **Not read:** `[0] service` (only
//! used as the row filter — `1` in all 706 data rows, the one other line is
//! the literal `//DBtoMedia` comment), `[4]` the Korean name (we display the
//! string table, not the raw table text), `[6] SN_PAY_*`, one more key of the
//! *detail pane*; `[7]` is `xxx` in all 706 rows and `[11]` is empty.
//!
//! `questcontentsdata.txt` (17 columns): `[0] codename`, `[3]` the codenames of
//! the follow-up quests (`xxx` = none; 373 of 985 rows carry some, ten of them
//! several), `[5..=12]` up to eight
//! `SN_CON_*` objective keys, and `[4]` 1 if a character that gives the quest up
//! can take it again: the original client asks it with another text for 0, which 61
//! of the 985 rows have [F OpenVSRO, e404152d5]. `[14]` is the level that a character
//! needs to take the quest, in 442 rows, and `xxx` in the others. The original client
//! drops the column. The original server has the levels of 26 of these quests in its
//! code, and all of them are the same there [F OpenVSRO, e404152d5]. **Not read:** `[1]`
//! Korean description, `[2]` (∈ {0,1,3}, unlabelled), `[13]` 1 where the quest is only for
//! some minutes: without a number of them from the server the client says that none are
//! left [F OpenVSRO, e404152d5], `[15]` `xxx`, but the first of six quests that belong
//! together (`QNO_RM_MEETROC_*`) in the rows of these, `[16]` a 0/1 flag.

use std::collections::HashMap;

use crate::{LoadError, Row, Table};

/// The placeholder both files use for "no value".
const NONE_MARKER: &str = "xxx";

/// A row of `questdata.txt`.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["questdata.txt"], columns = 11, service)]
pub struct QuestDataRow {
    #[row(key)]
    pub id: u32,
    pub codename: String,
    pub required_level: u8,
    #[row(skip = 1)]
    pub title_key: String,
    #[row(skip = 2)]
    pub description_key: String,
    pub giver_key: String,
    pub times_key: String,
}

/// A row of `questcontentsdata.txt`; the objective keys are columns 5..=12.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["questcontentsdata.txt"], columns = 17)]
pub struct QuestContentsRow {
    pub codename: String,
    #[row(skip = 2)]
    pub follow_ups: String,
    pub again: u8,
    pub objective_keys: [String; 8],
    #[row(skip = 1, with = least_level)]
    pub least_level: Option<u8>,
}

fn least_level(raw: &str) -> Option<Option<u8>> {
    match raw.trim() {
        NONE_MARKER => Some(None),
        level => level.parse().ok().map(Some),
    }
}

/// One `questdata.txt` row, reduced to what a journal shows.
#[derive(Debug, Clone, PartialEq)]
pub struct QuestRow {
    pub codename: String,
    /// Column 3, `0..=110` in this data: the seven live ids sit at
    /// 0/5/13/13/6/13/15 for a level-1..15 starting area, which is what makes
    /// "required level" the reading (the column is unnamed in the data).
    pub required_level: u8,
    /// Column 5 (`SN_<codename>`), `None` where the row says `xxx`
    /// (`QEVENT_GUIDE`, id 1 — the one titleless row in the corpus).
    pub title_key: Option<String>,
    /// Column 8: the key of the quest's description, `SN_PAYCON_<codename>` in
    /// 703 of the 706 rows.
    pub description_key: Option<String>,
    /// Column 9: the key of the text that says who gives the quest.
    pub giver_key: Option<String>,
    /// Column 10: the key of the text that says how often it can be done.
    pub times_key: Option<String>,
}

/// One `questcontentsdata.txt` row, reduced likewise.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct QuestContents {
    /// Column 3: the quests that can be taken once this one is done, as code
    /// names with commas between them, none for `xxx`.
    pub follow_ups: Vec<String>,
    /// Whether a character that gives the quest up cannot take it again (column 4).
    pub once: bool,
    /// Columns 5..=12 in file order, `xxx` entries dropped. These are the same
    /// `SN_CON_*` keys the wire sends per objective, which is what lets a
    /// journal cross-check the wire against the table instead of trusting
    /// either alone.
    pub objective_keys: Vec<String>,
    /// The level that a character needs to take the quest (column 14), where the row says it.
    pub least_level: Option<u8>,
}

/// Both tables, joined the two ways a wire-first journal needs them.
#[derive(Debug, Clone, Default)]
pub struct QuestTable {
    pub by_id: HashMap<u32, QuestRow>,
    pub contents: HashMap<String, QuestContents>,
}

impl QuestTable {
    pub fn parse(questdata: &str, questcontentsdata: &str) -> Result<Self, LoadError> {
        let quests = Table::<QuestDataRow>::parse(questdata)?.into_rows();
        let by_id = quests
            .into_iter()
            .filter(|row| present(&row.codename).is_some())
            .map(|row| {
                let quest = QuestRow {
                    codename: row.codename.trim().to_owned(),
                    required_level: row.required_level,
                    title_key: present(&row.title_key),
                    description_key: present(&row.description_key),
                    giver_key: present(&row.giver_key),
                    times_key: present(&row.times_key),
                };
                (row.id, quest)
            })
            .collect();

        let contents = Table::<QuestContentsRow>::parse(questcontentsdata)?.into_rows();
        let contents = contents
            .into_iter()
            .filter_map(|row| {
                let quest = QuestContents {
                    follow_ups: row.follow_ups.split(',').filter_map(present).collect(),
                    once: row.again == 0,
                    objective_keys: row
                        .objective_keys
                        .iter()
                        .filter_map(|k| present(k))
                        .collect(),
                    least_level: row.least_level,
                };
                Some((present(&row.codename)?, quest))
            })
            .collect();

        Ok(QuestTable { by_id, contents })
    }

    /// What `questdata.txt` knows about a wire id — `None` for the ids it does
    /// not carry (220 and 399 among them).
    pub fn quest(&self, id: u32) -> Option<&QuestRow> {
        self.by_id.get(&id)
    }

    pub fn contents(&self, codename: &str) -> Option<&QuestContents> {
        self.contents.get(codename)
    }

    /// Recover the quest codename from a wire objective key
    /// `SN_CON_<codename>[_NN]`.
    ///
    /// The `_NN` suffix cannot be stripped blindly, because a codename may end
    /// in a number itself (`QNO_CH_SMITH_1`). So the rule is a table
    /// membership test, in this order: the whole remainder, then the remainder
    /// without one trailing `_<digits>`. Of the 1383 `SN_CON_*`
    /// rows of `textquest_speech&name.txt`: 261 hit as-is, 937 after the
    /// strip, 185 resolve to no `questcontentsdata.txt` row at all (e.g.
    /// `SN_CON_QCX_KT_ARMOR_1_01`) — those return `None` rather than a guessed
    /// codename, which is why the caller keeps the raw key too.
    pub fn codename_for_objective_key(&self, key: &str) -> Option<&str> {
        let remainder = key.strip_prefix("SN_CON_")?;
        if let Some((codename, _)) = self.contents.get_key_value(remainder) {
            return Some(codename.as_str());
        }
        let (stem, suffix) = remainder.rsplit_once('_')?;
        if !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()) {
            if let Some((codename, _)) = self.contents.get_key_value(stem) {
                return Some(codename.as_str());
            }
        }
        None
    }
}

/// The title-key convention, for the quests `questdata.txt` has no row for:
/// column 5 is literally `SN_<codename>` in **704 of the 706** rows (the two
/// exceptions are `QEVENT_GUIDE`, whose column is `xxx`, and
/// `QNO_RM_MEETROC_6`, which points at `SN_QNO_RM_MEETROC_3`). So this is a
/// convention, not a table lookup — a caller that uses it says so, and
/// both table-less live ids do resolve through it
/// (`SN_QSP_CH_EXINVENTORY_1` → "Inventory Expansion 1 (China)",
/// `SN_QTUTORIAL2_CH_1` → "Basic Movement Tutorial").
pub fn conventional_title_key(codename: &str) -> String {
    format!("SN_{codename}")
}

/// A column that is non-empty and not the `xxx` placeholder.
fn present(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty() && value != NONE_MARKER).then(|| value.to_string())
}

#[cfg(test)]
mod test {
    use super::*;

    /// Real rows, tabs as in the file: three ids the wire sends (3, 6, 57),
    /// the titleless `QEVENT_GUIDE` (id 1) and the comment line.
    const QUESTDATA: &str = "1\t3\tQNO_CH_SMITH_1\t0\t<KOR>\tSN_QNO_CH_SMITH_1\tSN_PAY_QNO_CH_SMITH_1\txxx\tSN_PAYCON_QNO_CH_SMITH_1\tSN_NN_QNO_CH_SMITH_1\tSN_NC_QNO_CH_SMITH_1\t\n\
         1\t6\tQNO_CH_POTION_1\t5\t<KOR>\tSN_QNO_CH_POTION_1\tSN_PAY_QNO_CH_POTION_1\txxx\tSN_PAYCON_QNO_CH_POTION_1\tSN_NN_QNO_CH_POTION_1\tSN_NC_QNO_CH_POTION_1\t\n\
         1\t57\tQNO_CH_GENARAL_1\t13\t<KOR>\tSN_QNO_CH_GENARAL_1\tSN_PAY_QNO_CH_GENARAL_1\txxx\tSN_PAYCON_QNO_CH_GENARAL_1\tSN_NN_QNO_CH_GENARAL_1\tSN_NC_QNO_CH_GENARAL_1\t\n\
         1\t1\tQEVENT_GUIDE\t0\t<KOR>\txxx\txxx\txxx\txxx\txxx\txxx\t\n\
         //DBtoMedia";

    /// Real rows: the three-objective quest, the single-objective one, the two
    /// codenames whose **ids** are missing from `questdata.txt`, one that
    /// leads to two quests, and one that says from which level on it is given.
    const QUESTCONTENTS: &str = "QNO_CH_GENARAL_1\t<KOR>\t0\tQNO_CH_GENARAL_2\t1\tSN_CON_QNO_CH_GENARAL_1_01\tSN_CON_QNO_CH_GENARAL_1_02\tSN_CON_QNO_CH_GENARAL_1_03\txxx\txxx\txxx\txxx\txxx\t0\txxx\txxx\t0\n\
         QNO_CH_SMITH_1\t<KOR>\t0\txxx\t1\tSN_CON_QNO_CH_SMITH_1\txxx\txxx\txxx\txxx\txxx\txxx\txxx\t0\txxx\txxx\t0\n\
         QSP_CH_EXINVENTORY_1\t<KOR>\t0\tQSP_WC_EXINVENTORY_2\t1\tSN_CON_QSP_CH_EXINVENTORY_1\txxx\txxx\txxx\txxx\txxx\txxx\txxx\t0\txxx\txxx\t0\n\
         QTUTORIAL2_CH_1\t<KOR>\t0\tQTUTORIAL2_CH_2\t0\tSN_CON_QTUTORIAL2_CH_1\txxx\txxx\txxx\txxx\txxx\txxx\txxx\t0\txxx\txxx\t0\n\
         QNO_KT_SOLDIER_WE2_1\t<KOR>\t3\tQNO_KT_SOLDIER_WE2_2, QNO_KT_SOLDIER_WIFE_1\t1\tSN_CON_QNO_KT_SOLDIER_WE2_1\txxx\txxx\txxx\txxx\txxx\txxx\txxx\t0\txxx\txxx\t0\n\
         QNO_EU_EASTEU_11\t<KOR>\t1\tQNO_EU_EASTEU_11_1\t1\tSN_CON_QNO_EU_EASTEU_11\txxx\txxx\txxx\txxx\txxx\txxx\txxx\t0\t5\txxx\t0";

    fn table() -> QuestTable {
        QuestTable::parse(QUESTDATA, QUESTCONTENTS).unwrap()
    }

    #[test]
    fn questdata_rows_carry_codename_level_and_text_keys() {
        let table = table();
        assert_eq!(table.by_id.len(), 4, "the comment line is not a row");
        let smith = table.quest(3).expect("id 3 is in the table");
        assert_eq!(smith.codename, "QNO_CH_SMITH_1");
        assert_eq!(smith.required_level, 0);
        assert_eq!(smith.title_key.as_deref(), Some("SN_QNO_CH_SMITH_1"));
        assert_eq!(
            smith.description_key.as_deref(),
            Some("SN_PAYCON_QNO_CH_SMITH_1")
        );
        assert_eq!(smith.giver_key.as_deref(), Some("SN_NN_QNO_CH_SMITH_1"));
        assert_eq!(smith.times_key.as_deref(), Some("SN_NC_QNO_CH_SMITH_1"));
        assert_eq!(table.quest(57).map(|r| r.required_level), Some(13));
        // the one row whose text columns are the `xxx` placeholder
        let guide = table.quest(1).expect("id 1");
        let keys = [
            &guide.title_key,
            &guide.description_key,
            &guide.giver_key,
            &guide.times_key,
        ];
        assert_eq!(keys, [&None; 4]);
        // and the ids the server really sends that this table does not have
        assert!(table.quest(220).is_none());
        assert!(table.quest(399).is_none());
    }

    #[test]
    fn questcontents_rows_carry_the_objective_keys_and_the_chain() {
        let table = table();
        let genaral = table.contents("QNO_CH_GENARAL_1").expect("row");
        assert_eq!(
            genaral.objective_keys,
            [
                "SN_CON_QNO_CH_GENARAL_1_01",
                "SN_CON_QNO_CH_GENARAL_1_02",
                "SN_CON_QNO_CH_GENARAL_1_03"
            ]
        );
        assert_eq!(genaral.follow_ups, ["QNO_CH_GENARAL_2"]);
        let tutorial = table.contents("QTUTORIAL2_CH_1").expect("row");
        assert_eq!([genaral.once, tutorial.once], [false, true]);
        let hunt = table.contents("QNO_EU_EASTEU_11").expect("row");
        assert_eq!([genaral.least_level, hunt.least_level], [None, Some(5)]);
        let soldier = table.contents("QNO_KT_SOLDIER_WE2_1").expect("row");
        assert_eq!(
            soldier.follow_ups,
            ["QNO_KT_SOLDIER_WE2_2", "QNO_KT_SOLDIER_WIFE_1"]
        );
        let smith = table.contents("QNO_CH_SMITH_1").expect("row");
        // `xxx` in the follow-up column is "no follow-up", not a quest name
        assert!(smith.follow_ups.is_empty());
        assert_eq!(
            smith.objective_keys.len(),
            1,
            "the seven trailing xxx columns are not objectives"
        );
    }

    /// The wire's objective key is the only id→codename route for the two live
    /// quests `questdata.txt` omits, so the recovery rule is load-bearing.
    #[test]
    fn a_codename_is_recovered_from_the_wire_objective_key() {
        let table = table();
        // remainder hits a row as-is (a codename that ends in a number)
        assert_eq!(
            table.codename_for_objective_key("SN_CON_QNO_CH_SMITH_1"),
            Some("QNO_CH_SMITH_1")
        );
        // remainder only hits after one trailing `_NN` is dropped
        assert_eq!(
            table.codename_for_objective_key("SN_CON_QNO_CH_GENARAL_1_02"),
            Some("QNO_CH_GENARAL_1")
        );
        // the two ids without a questdata row still resolve this way
        assert_eq!(
            table.codename_for_objective_key("SN_CON_QSP_CH_EXINVENTORY_1"),
            Some("QSP_CH_EXINVENTORY_1")
        );
        assert_eq!(
            table.codename_for_objective_key("SN_CON_QTUTORIAL2_CH_1"),
            Some("QTUTORIAL2_CH_1")
        );
        // no row, no guess (185 of the 1383 SN_CON_* keys are in this class)
        assert_eq!(
            table.codename_for_objective_key("SN_CON_QCX_KT_ARMOR_1_01"),
            None
        );
        // and a key that is not an objective key at all
        assert_eq!(table.codename_for_objective_key("SN_QNO_CH_SMITH_1"), None);
    }

    #[test]
    fn the_title_key_convention_matches_the_table_column() {
        let table = table();
        for id in [3, 6, 57] {
            let row = table.quest(id).expect("row");
            assert_eq!(
                row.title_key.as_deref(),
                Some(conventional_title_key(&row.codename).as_str()),
                "column 5 is SN_<codename> in 704 of 706 rows"
            );
        }
    }
}
