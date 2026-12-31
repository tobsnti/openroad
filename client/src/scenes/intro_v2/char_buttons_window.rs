//! The button row of the character selection as a window of the window
//! service. The player's `pscharacterselect.txt` has every button of it in
//! section `Select` at `0,0` (its program places them); our
//! `or_charselect.txt` places them in a section of its own, one slot per
//! place, and `bind` shows the buttons of the current row.

use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use sro_ui::bind::{Bind, LayoutRef, WindowSpec};
use sro_ui::command::{UiCtl, WindowId};
use sro_ui::windows::WindowRoot;

use super::character_select::{
    on_back_activate, on_create_activate, on_delete_activate, on_restore_activate,
    on_selection_cancel_activate, on_start_activate, CharSelectControls, StartButton,
};
use super::chrome::hang_on_lower_bar;
use super::fade;

/// The buttons of section `Select`, by their NAME.
const CREATE: &str = "GDR_BTN_CREATE";
const BACK: &str = "GDR_BTN_BACK";
const START: &str = "GDR_BTN_START";
const DELETE: &str = "GDR_BTN_DELETE";
const RESTORE: &str = "GDR_BTN_RESTORE";
const CANCEL: &str = "GDR_BTN_CANCEL";

pub struct CharButtonsWindow;

/// Which row the selection shows.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharButtons {
    /// No character selected: Create and Cancel (back to the login).
    #[default]
    List,
    /// Start, Delete and Cancel (deselect).
    Selected,
    /// A character awaiting deletion: Restore and Cancel (#202).
    Deleting,
}

impl WindowSpec for CharButtonsWindow {
    const ID: WindowId = WindowId("char_buttons");
    const LAYOUT: LayoutRef = LayoutRef::ClassSection {
        class: "CPSCharacterSelect",
        section: "Buttons",
    };
    const PLACES: Option<&'static str> = Some("or_charselect.txt");
    type Zustand = CharButtons;

    fn bind(z: &CharButtons, b: &mut Bind) {
        let row = *z;
        b.visible(CREATE, row == CharButtons::List);
        b.visible(BACK, row == CharButtons::List);
        b.visible(START, row == CharButtons::Selected);
        b.visible(DELETE, row == CharButtons::Selected);
        b.visible(RESTORE, row == CharButtons::Deleting);
        b.visible(CANCEL, row != CharButtons::List);
    }
}

/// The row goes onto the intro's camera and its lower bar, fades in like the
/// screen it stands on, and each button gets its action.
pub fn wire_char_buttons(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    controls: Query<(Entity, &UiCtl)>,
    cameras: Query<Entity, With<Camera2d>>,
    mut nodes: Query<&mut Node>,
    mut commands: Commands,
) {
    if !matches!(roots.get(add.entity), Ok(WindowRoot(id)) if *id == CharButtonsWindow::ID) {
        return;
    }
    if let Ok(mut node) = nodes.get_mut(add.entity) {
        hang_on_lower_bar(&mut node);
    }
    let mut root = commands.entity(add.entity);
    root.insert((CharSelectControls, Visibility::Hidden));
    if let Some(camera) = cameras.iter().next() {
        root.insert(UiTargetCamera(camera));
    }
    for (entity, ctl) in &controls {
        if ctl.0.window != CharButtonsWindow::ID {
            continue;
        }
        let mut button = commands.entity(entity);
        match ctl.0.key.0.as_str() {
            CREATE => button.observe(on_create_activate),
            BACK => button.observe(on_back_activate),
            START => button.insert(StartButton).observe(on_start_activate),
            DELETE => button.observe(on_delete_activate),
            RESTORE => button.observe(on_restore_activate),
            CANCEL => button.observe(on_selection_cancel_activate),
            _ => continue,
        };
    }
    commands.run_system_cached(fade::show_screen::<CharSelectControls>);
}

#[cfg(test)]
mod tests {
    use sro_layout::places::is_placement;
    use sro_ui::bind::{Op, Target};

    use super::super::char_info_window::tests::{our_section, placed_in_the_players_file};
    use super::*;

    const ALL: [&str; 6] = [CREATE, BACK, START, DELETE, RESTORE, CANCEL];

    fn shown(row: CharButtons) -> Vec<&'static str> {
        let mut b = Bind::default();
        CharButtonsWindow::bind(&row, &mut b);
        ALL.into_iter()
            .filter(|name| {
                b.ops().iter().any(|(t, op)| {
                    matches!(t, Target::Ctl(k) if k.0 == *name) && *op == Op::Visible(true)
                })
            })
            .collect()
    }

    /// Our layout file builds without the player's data: it only places the
    /// buttons, three slots from the left, measured at capture-orig.
    #[test]
    fn our_button_layout_only_places() {
        let section = our_section("Buttons");
        assert_eq!(section.rect, [87, 27, 300, 42]);
        assert!(section.structs.iter().all(is_placement));
        let mut names: Vec<&str> = section.structs.iter().map(|e| e.name.as_str()).collect();
        names.sort_unstable();
        let mut all = ALL.to_vec();
        all.sort_unstable();
        assert_eq!(names, all);
    }

    /// Every placement names a button of the player's `pscharacterselect.txt`.
    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p client char_buttons -- --ignored`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn our_button_placements_are_in_the_players_pscharacterselect() {
        let window = placed_in_the_players_file("Buttons");
        for name in ALL {
            assert!(window.root.iter().any(|n| n.name == name), "{name}");
        }
    }

    /// Each row shows its buttons and hides the others, as before.
    #[test]
    fn each_row_shows_its_buttons() {
        assert_eq!(shown(CharButtons::List), [CREATE, BACK]);
        assert_eq!(shown(CharButtons::Selected), [START, DELETE, CANCEL]);
        assert_eq!(shown(CharButtons::Deleting), [RESTORE, CANCEL]);
    }
}
