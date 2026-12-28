//! What stands over the screen when the player comes into another part of the
//! world. `regioncode.txt` says which part a region is in, `textzonename.txt` has
//! three lines for each part [F OpenVSRO, e404152d5].

use std::collections::HashMap;

use crate::text::TextRow;
use crate::{LoadError, Row, Table};

/// Stands where a table has nothing to say.
const NOTHING: &str = "xxx";

/// The ids of dungeons are negative.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["regioncode.txt"], columns = 4, service)]
pub struct RegionCodeRow {
    pub region: i32,
    pub part: String,
}

#[derive(Debug, Clone, Default)]
pub struct RegionTitles {
    parts: HashMap<u16, String>,
    lines: HashMap<String, [String; 3]>,
}

impl RegionTitles {
    pub fn parse(regions: &str, texts: &str) -> Result<Self, LoadError> {
        let texts = Table::<TextRow>::parse(texts)?;
        let texts: HashMap<_, _> = texts.rows().iter().filter_map(TextRow::entry).collect();
        let parts: HashMap<_, _> = Table::<RegionCodeRow>::parse(regions)?
            .into_rows()
            .into_iter()
            .filter(|row| row.part != NOTHING)
            .map(|row| (row.region as u16, row.part))
            .collect();
        let lines = parts.values().map(|part| {
            let line = |number: u8| {
                let text = texts.get(format!("{part}_0{number}").as_str());
                let text = text.filter(|text| **text != NOTHING);
                text.copied().unwrap_or_default().to_owned()
            };
            (part.clone(), [1, 2, 3].map(line))
        });
        let lines = lines.collect();
        Ok(RegionTitles { parts, lines })
    }

    /// The key of the part of the world a region is in, and the lines about it:
    /// its name, a sentence, and the levels of its monsters. A line that says
    /// nothing is empty.
    pub fn of(&self, region: u16) -> Option<(&str, &[String; 3])> {
        let part = self.parts.get(&region)?;
        Some((part, self.lines.get(part)?))
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_region_has_the_lines_of_its_part() {
        let regions = "//Service\tRegion ID\tCode Name\t\r\n\
            1\t25000\tRN_CH_JANGAN\t\r\n\
            1\t24999\tRN_CH_JANGAN\t\r\n\
            1\t-32758\tRN_SD_TEMPLE01\t\r\n\
            1\t23964\txxx\txxx\r\n\
            0\t23965\tRN_CH_JANGAN\t\r\n";
        let text = |key: &str, text: &str| format!("1\t{key}\t\t\t\t\t\t\t\t{text}\r\n");
        let texts = [
            text("RN_CH_JANGAN_01", "Jangan"),
            text("RN_CH_JANGAN_02", "Capital of China"),
            text("RN_CH_JANGAN_03", "xxx"),
            text("RN_SD_TEMPLE01_01", "Temple"),
        ];
        let titles = RegionTitles::parse(regions, &texts.concat()).unwrap();

        let (part, lines) = titles.of(25000).unwrap();
        assert_eq!(part, "RN_CH_JANGAN");
        assert_eq!(*lines, ["Jangan", "Capital of China", ""]);
        assert_eq!(titles.of(24999), Some((part, lines)));
        assert_eq!(titles.of(-32758i32 as u16).unwrap().1[0], "Temple");
        assert_eq!(titles.of(23964), None, "no part");
        assert_eq!(titles.of(23965), None, "not in service");
    }
}
