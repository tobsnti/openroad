//! Display-name string table (`textdataname.txt` master -> `textdata_object` /
//! `textdata_equip&skill` shards): maps `SN_*` keys referenced by other
//! textdata tables (e.g. itemdata's NameStrID column) to localized strings,
//! read as [`TextRow`]s.

use std::collections::HashMap;

use crate::text::TextRow;
use crate::{LoadError, Table};

#[derive(Debug, Clone, Default)]
pub struct TextdataNames(pub HashMap<String, String>);

impl TextdataNames {
    /// The live rows of one shard, key to English text. Key `0` names nothing.
    pub fn parse(content: &str) -> Result<Self, LoadError> {
        let rows = Table::<TextRow>::parse(content)?;
        let entries = rows.rows().iter().filter_map(TextRow::entry);
        Ok(Self(
            entries
                .filter(|(key, _)| *key != "0")
                .map(|(key, text)| (key.to_owned(), text.to_owned()))
                .collect(),
        ))
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn parses_english_column() {
        let content =
            "1\tSN_MOB_THIEF_NPC\t\t\t\t\t\t\t\tThief\n1\tSN_ITEM_ETC_GOLD\t\t\t\t\t\t\t\tGold\n";
        let names = TextdataNames::parse(content).unwrap();
        assert_eq!(names.get("SN_MOB_THIEF_NPC"), Some("Thief"));
        assert_eq!(names.get("SN_ITEM_ETC_GOLD"), Some("Gold"));
        assert_eq!(names.get("SN_MISSING"), None);
    }

    #[test]
    fn skips_disabled_empty_and_continuation_rows() {
        // The last line is how `textdata_object.txt:9888` continues a
        // description: its text in column 0.
        let content = "0\tSN_DISABLED\t\t\t\t\t\t\t\tNope\n\
                       1\tSN_EMPTY\t\t\t\t\t\t\t\t\n\
                       Worn by nobles.\t0\t\t\t\t\t\t\t\t\n";
        let names = TextdataNames::parse(content).unwrap();
        assert!(names.0.is_empty());
    }

    #[test]
    fn a_byte_order_mark_inside_the_file_keeps_the_row() {
        // `textdata_object.txt:2852`
        let content = "\u{feff}1\tSN_ITEM_QNO_N_EU_025_01\t\t\t\t\t\t\t\tMonster Hearts\r\n";
        let names = TextdataNames::parse(content).unwrap();
        assert_eq!(names.get("SN_ITEM_QNO_N_EU_025_01"), Some("Monster Hearts"));
    }
}
