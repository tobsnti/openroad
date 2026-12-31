//! The loading screen of the character selection while the world join is in flight,
//! as a window of the window service. The player's `pscharacterselect.txt`
//! has the loading screen in section `Select` with its own rects on the
//! original's 1600x1200 screen; our `or_charselect.txt` names those controls
//! in a section of its own and takes them as they are.

use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use sro_ui::bind::{Bind, LayoutRef, WindowPlace, WindowSpec};
use sro_ui::command::WindowId;
use sro_ui::windows::WindowRoot;

use crate::plugins::hud::layer;

/// The full-screen art of section `Select`.
const ART: &str = "GDR_LOADING_EUROPE";
/// What the join shows on it. Not the art of the data: its name,
/// `loading_charactercustom_europe.ddj`, says it belongs to the character
/// creation; the join keeps the art it had before [U the original's].
const JOIN_ART: &str = "interface\\loading\\loading_default.ddj";

pub struct CharLoadingWindow;

/// The loading screen has no state of its own.
#[derive(Resource, Default)]
pub struct CharLoading;

impl WindowSpec for CharLoadingWindow {
    const ID: WindowId = WindowId("char_loading");
    const LAYOUT: LayoutRef = LayoutRef::ClassSection {
        class: "CPSCharacterSelect",
        section: "Loading",
    };
    const PLACES: Option<&'static str> = Some("or_charselect.txt");
    const PLACE: WindowPlace = WindowPlace::Contain;
    type Zustand = CharLoading;

    fn bind(_: &CharLoading, b: &mut Bind) {
        b.image(ART, Some(JOIN_ART));
    }
}

/// The loading screen goes onto the intro's camera, above everything else.
pub fn wire_char_loading(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    cameras: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    if !matches!(roots.get(add.entity), Ok(WindowRoot(id)) if *id == CharLoadingWindow::ID) {
        return;
    }
    let mut root = commands.entity(add.entity);
    root.insert(layer::LOADING);
    if let Some(camera) = cameras.iter().next() {
        root.insert(UiTargetCamera(camera));
    }
}

#[cfg(test)]
mod tests {
    use sro_layout::places::is_placement;

    use super::super::char_info_window::tests::{our_section, placed_in_the_players_file};
    use super::*;

    /// The first lies on top, the full-screen art under all.
    const NAMES: [&str; 3] = ["GDR_LOADING_STA", "GDR_LOADINGFRAME", ART];

    /// Our layout file builds without the player's data: the original's
    /// screen, and blocks that take its controls as they are.
    #[test]
    fn our_loading_layout_takes_the_originals_controls() {
        let section = our_section("Loading");
        assert_eq!(section.rect, [0, 0, 1600, 1200]);
        assert!(section.structs.iter().all(is_placement));
        assert!(section.structs.iter().all(|e| e.entries.is_empty()));
        let names: Vec<&str> = section.structs.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, NAMES);
    }

    /// The controls stand where the player's `pscharacterselect.txt` puts them.
    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p client char_loading -- --ignored`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn our_loading_controls_keep_the_players_rects() {
        let window = placed_in_the_players_file("Loading");
        let at = |name: &str| window.root.iter().find(|n| n.name == name).unwrap().rect;
        assert_eq!((at(ART).w, at(ART).h), (1600, 1200));
        assert_ne!((at("GDR_LOADINGFRAME").x, at("GDR_LOADINGFRAME").y), (0, 0));
        assert_ne!((at("GDR_LOADING_STA").x, at("GDR_LOADING_STA").y), (0, 0));
    }
}
