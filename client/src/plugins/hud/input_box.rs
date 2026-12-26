//! The box that asks for one line of text.
//!
//! Its controls are those of `resinfo/ifmessagebox.txt` `Section = MsgBoxInsertMsg`. Enter
//! confirms it and Escape cancels it [F OpenVSRO, e404152d5].

use bevy::ecs::system::SystemParam;
use bevy::input_focus::AutoFocus;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle};
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::{Button, TextInput};

use crate::assets::FontAssets;
use crate::plugins::hud::focus::{HudDialog, HudWindow};
use crate::plugins::hud::game_window::spawn_nine_slice;
use crate::plugins::hud::layer;
use crate::plugins::hud::modal_dialog::{
    modal_interior, modal_plate_node, modal_scrim_node, plate_node, spawn_modal_frame, MODAL_SIDE,
};
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::textdata::Tables;

pub type Area = (f32, f32, f32, f32);

const FRAME_CORNER: f32 = 8.0;

const PLATE_GROUND_DDJ: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_b.ddj";
const FIELD_GROUND_DDJ: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_e.ddj";
const FRAME_DIR: &str = "media://interface/frame/frame_msg_";
const BUTTON_DDJ: &str = "media://interface/ifcommon/com_button.ddj";

/// Where the controls are on the plate.
pub struct InputBoxLayout {
    pub plate: (f32, f32),
    pub question: Area,
    pub frame: Area,
    pub field_ground: Area,
    pub field: Area,
    pub confirm: Area,
    pub cancel: Area,
}

pub struct Asked<'a> {
    /// The key in `textuisystem.txt` and its English text.
    pub question: (&'a str, &'a str),
    /// What the field says when the box opens.
    pub text: &'a str,
    /// In characters.
    pub longest: usize,
}

/// What it takes to spawn the box.
#[derive(SystemParam)]
pub struct InputBoxes<'w, 's> {
    tables: Res<'w, Tables>,
    fonts: Res<'w, FontAssets>,
    asset_server: Res<'w, AssetServer>,
    cameras: Query<'w, 's, Entity, With<Camera2d>>,
}

impl InputBoxes<'_, '_> {
    /// Spawns the box with `root` on it and `field` on its text field. Returns
    /// its two buttons, the confirming one first, for the caller to observe.
    pub fn spawn(
        &self,
        commands: &mut Commands,
        layout: &InputBoxLayout,
        asked: Asked,
        root: impl Bundle,
        field: impl Bundle,
    ) -> Option<[Entity; 2]> {
        let camera = self.cameras.iter().next()?;
        let s = hud_scale();
        let font = TextFont {
            font: self.fonts.nine.clone().into(),
            font_size: FontSize::Px(text_px(9.0, s)),
            ..default()
        };
        let art = |area: Area, path: &'static str| {
            (
                plate_node(area),
                ImageNode {
                    image: self.asset_server.load(path),
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                },
            )
        };
        let label = |area: Area, (key, fallback): (&str, &str)| {
            (
                Text::new(self.tables.ui_strings.get_or(key, fallback).to_string()),
                font.clone(),
                TextColor(Color::WHITE),
                TextLayout::justify(Justify::Center),
                plate_node(area),
                Pickable::IGNORE,
            )
        };
        let (width, height) = layout.plate;
        // **Ours**: the place of the title in the plate's top strip, as in the other boxes here.
        let title = (MODAL_SIDE, 11.0, width - 2.0 * MODAL_SIDE, 13.0);

        let mut buttons = [Entity::PLACEHOLDER; 2];
        let mut spawned = commands.spawn((
            root,
            UiTargetCamera(camera),
            layer::QUESTION,
            modal_scrim_node(),
        ));
        spawned.with_children(|scrim| {
            scrim
                .spawn(modal_plate_node(width, height, s))
                .with_children(|plate| {
                    spawn_modal_frame(plate, &self.asset_server, width, height, s);
                    let interior = modal_interior(width, height);
                    plate.spawn((art(interior, PLATE_GROUND_DDJ), Pickable::IGNORE));
                    plate.spawn((art(layout.field_ground, FIELD_GROUND_DDJ), Pickable::IGNORE));
                    spawn_nine_slice(
                        plate,
                        &self.asset_server,
                        FRAME_DIR,
                        layout.frame,
                        FRAME_CORNER,
                        s,
                    );
                    plate.spawn(label(title, ("UIIT_STT_INPUT_BOX", "Input window")));
                    plate.spawn(label(layout.question, asked.question));

                    plate.spawn((
                        field,
                        TextInput,
                        AutoFocus,
                        EditableText {
                            visible_lines: Some(1.0),
                            allow_newlines: false,
                            max_characters: Some(asked.longest),
                            ..EditableText::new(asked.text)
                        },
                        plate_node(layout.field),
                        font.clone(),
                        TextColor(Color::WHITE),
                        TextLayout::justify(Justify::Left),
                        TextCursorStyle {
                            color: Color::WHITE,
                            ..default()
                        },
                    ));

                    let captions = [
                        (layout.confirm, ("UIIT_CTL_CONFIRM", "Confirm")),
                        (layout.cancel, ("UIIT_CTL_CANCEL", "Cancel")),
                    ];
                    for (button, (area, caption)) in buttons.iter_mut().zip(captions) {
                        *button = plate
                            .spawn((Button, Hovered::default(), art(area, BUTTON_DDJ)))
                            .with_children(|button| {
                                button.spawn(label((0.0, 6.0, area.2, 12.0), caption));
                            })
                            .id();
                    }
                });
        });
        let [confirm_button, close_button] = buttons;
        spawned.insert((HudDialog { confirm_button }, HudWindow { close_button }));
        Some(buttons)
    }
}
