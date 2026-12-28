//! The box in which the master types the nickname of a member
//! `[F OpenVSRO, e404152d5: CNIFGuildWnd::OnNicknameBoxResult]`.
//!
//! Its controls are those of `resinfo/ifmessagebox.txt` `Section = MsgBoxInsertMsg`, which the
//! original moves for it. Whether to give the name is then asked in the box of `hud::petition`.

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;

use packets::agent::guild::GuildMember;

use crate::plugins::error_text::{Refusal, GUILD_NICKNAME_NOT_ALLOWED};
use crate::plugins::hud::game_window::spawn_nine_slice;
use crate::plugins::hud::modal_dialog::{Area, BoxBuilder, BoxButton, BoxPlan};
use crate::plugins::hud::npc_dialog::guild_name::may_be_a_name;
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::guild::GuildAction;

const PLAN: BoxPlan = BoxPlan {
    size: (360.0, 170.0),
    title: (10.0, 11.0, 339.0, 12.0),
    title_text: ("UIIT_STT_INPUT_BOX", "Input window"),
    confirm: (95.0, 124.0, 76.0, 24.0),
    cancel: Some((183.0, 124.0, 76.0, 24.0)),
};
const PROMPT: Area = (67.0, 57.0, 225.0, 14.0);
const FRAME: Area = (51.0, 78.0, 260.0, 28.0);
const FRAME_CORNER: f32 = 8.0;
const FIELD_GROUND: Area = (55.0, 82.0, 252.0, 20.0);
/// One line of text, in the middle of the original's 58,82,243,20.
const FIELD: Area = (58.0, 85.0, 243.0, 14.0);

const FIELD_GROUND_DDJ: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_e.ddj";
const FRAME_DIR: &str = "media://interface/frame/frame_msg_";

/// In bytes, as the original counts them and our server does.
const LONGEST: usize = 12;

#[derive(Component)]
struct NicknameField;

/// On the root: the number of the member that gets the name.
#[derive(Component)]
pub struct NicknameBox(u32);

pub fn open_nickname_box(member: &GuildMember, boxes: &BoxBuilder, commands: &mut Commands) {
    let root = (NicknameBox(member.member_id), Name::from("Nickname"));
    boxes.open(commands, root, &PLAN, on_nickname_button, |plate| {
        plate.spawn(boxes.art(FIELD_GROUND, FIELD_GROUND_DDJ));
        let server = &boxes.asset_server;
        spawn_nine_slice(plate, server, FRAME_DIR, FRAME, FRAME_CORNER, hud_scale());
        let prompt = boxes.text(
            "UIIT_MSG_GUILD_NAME_GRANT_INPUT",
            "Enter the title to address [%s]",
        );
        let prompt = format_template(&prompt, &[&member.name]);
        plate.spawn(boxes.label(PROMPT, prompt, Color::WHITE, Justify::Center));
        plate.spawn((NicknameField, boxes.field(FIELD, LONGEST, Justify::Left)));
    });
}

/// A name that is too long leaves the box open, one with a letter that no name may have closes
/// it. An empty one takes the nickname away.
fn on_nickname_button(
    activate: On<Activate>,
    buttons: Query<&BoxButton>,
    members: Query<&NicknameBox>,
    fields: Query<(Entity, &EditableText), With<NicknameField>>,
    mut pending: ResMut<PendingPetition>,
    mut refusals: MessageWriter<Refusal>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    if button.confirms {
        let (Ok(member), Ok((field, typed))) = (members.get(button.root), fields.single()) else {
            return;
        };
        let nickname = typed.value().to_string();
        let too_long = nickname.len() > LONGEST;
        if too_long || !may_be_a_name(&nickname) {
            refusals.write(Refusal::Guild(GUILD_NICKNAME_NOT_ALLOWED));
        } else {
            pending.0 = Some(Question::Guild(GuildAction::Nickname {
                member_id: member.0,
                nickname,
            }));
        }
        if too_long {
            focus.set(field, FocusCause::Navigated);
            return;
        }
    }
    commands.entity(button.root).despawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nickname_is_asked_about_or_refused() {
        let mut app = App::new();
        app.init_resource::<PendingPetition>()
            .init_resource::<InputFocus>()
            .add_message::<Refusal>();
        let world = app.world_mut();
        for (nickname, refused, stays) in [
            ("Forge", false, false),
            ("", false, false),
            ("Old Forge", true, false),
            ("Thirteen_long", true, true),
        ] {
            world.resource_mut::<PendingPetition>().0 = None;
            let root = world.spawn(NicknameBox(7)).id();
            let button = BoxButton {
                root,
                confirms: true,
            };
            let entity = world.spawn(button).observe(on_nickname_button).id();
            let text = EditableText::new(nickname);
            let field = world.spawn((NicknameField, text)).id();
            world.trigger(Activate { entity });
            world.flush();
            world.despawn(field);

            let mut refusals = world.resource_mut::<Messages<Refusal>>();
            assert_eq!(refusals.drain().count() == 1, refused, "{nickname}");
            assert_eq!(world.get_entity(root).is_ok(), stays, "{nickname}");
            let asked = match &world.resource::<PendingPetition>().0 {
                Some(Question::Guild(action)) => Some(action.clone()),
                _ => None,
            };
            let expected = GuildAction::Nickname {
                member_id: 7,
                nickname: nickname.into(),
            };
            assert_eq!(asked, (!refused).then_some(expected), "{nickname}");
        }
    }
}
