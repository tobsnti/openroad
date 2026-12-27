//! UI string table (`textuisystem.txt`): maps `UIIT_*` (and `UIC_*`/`UIO_*`…)
//! keys referenced by resinfo layouts and other textdata tables to their
//! localized display strings, read as [`TextRow`]s.

use std::collections::HashMap;

use crate::text::TextRow;
use crate::{LoadError, Table};

#[derive(Debug, Clone, Default)]
pub struct UiSystemText(pub HashMap<String, String>);

impl UiSystemText {
    /// The live rows of decoded file content, key to English text.
    pub fn parse(content: &str) -> Result<Self, LoadError> {
        let rows = Table::<TextRow>::parse(content)?;
        let entries = rows.rows().iter().filter_map(TextRow::entry);
        Ok(Self(
            entries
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
    fn parses_ui_strings() {
        let content = "1\tUIIT_STT_INVENTORY\t\t\t\t\t\t\t\tInventory\r\n\
                       1\tUIIT_STT_WORLDMAP\t\t\t\t\t\t\t\tWorld map\t\t\r\n\
                       0\tUIIT_STT_DISABLED\t\t\t\t\t\t\t\tNope\r\n";
        let strings = UiSystemText::parse(content).unwrap();
        assert_eq!(strings.get("UIIT_STT_INVENTORY"), Some("Inventory"));
        assert_eq!(strings.get("UIIT_STT_WORLDMAP"), Some("World map"));
        assert_eq!(strings.get("UIIT_STT_DISABLED"), None);
        assert_eq!(strings.0.len(), 2);
    }

    /// Verbatim row.
    #[test]
    fn the_quotes_around_a_text_are_not_shown() {
        let row = "1\tUIIT_MSG_GUILD_CONNECT_NOTICE\t\t\t\t\t\t\t\t\"Guild post \"\"%s\"\"\"\r\n";
        let strings = UiSystemText::parse(row).unwrap();
        assert_eq!(
            strings.get("UIIT_MSG_GUILD_CONNECT_NOTICE"),
            Some("Guild post \"\"%s\"\"")
        );
    }

    #[test]
    fn a_row_without_the_english_column_is_an_error() {
        assert!(UiSystemText::parse("1\tUIIT_STT_SHORT\t\t\t\t\t\t\tShort\r\n").is_err());
    }
}
