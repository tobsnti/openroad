//! `hwanleveldata.txt`: the title of a character by the level of its berserk.

use crate::Row;

/// The title of one level. The row of level 0 names no text there is.
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["hwanleveldata.txt"], columns = 3)]
pub struct BerserkTitle {
    #[row(key)]
    pub level: u8,
    /// Its keys in `textuisystem.txt`: of a Chinese, and of a European.
    pub texts: [String; 2],
}
