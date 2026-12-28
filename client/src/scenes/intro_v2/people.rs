//! The two peoples of the character creation. Each has its own file,
//! `pscharactercreatechina.txt` and `pscharactercreate_europe.txt`, with the
//! same sections but its own art and sizes. A window of the creation whose
//! data differs between them is one spec, generic over the people; the
//! screen opens the one of the people picked on the region board.

use sro_ui::command::WindowId;

use super::character_create::Race;

pub trait People: Send + Sync + 'static {
    /// The people's row of `class_layouts.tsv`.
    const CLASS: &'static str;
    /// Its description box ([`super::char_explain_window`]).
    const EXPLAIN: WindowId;
}

pub struct China;
pub struct Europe;

impl People for China {
    const CLASS: &'static str = "CPSCharacterCreateChina";
    const EXPLAIN: WindowId = WindowId("char_create_explain_china");
}

impl People for Europe {
    const CLASS: &'static str = "CPSCharacterCreateEurope";
    const EXPLAIN: WindowId = WindowId("char_create_explain_europe");
}

/// The description box of the people picked as `race`.
pub fn explain_of(race: Race) -> WindowId {
    match race {
        Race::Chinese => China::EXPLAIN,
        Race::European => Europe::EXPLAIN,
    }
}
