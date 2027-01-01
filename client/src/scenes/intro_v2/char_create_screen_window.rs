//! The frame of the character creation, as two windows of the window service
//! per people ([`People`]), from the screen's section `CreateChina` or
//! `CreateEurope` of the player's `pscharactercreate*.txt`:
//! - the screen: the title `GDR_STA_TITLE` and the backdrop
//!   `GDR_STA_BACKIMAGE` (China's is calligraphy, Europe's file names none),
//!   at their places on the original's 1600x1200 screen, scaled until all of it
//!   fits. The original leaves them at those pixels [F OpenVSRO, e404152d5],
//!   where the title lies on the edge of the upper bar on a screen of 1440x900;
//! - the buttons Confirm and Cancel, which the original places by program, in
//!   the lower bar at the right edge of the screen.

use std::marker::PhantomData;

use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::Activate;
use sro_ui::bind::{Bind, LayoutRef, WindowPlace, WindowSpec};
use sro_ui::command::{UiCtl, WindowId};
use sro_ui::windows::WindowRoot;

use crate::plugins::ui_v2::style::ButtonSound;

use super::assets::IntroV2Assets;
use super::character_create::on_create_activate;
use super::chrome::LOWER_BAR;
use super::people::{China, Europe, People};
use super::IntroV2State;

/// The buttons of the screen's section, by their NAME.
const OK: &str = "GDR_BTN_OK";
const BACK: &str = "GDR_BTN_BACK";

pub struct CharCreateScreenWindow<P>(PhantomData<P>);
pub struct CharCreateButtonsWindow<P>(PhantomData<P>);

/// Neither window has a state of its own.
#[derive(Resource, Default)]
pub struct CharCreateScreen;

impl<P: People> WindowSpec for CharCreateScreenWindow<P> {
    const ID: WindowId = P::SCREEN;
    const LAYOUT: LayoutRef = LayoutRef::ClassSection {
        class: P::CLASS,
        section: "Screen",
    };
    const PLACES: Option<&'static str> = Some("or_charcreate.txt");
    const PLACE: WindowPlace = WindowPlace::Contain;
    type Zustand = CharCreateScreen;

    fn bind(_: &CharCreateScreen, _: &mut Bind) {}
}

impl<P: People> WindowSpec for CharCreateButtonsWindow<P> {
    const ID: WindowId = P::BUTTONS;
    const LAYOUT: LayoutRef = LayoutRef::ClassSection {
        class: P::CLASS,
        section: "Buttons",
    };
    const PLACES: Option<&'static str> = Some("or_charcreate.txt");
    const PLACE: WindowPlace = WindowPlace::ScreenPoint(1.0, LOWER_BAR);
    type Zustand = CharCreateScreen;

    fn bind(_: &CharCreateScreen, _: &mut Bind) {}
}

/// Both windows go onto the intro's camera. The screen lies behind the other
/// windows of the creation: it covers all of it, and the window service
/// builds the windows opened in one frame in no fixed order. Its class is
/// `standing` in `class_layouts.tsv`, so the order of the windows
/// (`hud/window_order.rs`) leaves it there. The buttons get their actions and
/// the click sound the screen's buttons have.
pub fn wire_char_create_screen(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    controls: Query<(Entity, &UiCtl)>,
    cameras: Query<Entity, With<Camera2d>>,
    assets: Res<IntroV2Assets>,
    mut commands: Commands,
) {
    let Ok(WindowRoot(id)) = roots.get(add.entity) else {
        return;
    };
    let id = *id;
    let screen = [China::SCREEN, Europe::SCREEN].contains(&id);
    if !screen && ![China::BUTTONS, Europe::BUTTONS].contains(&id) {
        return;
    }
    let mut root = commands.entity(add.entity);
    if let Some(camera) = cameras.iter().next() {
        root.insert(UiTargetCamera(camera));
    }
    if screen {
        root.insert(ZIndex(-1));
        return;
    }
    for (entity, ctl) in &controls {
        if ctl.0.window != id {
            continue;
        }
        let mut button = commands.entity(entity);
        match ctl.0.key.0.as_str() {
            OK => button.observe(on_create_activate),
            BACK => button.observe(on_back_activate),
            _ => continue,
        };
        button.insert(ButtonSound(assets.sound_button_sound_a.clone()));
    }
}

fn on_back_activate(_: On<Activate>, mut next_state: ResMut<NextState<IntroV2State>>) {
    next_state.set(IntroV2State::CharacterList);
}

#[cfg(test)]
mod tests {
    use sro_layout::places::is_placement;

    use super::super::char_info_window::tests::{our_section_in, placed_in};
    use super::*;
    use crate::core::window_glue::layer_of;
    use crate::plugins::hud::layer;

    const OURS: &str = "or_charcreate.txt";
    const FILES: [&str; 2] = ["pscharactercreatechina.txt", "pscharactercreate_europe.txt"];

    fn names(section: &sro_layout::resinfo::Section) -> Vec<&str> {
        section.structs.iter().map(|e| e.name.as_str()).collect()
    }

    /// Our layout file builds without the player's data: the screen is the
    /// original's and takes its controls as they are, the backdrop last so it
    /// lies under the title; the buttons are only placed.
    #[test]
    fn our_screen_takes_the_originals_title_and_places_the_buttons() {
        let screen = our_section_in(OURS, "Screen");
        assert_eq!(screen.rect, [0, 0, 1600, 1200]);
        assert!(screen.structs.iter().all(|e| e.entries.is_empty()));
        assert_eq!(names(&screen), ["GDR_STA_TITLE", "GDR_STA_BACKIMAGE"]);
        let buttons = our_section_in(OURS, "Buttons");
        assert!(buttons.structs.iter().all(is_placement));
        assert_eq!(names(&buttons), [OK, BACK]);
    }

    /// In the order of the windows the one that came last lies in front: the
    /// calligraphy would cover the text of the description box.
    #[test]
    fn the_creation_stands_outside_the_order_of_the_windows() {
        for class in [China::CLASS, Europe::CLASS] {
            assert_eq!(layer_of(Some(class)), layer::STANDING, "{class}");
        }
    }

    /// Each people's file has the controls at the places of its screen.
    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p client char_create_screen -- --ignored`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn each_people_has_the_title_and_the_buttons() {
        for original in FILES {
            let screen = placed_in(original, OURS, "Screen");
            let title = screen.root.iter().find(|n| n.name == "GDR_STA_TITLE");
            assert_eq!(
                title.map(|n| (n.rect.x, n.rect.y)),
                Some((47, 111)),
                "{original}"
            );
            let buttons = placed_in(original, OURS, "Buttons");
            for name in [OK, BACK] {
                assert!(
                    buttons.root.iter().any(|n| n.name == name),
                    "{original}: {name}"
                );
            }
        }
    }
}
