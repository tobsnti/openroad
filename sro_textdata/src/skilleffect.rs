//! The rows of `skilleffect.txt`'s two skill sections: `skillaniset2` (one row
//! per skill: its animation slots and effects) and `skilleffectset` (the
//! `.efp` emissions of a skill). Both carry their cells as written, a missing
//! one empty: the client's `skilleffect` module reads them by column, and
//! the file brackets live rows with `/* .. */` label lines
//! (`skilleffect.txt:792-899`), which read as rows without a skill.

use crate::Row;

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
