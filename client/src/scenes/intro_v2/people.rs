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
    /// Its title and backdrop, and its Confirm and Cancel buttons
    /// ([`super::char_create_screen_window`]).
    const SCREEN: WindowId;
    const BUTTONS: WindowId;
}

pub struct China;
pub struct Europe;

impl People for China {
    const CLASS: &'static str = "CPSCharacterCreateChina";
    const EXPLAIN: WindowId = WindowId("char_create_explain_china");
    const SCREEN: WindowId = WindowId("char_create_screen_china");
    const BUTTONS: WindowId = WindowId("char_create_buttons_china");
}

impl People for Europe {
    const CLASS: &'static str = "CPSCharacterCreateEurope";
    const EXPLAIN: WindowId = WindowId("char_create_explain_europe");
    const SCREEN: WindowId = WindowId("char_create_screen_europe");
    const BUTTONS: WindowId = WindowId("char_create_buttons_europe");
}

/// The windows of the people picked as `race`, in the order they are opened.
pub fn windows_of(race: Race) -> [WindowId; 3] {
    match race {
        Race::Chinese => [China::SCREEN, China::BUTTONS, China::EXPLAIN],
        Race::European => [Europe::SCREEN, Europe::BUTTONS, Europe::EXPLAIN],
    }
}

/// The windows of both peoples, to close them all.
pub fn all_windows() -> [WindowId; 6] {
    let [a, b, c] = windows_of(Race::Chinese);
    let [d, e, f] = windows_of(Race::European);
    [a, b, c, d, e, f]
}
