//! The description box of the character creation, as a window of the window
//! service: section `Explain` of the player's `pscharactercreate*.txt`, one
//! window per people ([`People`]). Its frame `GDR_STA_EXPLAIN` stands in the
//! screen's section at `0,0` with the people's own art and size (China
//! 212x180, Europe 212x250); our layout file of the people brings it in. The box
//! names the focused row and describes it ([`update_explain_panel`]).
//!
//! [`update_explain_panel`]: super::character_create::update_explain_panel

use std::marker::PhantomData;

use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use sro_ui::bind::{Bind, LayoutRef, WindowPlace, WindowSpec};
use sro_ui::command::WindowId;
use sro_ui::windows::WindowRoot;

use super::chrome::LOWER_BAR;
use super::people::{China, Europe, People};

/// The controls of section `Explain`, by their NAME.
const NAME: &str = "GDR_STA_EXPLAINNAME";
const TEXT: &str = "GDR_TEXT_EXPLAIN";

pub struct CharExplainWindow<P>(PhantomData<P>);

/// What the box shows: the focused row's name and its description.
#[derive(Resource, Default, Debug, Clone, PartialEq)]
pub struct CharExplain {
    pub name: String,
    pub text: String,
}

impl<P: People> WindowSpec for CharExplainWindow<P> {
    const ID: WindowId = P::EXPLAIN;
    const LAYOUT: LayoutRef = LayoutRef::ClassSection {
        class: P::CLASS,
        section: "Explain",
    };
    const PLACES: Option<&'static str> = Some(P::EXPLAIN_PLACES);
    const PLACE: WindowPlace = WindowPlace::ScreenPoint(1.0, LOWER_BAR);
    type Zustand = CharExplain;

    fn bind(z: &CharExplain, b: &mut Bind) {
        b.text(NAME, z.name.clone());
        b.text(TEXT, z.text.clone());
    }
}

/// The box goes onto the intro's camera.
pub fn wire_char_explain(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    cameras: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    let Ok(WindowRoot(id)) = roots.get(add.entity) else {
        return;
    };
    if ![China::EXPLAIN, Europe::EXPLAIN].contains(id) {
        return;
    }
    if let Some(camera) = cameras.iter().next() {
        commands.entity(add.entity).insert(UiTargetCamera(camera));
    }
}

#[cfg(test)]
mod tests {
    use sro_layout::places::is_placement;
    use sro_ui::bind::{Op, Target};

    use super::super::char_info_window::tests::{our_section_in, placed_in};
    use super::*;

    /// Our layout file builds without the player's data: the section only
    /// brings in its frame as the original has it.
    #[test]
    fn our_description_box_only_places_its_frame() {
        for (ours, rect) in [
            (China::EXPLAIN_PLACES, [-224, -288, 212, 180]),
            (Europe::EXPLAIN_PLACES, [-234, -339, 212, 250]),
        ] {
            let section = our_section_in(ours, "Explain");
            assert_eq!(section.rect, rect);
            let names: Vec<&str> = section.structs.iter().map(|e| e.name.as_str()).collect();
            assert_eq!(names, ["GDR_STA_EXPLAIN"]);
            assert!(section.structs.iter().all(is_placement));
        }
    }

    /// Each people's file has the controls `bind` writes, and its frame at
    /// its own size.
    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p client char_explain -- --ignored`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn each_people_has_its_own_description_box() {
        for (original, ours, height) in [
            ("pscharactercreatechina.txt", China::EXPLAIN_PLACES, 180),
            ("pscharactercreate_europe.txt", Europe::EXPLAIN_PLACES, 250),
        ] {
            let window = placed_in(original, ours, "Explain");
            for name in [NAME, TEXT] {
                assert!(
                    window.root.iter().any(|n| n.name == name),
                    "{original}: {name}"
                );
            }
            let frame = window.root.iter().find(|n| n.name == "GDR_STA_EXPLAIN");
            assert_eq!(
                frame.map(|n| (n.rect.w, n.rect.h)),
                Some((212, height)),
                "{original}"
            );
        }
    }

    #[test]
    fn the_box_writes_name_and_text_by_name() {
        let mut b = Bind::default();
        let z = CharExplain {
            name: "Height".into(),
            text: "How tall.".into(),
        };
        CharExplainWindow::<China>::bind(&z, &mut b);
        for (key, text) in [(NAME, "Height"), (TEXT, "How tall.")] {
            assert!(b.ops().iter().any(|(t, op)| {
                matches!(t, Target::Ctl(k) if k.0 == key) && *op == Op::Text(text.into())
            }));
        }
    }
}
