//! The box that asks for the name of a new guild.
//!
//! Its controls are those of `resinfo/ifmessagebox.txt` `Section = MsgBoxInsertMsg`, which the
//! original narrows and moves for a guild's name [F OpenVSRO, e404152d5].

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;

use super::guild::AtNpc;
use crate::plugins::error_text::{Refusal, GUILD_NAME_LENGTH, GUILD_NAME_NOT_ALLOWED};
use crate::plugins::hud::game_window::spawn_nine_slice;
use crate::plugins::hud::modal_dialog::{Area, BoxBuilder, BoxButton, BoxPlan};
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::scale::hud_scale;

const PLAN: BoxPlan = BoxPlan {
    size: (280.0, 144.0),
    // **Ours**: the place in the plate's top strip, as in the other boxes here.
    title: (16.0, 11.0, 248.0, 13.0),
    title_text: ("UIIT_STT_INPUT_BOX", "Input window"),
    confirm: (55.0, 104.0, 76.0, 24.0),
    cancel: Some((143.0, 104.0, 76.0, 24.0)),
};
const PROMPT: Area = (27.0, 47.0, 225.0, 14.0);
const FRAME: Area = (11.0, 68.0, 260.0, 28.0);
const FRAME_CORNER: f32 = 8.0;
const FIELD_GROUND: Area = (15.0, 72.0, 252.0, 20.0);
/// One line of text, in the middle of the original's 18,70,243,20.
const FIELD: Area = (18.0, 73.0, 243.0, 14.0);

const FIELD_GROUND_DDJ: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_e.ddj";
const FRAME_DIR: &str = "media://interface/frame/frame_msg_";

/// In bytes, as the original counts them and our server does.
const SHORTEST: usize = 2;
const LONGEST: usize = 12;

#[derive(Component)]
struct NameField;

/// Asks for the name of the guild to found at the NPC of this unique id.
pub fn open_name_box(npc: u32, boxes: &BoxBuilder, commands: &mut Commands) {
    let root = (AtNpc(npc), Name::from("Guild Name"));
    boxes.open(commands, root, &PLAN, on_name_button, |plate| {
        plate.spawn(boxes.art(FIELD_GROUND, FIELD_GROUND_DDJ));
        let server = &boxes.asset_server;
        spawn_nine_slice(plate, server, FRAME_DIR, FRAME, FRAME_CORNER, hud_scale());
        let prompt = boxes.text("UIIT_MSG_GUILD_NAME_INPUT", "Enter your guild name");
        plate.spawn(boxes.label(PROMPT, prompt, Color::WHITE, Justify::Center));
        plate.spawn((NameField, boxes.field(FIELD, LONGEST, Justify::Left)));
    });
}

/// Whether a name has only letters that one may have. Which words it may not have, the server
/// knows.
pub fn may_be_a_name(name: &str) -> bool {
    name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A name of the wrong length leaves the box open and its field ready to type in, one with a letter
/// no guild may have closes it [F OpenVSRO, e404152d5].
fn on_name_button(
    activate: On<Activate>,
    buttons: Query<&BoxButton>,
    places: Query<&AtNpc>,
    fields: Query<(Entity, &EditableText), With<NameField>>,
    mut pending: ResMut<PendingPetition>,
    mut refusals: MessageWriter<Refusal>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    if button.confirms {
        let (Ok(place), Ok((field, typed))) = (places.get(button.root), fields.single()) else {
            return;
        };
        let name = typed.value().to_string();
        if !(SHORTEST..=LONGEST).contains(&name.len()) {
            refusals.write(Refusal::Guild(GUILD_NAME_LENGTH));
            focus.set(field, FocusCause::Navigated);
            return;
        }
        if may_be_a_name(&name) {
            pending.0 = Some(Question::GuildName { npc: place.0, name });
        } else {
            refusals.write(Refusal::Guild(GUILD_NAME_NOT_ALLOWED));
        }
    }
    commands.entity(button.root).despawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_asked_about_or_refused() {
        let mut app = App::new();
        app.init_resource::<PendingPetition>()
            .init_resource::<InputFocus>()
            .add_message::<Refusal>();
        let world = app.world_mut();
        for (name, refusal, stays) in [
            ("A", Some(GUILD_NAME_LENGTH), true),
            ("Thirteen_long", Some(GUILD_NAME_LENGTH), true),
            ("Day Break", Some(GUILD_NAME_NOT_ALLOWED), false),
            ("Day_Break2", None, false),
        ] {
            world.resource_mut::<PendingPetition>().0 = None;
            world.resource_mut::<InputFocus>().clear();
            let root = world.spawn(AtNpc(7)).id();
            let button = BoxButton {
                root,
                confirms: true,
            };
            let confirm = world.spawn(button).observe(on_name_button).id();
            let field = world.spawn((NameField, EditableText::new(name))).id();
            world.trigger(Activate { entity: confirm });
            world.flush();
            let keys = world.resource::<InputFocus>().get();
            assert_eq!(keys, stays.then_some(field), "{name}");
            world.despawn(field);

            let refused: Vec<Refusal> = world.resource_mut::<Messages<Refusal>>().drain().collect();
            let expected: Vec<Refusal> = refusal.map(Refusal::Guild).into_iter().collect();
            assert_eq!(refused, expected, "{name}");
            assert_eq!(world.get_entity(root).is_ok(), stays, "{name}");
            let asked = match &world.resource::<PendingPetition>().0 {
                Some(Question::GuildName { npc: 7, name }) => Some(name.as_str()),
                _ => None,
            };
            assert_eq!(asked, refusal.is_none().then_some(name));
        }
    }
}
