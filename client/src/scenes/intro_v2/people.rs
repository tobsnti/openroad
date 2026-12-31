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
    /// Our layout file that places it: the two stand at different places.
    const EXPLAIN_PLACES: &'static str;
    /// Its title and backdrop, and its Confirm and Cancel buttons
    /// ([`super::char_create_screen_window`]).
    const SCREEN: WindowId;
    const BUTTONS: WindowId;
    /// Its customize panel ([`super::char_custom_window`]).
    const CUSTOM: WindowId;
}

pub struct China;
pub struct Europe;

impl People for China {
    const CLASS: &'static str = "CPSCharacterCreateChina";
    const EXPLAIN: WindowId = WindowId("char_create_explain_china");
    const EXPLAIN_PLACES: &'static str = "or_charcreate_china.txt";
    const SCREEN: WindowId = WindowId("char_create_screen_china");
    const BUTTONS: WindowId = WindowId("char_create_buttons_china");
    const CUSTOM: WindowId = WindowId("char_create_custom_china");
}

impl People for Europe {
    const CLASS: &'static str = "CPSCharacterCreateEurope";
    const EXPLAIN: WindowId = WindowId("char_create_explain_europe");
    const EXPLAIN_PLACES: &'static str = "or_charcreate.txt";
    const SCREEN: WindowId = WindowId("char_create_screen_europe");
    const BUTTONS: WindowId = WindowId("char_create_buttons_europe");
    const CUSTOM: WindowId = WindowId("char_create_custom_europe");
}

/// The windows of a people.
fn windows<P: People>() -> [WindowId; 4] {
    [P::SCREEN, P::BUTTONS, P::CUSTOM, P::EXPLAIN]
}

/// The windows of the people picked as `race`.
pub fn windows_of(race: Race) -> [WindowId; 4] {
    match race {
        Race::Chinese => windows::<China>(),
        Race::European => windows::<Europe>(),
    }
}

/// The windows of both peoples, to close them all.
pub fn all_windows() -> impl Iterator<Item = WindowId> {
    windows::<China>().into_iter().chain(windows::<Europe>())
}
