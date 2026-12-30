//! The question before a character is created, as a window of the window
//! service: section `WCreate` of the player's `pscharactercreate_europe.txt`
//! (the China file has the same section). Its frame `GDR_STA_WCREATE` stands
//! in the screen's section at `0,0`; our `or_charcreate.txt` brings it in.
//! The question itself is the data's `UIO_NEWCHAR_MSG_CREATE`.

use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::Activate;
use sro_ui::bind::{Bind, LayoutRef, WindowPlace, WindowSpec};
use sro_ui::command::{UiCtl, WindowId};
use sro_ui::windows::{WindowRoot, Windows};

use super::character_create::on_create_confirm_activate;
use super::scrim::cover_with_scrim;

/// The controls of section `WCreate`, by their NAME.
const NAME: &str = "GDR_STA_WNAME";
const CREATE: &str = "GDR_BTN_WCREATE";
const CANCEL: &str = "GDR_BTN_WCANCEL";

pub struct CharCreateConfirmWindow;

/// The name the question asks about.
#[derive(Resource, Default, Debug, Clone, PartialEq)]
pub struct CreateConfirm {
    pub name: String,
}

impl WindowSpec for CharCreateConfirmWindow {
    const ID: WindowId = WindowId("char_create_confirm");
    const LAYOUT: LayoutRef = LayoutRef::ClassSection {
        class: "CPSCharacterCreateEurope",
        section: "WCreate",
    };
    const PLACES: Option<&'static str> = Some("or_charcreate.txt");
    const PLACE: WindowPlace = WindowPlace::ScreenCenter;
    type Zustand = CreateConfirm;

    fn bind(z: &CreateConfirm, b: &mut Bind) {
        b.text(NAME, z.name.clone());
    }
}

/// The question goes onto the intro's camera over its scrim; Create sends
/// the request, Cancel closes it.
pub fn wire_char_create_confirm(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    controls: Query<(Entity, &UiCtl)>,
    cameras: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    if !matches!(roots.get(add.entity), Ok(WindowRoot(id)) if *id == CharCreateConfirmWindow::ID) {
        return;
    }
    let camera = cameras.iter().next();
    if let Some(camera) = camera {
        commands.entity(add.entity).insert(UiTargetCamera(camera));
    }
    cover_with_scrim(
        &mut commands,
        add.entity,
        CharCreateConfirmWindow::ID,
        camera,
    );
    for (entity, ctl) in &controls {
        if ctl.0.window != CharCreateConfirmWindow::ID {
            continue;
        }
        match ctl.0.key.0.as_str() {
            CREATE => {
                commands.entity(entity).observe(on_create_confirm_activate);
            }
            CANCEL => {
                commands
                    .entity(entity)
                    .observe(|_: On<Activate>, mut windows: Windows| {
                        windows.close(CharCreateConfirmWindow::ID);
                    });
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use sro_layout::places::is_placement;
    use sro_ui::bind::{Op, Target};

    use super::super::char_info_window::tests::{our_section_in, placed_in};
    use super::*;

    const OURS: &str = "or_charcreate.txt";

    /// Our layout file builds without the player's data: the section only
    /// brings in its frame as the original has it.
    #[test]
    fn our_create_question_only_places_its_frame() {
        let section = our_section_in(OURS, "WCreate");
        assert_eq!(section.rect, [0, 0, 248, 128]);
        let names: Vec<&str> = section.structs.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["GDR_STA_WCREATE"]);
        assert!(section.structs.iter().all(is_placement));
    }

    /// Both files of the player have the controls `bind` and the wiring use.
    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p client char_create_confirm -- --ignored`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn our_create_question_is_in_the_players_files() {
        for original in ["pscharactercreate_europe.txt", "pscharactercreatechina.txt"] {
            let window = placed_in(original, OURS, "WCreate");
            for name in [NAME, CREATE, CANCEL, "GDR_STA_WCREATE"] {
                assert!(
                    window.root.iter().any(|n| n.name == name),
                    "{original}: {name}"
                );
            }
        }
    }

    #[test]
    fn the_name_is_bound_by_name() {
        let mut b = Bind::default();
        CharCreateConfirmWindow::bind(
            &CreateConfirm {
                name: "Gilgamesh".into(),
            },
            &mut b,
        );
        assert!(b.ops().iter().any(|(t, op)| {
            matches!(t, Target::Ctl(k) if k.0 == NAME) && *op == Op::Text("Gilgamesh".into())
        }));
    }
}
