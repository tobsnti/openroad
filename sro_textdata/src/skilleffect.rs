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
    /// How tall it is: a man is 2. Blank in the lines of a comment.
    pub size: Option<f32>,
    /// What holds it and its ride together: `RT_FIXED`, `RT_DUMMY`, or `none` for a saddle
    /// and for who has no ride.
    pub ride_type: String,
    /// The model that it rides on, a `.bsr` inside Data.pk2, or `none`.
    pub ride: String,
    /// The model that takes the place of its body when it dies on its feet, a `.bsr` inside
    /// Data.pk2, or `none`.
    pub death_model: String,
    /// Where a hit on it shows: beside its middle, above its feet, and, with a minus,
    /// from its middle towards who strikes. `0,13,-2`.
    #[row(skip = 2)]
    pub hit_position: String,
    /// What it gives off when it is hit, such as blood: an `.efp` in `hiteffect` by its
    /// bare name, or `none`.
    pub hit_effect: String,
    /// What it brings with it for whoever sees it, as numbers that add up: 1 a storm, 2 the
    /// music of its fight, whose file follows (`2,roc_battle.ogg`), and 4 that it is drawn in
    /// full detail however far away it is.
    #[row(skip = 1)]
    pub presence: String,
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
            size: None,
            ride_type: String::new(),
            ride: String::new(),
            death_model: String::new(),
            hit_position: String::new(),
            hit_effect: String::new(),
            presence: String::new(),
        };
        let wolves = ["COS_P_WOLF_009", "COS_P_WOLF_010", "COS_P_WOLF_011"];
        assert_eq!(row("COS_P_WOLF_009~011").codenames(), wolves);
        assert_eq!(row("MOB_CH_TIGER").codenames(), ["MOB_CH_TIGER"]);
    }
}
