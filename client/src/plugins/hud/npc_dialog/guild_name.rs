//! The box that asks for the name of a new guild.
//!
//! Its controls are those of `resinfo/ifmessagebox.txt` `Section = MsgBoxInsertMsg`, which the
//! original narrows and moves for a guild's name [F OpenVSRO, e404152d5].

use bevy::input_focus::AutoFocus;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle};
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::{Activate, Button, TextInput};

use crate::assets::FontAssets;
use crate::plugins::error_text::{Refusal, GUILD_NAME_LENGTH, GUILD_NAME_NOT_ALLOWED};
use crate::plugins::hud::focus::{HudDialog, HudWindow};
use crate::plugins::hud::game_window::spawn_nine_slice;
use crate::plugins::hud::layer;
use crate::plugins::hud::modal_dialog::{
    modal_interior, modal_plate_node, modal_scrim_node, plate_node, spawn_modal_frame,
};
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::textdata::Tables;

type Area = (f32, f32, f32, f32);

const PLATE: (f32, f32) = (280.0, 144.0);
/// **Ours**: the place of the title in the plate's top strip, as in the other boxes here.
const TITLE: Area = (16.0, 11.0, 248.0, 13.0);
const PROMPT: Area = (27.0, 47.0, 225.0, 14.0);
const FRAME: Area = (11.0, 68.0, 260.0, 28.0);
const FRAME_CORNER: f32 = 8.0;
const FIELD_GROUND: Area = (15.0, 72.0, 252.0, 20.0);
/// One line of text, in the middle of the original's 18,70,243,20.
const FIELD: Area = (18.0, 73.0, 243.0, 14.0);
const CONFIRM: Area = (55.0, 104.0, 76.0, 24.0);
const CANCEL: Area = (143.0, 104.0, 76.0, 24.0);

const PLATE_GROUND_DDJ: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_b.ddj";
const FIELD_GROUND_DDJ: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_e.ddj";
const FRAME_DIR: &str = "media://interface/frame/frame_msg_";
const BUTTON_DDJ: &str = "media://interface/ifcommon/com_button.ddj";

/// In bytes, as the original counts them and our server does.
const SHORTEST: usize = 2;
const LONGEST: usize = 12;

/// The unique id of the NPC the guild is founded at, while the box asks for its name.
#[derive(Resource, Default, Debug)]
pub struct GuildNameBox(pub Option<u32>);

#[derive(Component)]
pub struct GuildNameRoot;

#[derive(Component)]
struct GuildNameField;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum NameButton {
    Confirm,
    Cancel,
}

/// Spawns and despawns the box to match [`GuildNameBox`].
pub fn sync_guild_name_box(
    name_box: Res<GuildNameBox>,
    open: Query<Entity, With<GuildNameRoot>>,
    tables: Res<Tables>,
    fonts: Res<FontAssets>,
    asset_server: Res<AssetServer>,
    cameras: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    if !name_box.is_changed() {
        return;
    }
    for entity in &open {
        commands.entity(entity).despawn();
    }
    let (Some(_), Some(camera)) = (name_box.0, cameras.iter().next()) else {
        return;
    };
    let s = hud_scale();
    let font = TextFont {
        font: fonts.nine.clone().into(),
        font_size: FontSize::Px(text_px(9.0, s)),
        ..default()
    };
    let art = |area: Area, path: &'static str| {
        (
            plate_node(area),
            ImageNode {
                image: asset_server.load(path),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
        )
    };
    let label = |area: Area, key: &str, fallback: &str| {
        (
            Text::new(tables.ui_strings.get_or(key, fallback).to_string()),
            font.clone(),
            TextColor(Color::WHITE),
            TextLayout::justify(Justify::Center),
            plate_node(area),
            Pickable::IGNORE,
        )
    };

    let mut buttons = Vec::new();
    let root = commands
        .spawn((
            GuildNameRoot,
            Name::from("Guild Name"),
            UiTargetCamera(camera),
            layer::QUESTION,
            modal_scrim_node(),
        ))
        .with_children(|scrim| {
            scrim
                .spawn(modal_plate_node(PLATE.0, PLATE.1, s))
                .with_children(|plate| {
                    spawn_modal_frame(plate, &asset_server, PLATE.0, PLATE.1, s);
                    let interior = modal_interior(PLATE.0, PLATE.1);
                    plate.spawn((art(interior, PLATE_GROUND_DDJ), Pickable::IGNORE));
                    plate.spawn((art(FIELD_GROUND, FIELD_GROUND_DDJ), Pickable::IGNORE));
                    spawn_nine_slice(plate, &asset_server, FRAME_DIR, FRAME, FRAME_CORNER, s);
                    plate.spawn(label(TITLE, "UIIT_STT_INPUT_BOX", "Input window"));
                    plate.spawn(label(
                        PROMPT,
                        "UIIT_MSG_GUILD_NAME_INPUT",
                        "Enter your guild name",
                    ));

                    plate.spawn((
                        GuildNameField,
                        TextInput,
                        AutoFocus,
                        EditableText {
                            visible_lines: Some(1.0),
                            allow_newlines: false,
                            max_characters: Some(LONGEST),
                            ..default()
                        },
                        plate_node(FIELD),
                        font.clone(),
                        TextColor(Color::WHITE),
                        TextLayout::justify(Justify::Left),
                        TextCursorStyle {
                            color: Color::WHITE,
                            ..default()
                        },
                    ));

                    for (button, area, key, fallback) in [
                        (NameButton::Confirm, CONFIRM, "UIIT_CTL_CONFIRM", "Confirm"),
                        (NameButton::Cancel, CANCEL, "UIIT_CTL_CANCEL", "Cancel"),
                    ] {
                        let mut spawned = plate.spawn((
                            button,
                            Button,
                            Hovered::default(),
                            art(area, BUTTON_DDJ),
                        ));
                        spawned.observe(on_name_button).with_children(|button| {
                            button.spawn(label((0.0, 6.0, area.2, 12.0), key, fallback));
                        });
                        buttons.push(spawned.id());
                    }
                });
        })
        .id();
    if let [confirm_button, close_button] = buttons[..] {
        commands
            .entity(root)
            .insert((HudDialog { confirm_button }, HudWindow { close_button }));
    }
}

/// A name of the wrong length leaves the box open, one with a letter no guild may have closes it
/// [F OpenVSRO, e404152d5].
fn on_name_button(
    activate: On<Activate>,
    buttons: Query<&NameButton>,
    fields: Query<&EditableText, With<GuildNameField>>,
    mut name_box: ResMut<GuildNameBox>,
    mut pending: ResMut<PendingPetition>,
    mut refusals: MessageWriter<Refusal>,
) {
    let (Ok(button), Some(npc)) = (buttons.get(activate.entity), name_box.0) else {
        return;
    };
    if *button == NameButton::Confirm {
        let Ok(field) = fields.single() else {
            return;
        };
        let name = field.value().to_string();
        if !(SHORTEST..=LONGEST).contains(&name.len()) {
            refusals.write(Refusal::Guild(GUILD_NAME_LENGTH));
            return;
        }
        if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            pending.0 = Some(Question::GuildName { npc, name });
        } else {
            refusals.write(Refusal::Guild(GUILD_NAME_NOT_ALLOWED));
        }
    }
    name_box.0 = None;
}

/// OnExit cleanup.
pub fn cleanup_guild_name(
    open: Query<Entity, With<GuildNameRoot>>,
    mut name_box: ResMut<GuildNameBox>,
    mut commands: Commands,
) {
    for entity in &open {
        commands.entity(entity).despawn();
    }
    name_box.0 = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_asked_about_or_refused() {
        let mut app = App::new();
        app.init_resource::<GuildNameBox>()
            .init_resource::<PendingPetition>()
            .add_message::<Refusal>();
        let world = app.world_mut();
        let confirm = world
            .spawn(NameButton::Confirm)
            .observe(on_name_button)
            .id();
        for (name, refusal, stays) in [
            ("A", Some(GUILD_NAME_LENGTH), true),
            ("Thirteen_long", Some(GUILD_NAME_LENGTH), true),
            ("Day Break", Some(GUILD_NAME_NOT_ALLOWED), false),
            ("Day_Break2", None, false),
        ] {
            world.resource_mut::<GuildNameBox>().0 = Some(7);
            world.resource_mut::<PendingPetition>().0 = None;
            let field = world.spawn((GuildNameField, EditableText::new(name))).id();
            world.trigger(Activate { entity: confirm });
            world.despawn(field);

            let refused: Vec<Refusal> = world.resource_mut::<Messages<Refusal>>().drain().collect();
            let expected: Vec<Refusal> = refusal.map(Refusal::Guild).into_iter().collect();
            assert_eq!(refused, expected, "{name}");
            assert_eq!(
                world.resource::<GuildNameBox>().0.is_some(),
                stays,
                "{name}"
            );
            let asked = match &world.resource::<PendingPetition>().0 {
                Some(Question::GuildName { npc: 7, name }) => Some(name.as_str()),
                _ => None,
            };
            assert_eq!(asked, refusal.is_none().then_some(name));
        }
    }
}
