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
    /// With its line breaks: the tables write them as the two characters `\`
    /// `n` (once as `\r\n`), and a `\` before anything else is part of the
    /// text, like the paths in `<img src=…>`.
    #[row(skip = 7, with = line_breaks)]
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

fn line_breaks(raw: &str) -> Option<String> {
    Some(raw.replace("\\r\\n", "\n").replace("\\n", "\n"))
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::Table;

    fn text_of(row: &str) -> String {
        let rows = Table::<TextRow>::parse(row).unwrap();
        rows.rows()[0].entry().unwrap().1.to_owned()
    }

    /// The first row is verbatim from `textuisystem.txt`, the second is
    /// shortened from `UIIS_STT_MSG_ERROR_INSTALL_CAPACITY_INSUFFICIENCY`.
    #[test]
    fn a_line_break_of_the_table_is_one_in_the_text() {
        let row = "1\tUIIS_MSG_UNPACK_ZIP\t\t\t\t\t\t\t\tCannot unzip Silkroad Online. \\nZip file is damaged.\r\n";
        assert_eq!(
            text_of(row),
            "Cannot unzip Silkroad Online. \nZip file is damaged."
        );
        let row = "1\tUIIS_X\t\t\t\t\t\t\t\tCannot unzip.\\r\\nInsufficient space.\r\n";
        assert_eq!(text_of(row), "Cannot unzip.\nInsufficient space.");
    }

    #[test]
    fn a_backslash_before_anything_else_stays() {
        let row =
            "1\tUIO_X\t\t\t\t\t\t\t\t<img src=interface\\outer\\serverchange_window2.ddj>\r\n";
        assert_eq!(
            text_of(row),
            "<img src=interface\\outer\\serverchange_window2.ddj>"
        );
    }
}
