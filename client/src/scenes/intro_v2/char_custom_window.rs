//! The customize panel of the character creation, as a window of the window
//! service: section `Custom` of the player's `pscharactercreate*.txt`, one
//! window per people ([`People`]). The section has the name edit, the name
//! check, the two gender buttons, the five slider controls and their
//! captions, each people with its own order of the two gear rows; its frame
//! `GDR_STA_CUSTOM` stands in the screen's section at `0,0` with the people's
//! own art, and our `or_charcreate.txt` brings it in.
//!
//! Each `CIFSliderCtrl` holds our prev/thumb/next row until the `Slider`
//! template of the data builds it.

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
    on_check_name_activate, slider_row, CharCreateSelection, Gender, GenderOption, NameInput,
    SliderRow,
};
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
    const PLACE: WindowPlace = WindowPlace::ScreenCenter;
    type Zustand = CharCustom;

    fn bind(_: &CharCustom, _: &mut Bind) {}
}

/// The panel goes onto the intro's camera; the name edit takes the keys
/// first, the buttons get their actions and the click sound the screen's
/// buttons have, and each slider control gets its row.
pub fn wire_char_custom(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    controls: Query<(Entity, &UiCtl)>,
    children: Query<&Children>,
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
    let sound = ButtonSound(assets.sound_button_sound_a.clone());
    for (entity, ctl) in &controls {
        if ctl.0.window != id {
            continue;
        }
        let name = ctl.0.key.0.as_str();
        if let Some((_, row)) = SLIDERS.iter().find(|(n, _)| *n == name) {
            commands
                .spawn_scene(slider_row(&assets, *row))
                .insert(ChildOf(entity));
            continue;
        }
        match name {
            // the edit's text node is its input (`sro_ui::layout::spawn_node`)
            NAME => {
                if let Some(line) = children.get(entity).ok().and_then(|c| c.first()) {
                    commands.entity(*line).insert((NameInput, TabIndex(0)));
                }
            }
            CHECK => {
                commands
                    .entity(entity)
                    .insert(sound.clone())
                    .observe(on_check_name_activate);
            }
            MALE | FEMALE => {
                let gender = if name == MALE {
                    Gender::Male
                } else {
                    Gender::Female
                };
                commands
                    .entity(entity)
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
            _ => {}
        }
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
        assert_eq!(section.rect, [-244, -10, 264, 316]);
        let names: Vec<&str> = section.structs.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["GDR_STA_CUSTOM"]);
        assert!(section.structs.iter().all(|e| e.entries.is_empty()));
    }

    /// Each people's file has the controls the panel wires, the frame lies
    /// behind them, and the two gear rows stand in the people's own order.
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
        }
    }
}
