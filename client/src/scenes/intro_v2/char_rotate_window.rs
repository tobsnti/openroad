//! The turn and zoom bar under the preview of the character creation, as a
//! window of the window service: section `Rotate` of the player's
//! `pscharactercreate_europe.txt` (the China file has the same section). Its
//! frame `GDR_STA_ROTATE` stands in the screen's section at `0,0`; our
//! `or_charcreate.txt` brings it in. The buttons write
//! [`CharCreatePreviewView`], which the character and its camera follow
//! (`char_preview`).

use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::Activate;
use sro_ui::bind::{Bind, LayoutRef, WindowPlace, WindowSpec};
use sro_ui::command::{UiCtl, WindowId};
use sro_ui::windows::WindowRoot;

use crate::plugins::ui_v2::style::{ButtonSound, ImageButtonStyle};

use super::assets::IntroV2Assets;
use super::char_preview::CharCreatePreviewView;

/// The controls of section `Rotate`, by their NAME.
const LEFT: &str = "GDR_BTN_LROTATE";
const ZOOM: &str = "GDR_BTN_ZOOM";
const RIGHT: &str = "GDR_BTN_RROTATE";
/// The face of the zoomed-in button. The data names only `zoomin.ddj`;
/// `zoomout.ddj` and its states lie next to it and show the way back out.
const ZOOM_OUT_ART: &str = "media://interface/outer/zoomout.ddj";

pub struct CharRotateWindow;

/// The bar has no state of its own: its buttons write the preview's view.
#[derive(Resource, Default)]
pub struct CharRotate;

impl WindowSpec for CharRotateWindow {
    const ID: WindowId = WindowId("char_create_rotate");
    const LAYOUT: LayoutRef = LayoutRef::ClassSection {
        class: "CPSCharacterCreateEurope",
        section: "Rotate",
    };
    const PLACES: Option<&'static str> = Some("or_charcreate.txt");
    const PLACE: WindowPlace = WindowPlace::ScreenPoint(1.0, super::chrome::LOWER_BAR);
    type Zustand = CharRotate;

    fn bind(_: &CharRotate, _: &mut Bind) {}
}

/// The zoom button's other faces; [`show_zoom_face`] swaps them with the shown
/// ones when the zoom changes.
#[derive(Component)]
pub struct ZoomFaces {
    pub other: ImageButtonStyle,
    pub zoomed_in: bool,
}

/// The bar goes onto the intro's camera; its buttons turn the preview and
/// zoom, with the click sound the screen's buttons have.
pub fn wire_char_rotate(
    add: On<Add<WindowRoot>>,
    roots: Query<&WindowRoot>,
    controls: Query<(Entity, &UiCtl)>,
    cameras: Query<Entity, With<Camera2d>>,
    assets: Res<IntroV2Assets>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    if !matches!(roots.get(add.entity), Ok(WindowRoot(id)) if *id == CharRotateWindow::ID) {
        return;
    }
    if let Some(camera) = cameras.iter().next() {
        commands.entity(add.entity).insert(UiTargetCamera(camera));
    }
    for (entity, ctl) in &controls {
        if ctl.0.window != CharRotateWindow::ID {
            continue;
        }
        let mut control = commands.entity(entity);
        let push = match ctl.0.key.0.as_str() {
            LEFT => -CharCreatePreviewView::PUSH,
            RIGHT => CharCreatePreviewView::PUSH,
            ZOOM => {
                let zoom_out = asset_server.load(ZOOM_OUT_ART);
                if let Some(other) =
                    ImageButtonStyle::from_base(&asset_server, ZOOM_OUT_ART, zoom_out)
                {
                    control.insert(ZoomFaces {
                        other,
                        zoomed_in: false,
                    });
                }
                control
                    .insert(ButtonSound(assets.sound_button_sound_a.clone()))
                    .observe(|_: On<Activate>, mut view: ResMut<CharCreatePreviewView>| {
                        view.zoomed_in = !view.zoomed_in;
                    });
                continue;
            }
            _ => continue,
        };
        control
            .insert(ButtonSound(assets.sound_button_sound_a.clone()))
            .observe(
                move |_: On<Activate>, mut view: ResMut<CharCreatePreviewView>| {
                    view.push(push);
                },
            );
    }
}

/// Shows `zoomin` or `zoomout`, as the state is.
pub fn show_zoom_face(
    view: Res<CharCreatePreviewView>,
    mut button: Query<(&mut ImageButtonStyle, &mut ZoomFaces)>,
) {
    for (mut style, mut faces) in &mut button {
        if faces.zoomed_in != view.zoomed_in {
            std::mem::swap(&mut *style, &mut faces.other);
            faces.zoomed_in = view.zoomed_in;
        }
    }
}

#[cfg(test)]
mod tests {
    use sro_layout::places::is_placement;

    use super::super::char_info_window::tests::{our_section_in, placed_in};
    use super::*;

    const OURS: &str = "or_charcreate.txt";

    /// Our layout file builds without the player's data: the section only
    /// brings in its frame as the original has it.
    #[test]
    fn our_rotate_bar_only_places_its_frame() {
        let section = our_section_in(OURS, "Rotate");
        assert_eq!(section.rect, [-165, -69, 152, 56]);
        let names: Vec<&str> = section.structs.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["GDR_STA_ROTATE"]);
        assert!(section.structs.iter().all(is_placement));
    }

    /// Both files of the player have the controls the wiring uses.
    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p client char_rotate -- --ignored`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn our_rotate_bar_is_in_the_players_files() {
        for original in ["pscharactercreate_europe.txt", "pscharactercreatechina.txt"] {
            let window = placed_in(original, OURS, "Rotate");
            for name in [LEFT, ZOOM, RIGHT, "GDR_STA_ROTATE"] {
                assert!(
                    window.root.iter().any(|n| n.name == name),
                    "{original}: {name}"
                );
            }
        }
    }
}
