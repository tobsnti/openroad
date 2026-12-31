//! The customize panel of the character creation, as a window of the window
//! service: section `Custom` of the player's `pscharactercreate*.txt`, one
//! window per people ([`People`]). The section has the name edit, the name
//! check, the two gender buttons, the five slider controls and their
//! captions, each people with its own order of the two gear rows; its frame
//! `GDR_STA_CUSTOM` stands in the screen's section at `0,0` with the people's
//! own art, and our `or_charcreate.txt` brings it in.
//!
//! Each `CIFSliderCtrl` holds section `Slider` of the same file
//! (`LayoutDoc::fill_parts`): its arrows step the slider's row, and the thumb
//! stands where the row's index puts it on the track between them.

use std::collections::HashMap;
use std::marker::PhantomData;

use bevy::input_focus::tab_navigation::{TabGroup, TabIndex};
use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::Activate;
use sro_ui::bind::{Bind, LayoutRef, WindowPlace, WindowSpec};
use sro_ui::command::{UiCtl, WindowId};
use sro_ui::windows::WindowRoot;

use crate::plugins::ui_v2::style::ButtonSound;

use super::assets::IntroV2Assets;
use super::character_create::{
    on_check_name_activate, on_slider_step, CharCreateSelection, Gender, GenderOption, NameInput,
    SliderRow, SliderStep, SliderThumb,
};
use super::chrome::BETWEEN_THE_BARS;
use super::people::{China, Europe, People};

/// The controls of section `Custom`, by their NAME.
const NAME: &str = "GDR_EDIT_NAME";
const CHECK: &str = "GDR_BTN_CHECK";
const MALE: &str = "GDR_BTN_MALE";
const FEMALE: &str = "GDR_BTN_FEMALE";
const SLIDERS: [(&str, SliderRow); 5] = [
    ("GDR_SLI_FIGURE", SliderRow::Figure),
    ("GDR_SLI_HEIGHT", SliderRow::Height),
    ("GDR_SLI_VOLUME", SliderRow::Volume),
    ("GDR_SLI_PROTECTOR", SliderRow::Protector),
    ("GDR_SLI_WEAPON", SliderRow::Weapon),
];
/// The controls of section `Slider` each slider holds, by their NAME.
const PREV: &str = "GDR_BTN_PREV";
const THUMB: &str = "GDR_BTN_THUMB";
const NEXT: &str = "GDR_BTN_NEXT";

pub struct CharCustomWindow<P>(PhantomData<P>);

/// The panel has no state of its own: its controls write the selection.
#[derive(Resource, Default)]
pub struct CharCustom;

impl<P: People> WindowSpec for CharCustomWindow<P> {
    const ID: WindowId = P::CUSTOM;
    const LAYOUT: LayoutRef = LayoutRef::ClassSection {
        class: P::CLASS,
        section: "Custom",
    };
    const PLACES: Option<&'static str> = Some("or_charcreate.txt");
    const PLACE: WindowPlace = WindowPlace::ScreenPoint(0.0, BETWEEN_THE_BARS);
    type Zustand = CharCustom;

    fn bind(_: &CharCustom, _: &mut Bind) {}
}

/// The panel goes onto the intro's camera; the name edit takes the keys
/// first, the buttons get their actions and the click sound the screen's
/// buttons have, and the arrows of each slider step its row.
pub fn wire_char_custom(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    controls: Query<(Entity, &UiCtl)>,
    children: Query<&Children>,
    nodes: Query<&Node>,
    cameras: Query<Entity, With<Camera2d>>,
    assets: Res<IntroV2Assets>,
    mut commands: Commands,
) {
    let Ok(WindowRoot(id)) = roots.get(add.entity) else {
        return;
    };
    let id = *id;
    if ![China::CUSTOM, Europe::CUSTOM].contains(&id) {
        return;
    }
    let mut root = commands.entity(add.entity);
    root.insert(TabGroup::new(0));
    if let Some(camera) = cameras.iter().next() {
        root.insert(UiTargetCamera(camera));
    }
    let at: HashMap<&str, Entity> = (controls.iter())
        .filter(|(_, ctl)| ctl.0.window == id)
        .map(|(entity, ctl)| (ctl.0.key.0.as_str(), entity))
        .collect();
    let sound = ButtonSound(assets.sound_button_sound_a.clone());
    // the edit's text node is its input (`sro_ui::layout::spawn_node`)
    if let Some(line) = at.get(NAME).and_then(|e| children.get(*e).ok()?.first()) {
        commands.entity(*line).insert((NameInput, TabIndex(0)));
    }
    if let Some(check) = at.get(CHECK) {
        commands
            .entity(*check)
            .insert(sound.clone())
            .observe(on_check_name_activate);
    }
    for (name, gender) in [(MALE, Gender::Male), (FEMALE, Gender::Female)] {
        let Some(button) = at.get(name) else {
            continue;
        };
        commands
            .entity(*button)
            .insert((GenderOption(gender), sound.clone()))
            .observe(
                move |_: On<Activate>, mut selection: ResMut<CharCreateSelection>| {
                    if selection.gender != gender {
                        selection.gender = gender;
                        selection.figure = 0;
                    }
                },
            );
    }
    // a part's key is its slider's in front (`LayoutDoc::fill_parts`)
    let part = |slider: &str, name: &str| at.get(format!("{slider}/{name}").as_str()).copied();
    for (slider, row) in SLIDERS {
        for (name, step) in [(PREV, -1), (NEXT, 1)] {
            if let Some(arrow) = part(slider, name) {
                commands
                    .entity(arrow)
                    .insert((SliderStep(row, step), sound.clone()))
                    .observe(on_slider_step);
            }
        }
        let (Some(thumb), Some(next)) = (part(slider, THUMB), part(slider, NEXT)) else {
            continue;
        };
        let (Ok(at_thumb), Ok(at_next)) = (nodes.get(thumb), nodes.get(next)) else {
            continue;
        };
        // the track ends where the next arrow begins, both as the window built them
        let start = at_thumb.left;
        let Ok(travel) = (at_next.left.try_sub(start)).and_then(|t| t.try_sub(at_thumb.width))
        else {
            continue;
        };
        // dragging the thumb is not in the data: it shows the row's index
        commands
            .entity(thumb)
            .insert((SliderThumb { row, start, travel }, Pickable::IGNORE));
    }
}

#[cfg(test)]
mod tests {
    use super::super::char_info_window::tests::{our_section_in, placed_in};
    use super::*;

    const OURS: &str = "or_charcreate.txt";

    /// Our layout file builds without the player's data: the section only
    /// brings in its frame as the original has it.
    #[test]
    fn our_customize_panel_only_places_its_frame() {
        let section = our_section_in(OURS, "Custom");
        assert_eq!(section.rect, [75, -155, 264, 316]);
        let names: Vec<&str> = section.structs.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["GDR_STA_CUSTOM"]);
        assert!(section.structs.iter().all(|e| e.entries.is_empty()));
    }

    /// Each people's file has the controls the panel wires, each slider holds
    /// the parts it wires, the frame lies behind them, and the two gear rows
    /// stand in the people's own order.
    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p client char_custom -- --ignored`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn each_people_has_its_own_gear_rows() {
        for (original, protector_top) in [
            ("pscharactercreatechina.txt", 224),
            ("pscharactercreate_europe.txt", 255),
        ] {
            let window = placed_in(original, OURS, "Custom");
            assert_eq!(window.root[0].name, "GDR_STA_CUSTOM", "{original}");
            let at = |name: &str| window.root.iter().find(|n| n.name == name);
            for name in [NAME, CHECK, MALE, FEMALE]
                .into_iter()
                .chain(SLIDERS.map(|s| s.0))
            {
                assert!(at(name).is_some(), "{original}: {name}");
            }
            let protector = at("GDR_SLI_PROTECTOR").map(|n| n.rect.y);
            assert_eq!(protector, Some(protector_top), "{original}");
            for (slider, _) in SLIDERS {
                let parts = &at(slider).unwrap().children;
                for name in [PREV, THUMB, NEXT] {
                    let key = format!("{slider}/{name}");
                    assert!(parts.iter().any(|n| n.key.0 == key), "{original}: {key}");
                }
            }
        }
    }
}
