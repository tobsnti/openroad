//! The rows of `skilleffect.txt`'s three sections. `characterInfo` has one row per
//! character. `skillaniset2` (one row per skill: its animation slots and effects)
//! and `skilleffectset` (the `.efp` emissions of a skill) carry their cells as
//! written, a missing one empty: the client's `skilleffect` module reads them by
//! column, and the file brackets live rows with `/* .. */` label lines
//! (`skilleffect.txt:792-899`), which read as rows without a skill.

use crate::Row;

#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["skilleffect.txt"], columns = 16, section = "characterInfo")]
pub struct CharacterInfoRow {
    /// The codename of a character, or of several: `COS_P_WOLF_001~039`.
    pub codename: String,
    /// The object of its rows in `effectsound.txt`, which characters can share.
    pub sound_class: String,
}

impl CharacterInfoRow {
    /// The characters that the row is of.
    pub fn codenames(&self) -> Vec<String> {
        let several = || {
            let (first, last) = self.codename.split_once('~')?;
            let name = first.trim_end_matches(|c: char| c.is_ascii_digit());
            let digits = &first[name.len()..];
            let (from, to) = (digits.parse::<u32>().ok()?, last.parse::<u32>().ok()?);
            let width = digits.len();
            Some((from..=to).map(|n| format!("{name}{n:0width$}")).collect())
        };
        several().unwrap_or_else(|| vec![self.codename.clone()])
    }
}

#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["skilleffect.txt"], columns = 27, section = "skillaniset2")]
pub struct SkillAniSetRow {
    pub cells: [Option<String>; 27],
}

#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["skilleffect.txt"], columns = 28, section = "skilleffectset")]
pub struct SkillEffectSetRow {
    pub cells: [Option<String>; 28],
}

impl SkillAniSetRow {
    pub fn cells(&self) -> [&str; 27] {
        self.cells.each_ref().map(trimmed)
    }
}

impl SkillEffectSetRow {
    pub fn cells(&self) -> [&str; 28] {
        self.cells.each_ref().map(trimmed)
    }
}

fn trimmed(cell: &Option<String>) -> &str {
    cell.as_deref().map_or("", str::trim)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_can_be_of_several_characters() {
        let row = |codename: &str| CharacterInfoRow {
            codename: codename.to_string(),
            sound_class: String::new(),
        };
        let wolves = ["COS_P_WOLF_009", "COS_P_WOLF_010", "COS_P_WOLF_011"];
        assert_eq!(row("COS_P_WOLF_009~011").codenames(), wolves);
        assert_eq!(row("MOB_CH_TIGER").codenames(), ["MOB_CH_TIGER"]);
    }
}
