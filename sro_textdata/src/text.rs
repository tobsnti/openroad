//! The string tables: a key in column 1 and the text per language in the
//! columns after it; the English text of the v1.188 data is column 9. One row
//! type for all of them, so every table reads its text from the same column.

use crate::Row;

/// A row of a string table. `columns = 18`: the widest row
/// (`textuisystem.txt:2791`); the others hold nothing after column 9.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(
    files = [
        "textuisystem.txt",
        "texthelp.txt",
        "textquest_speech&name.txt",
        "textquest_otherstring.txt",
        "textquest_queststring.txt",
        "textzonename.txt",
        "textdata_object.txt",
        "textdata_equip&skill.txt",
    ],
    columns = 18
)]
pub struct TextRow {
    /// Column 0 is `1` for a row in service. Not the table's service flag:
    /// `textdata_object.txt:9888` and 14 more lines continue a description
    /// that holds line breaks, and their column 0 is that text.
    #[row(with = in_service)]
    pub live: bool,
    pub key: String,
    #[row(skip = 7)]
    pub english: String,
}

impl TextRow {
    /// The key and its English text, both trimmed, for a live row that has
    /// both. Quotes around the text are the table's; those inside it stay
    /// doubled [F OpenVSRO, e404152d5].
    pub fn entry(&self) -> Option<(&str, &str)> {
        let (key, text) = (self.key.trim(), self.english.trim());
        let text = text
            .strip_prefix('"')
            .map_or(text, |quoted| quoted.strip_suffix('"').unwrap_or(quoted));
        (self.live && !key.is_empty() && !text.is_empty()).then_some((key, text))
    }
}

fn in_service(raw: &str) -> Option<bool> {
    Some(raw.trim_start_matches('\u{feff}').trim() == "1")
}
