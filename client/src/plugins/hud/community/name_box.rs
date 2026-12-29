//! The box in which the player types whom to befriend or to block
//! `[F OpenVSRO, e404152d5: CIFMessageBox::SetInputBoxLayout]`.

use bevy::prelude::*;
use bevy::text::{EditableText, TextEdit};
use bevy::ui_widgets::Activate;

use packets::agent::chat::WhisperBlockAction;
use packets::agent::friend::FriendAddRequest;

use crate::net::out::NetOut;
use crate::plugins::hud::chat::blocked::{BlockList, BlockOrder};
use crate::plugins::hud::community::page::LABEL_COLOR;
use crate::plugins::hud::modal_dialog::{Area, BoxBuilder, BoxButton, BoxPlan};
use crate::plugins::hud::player_mini_info::PlayerVitals;

const PLAN: BoxPlan = BoxPlan {
    size: (306.0, 151.0),
    title: (10.0, 11.0, 286.0, 12.0),
    title_text: ("UIIT_STT_INPUT_BOX", "Input window"),
    confirm: (72.0, 114.0, 76.0, 24.0),
    cancel: Some((160.0, 114.0, 76.0, 24.0)),
};
const PROMPT: Area = (1.0, 49.0, 305.0, 12.0);
const FRAME: Area = (12.0, 71.0, 281.0, 25.0);
/// One line of text, in the middle of the original's 19,73,266,20.
const FIELD: Area = (19.0, 76.0, 266.0, 14.0);

/// The twelve letters of a name, and the `*` that a name on the list of this computer may have
/// before them.
const LONGEST: usize = 13;

/// What the box is for; on its root.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameBox {
    Friend,
    Blocked(BlockList),
}

#[derive(Component)]
struct NameField;

/// Opens the box with `name` in its field.
pub fn open_name_box(what: NameBox, name: &str, boxes: &BoxBuilder, commands: &mut Commands) {
    let (key, english) = match what {
        NameBox::Friend => (
            "UIIT_MSG_FRIEND_IDINPUT",
            "Type character name that you want to add.",
        ),
        NameBox::Blocked(_) => (
            "UIIT_STT_BLOCKMAN_ENTRY_WND",
            "Enter the character name you wish to block.",
        ),
    };
    let root = (what, Name::from("Name of a character"));
    boxes.open(commands, root, &PLAN, on_name_button, |plate| {
        boxes.frame_field(plate, FRAME);
        let prompt = boxes.text(key, english);
        plate.spawn(boxes.label(PROMPT, prompt, LABEL_COLOR, Justify::Center));
        let name = TextEdit::Insert(name.into());
        plate
            .spawn((NameField, boxes.field(FIELD, LONGEST, Justify::Left)))
            .entry::<EditableText>()
            .and_modify(|mut field| field.queue_edit(name));
    });
}

/// Nothing comes of an empty name, nor of a player who would be a friend of its own.
fn on_name_button(
    activate: On<Activate>,
    buttons: Query<&BoxButton>,
    roots: Query<&NameBox>,
    fields: Query<&EditableText, With<NameField>>,
    vitals: Res<PlayerVitals>,
    out: NetOut,
    mut orders: MessageWriter<BlockOrder>,
    mut commands: Commands,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    if let (true, Ok(what), Ok(typed)) = (button.confirms, roots.get(button.root), fields.single())
    {
        let name = typed.value().to_string();
        match *what {
            _ if name.is_empty() => {}
            NameBox::Friend if name == vitals.name => {}
            NameBox::Friend => {
                out.send(FriendAddRequest { name });
            }
            NameBox::Blocked(list) => {
                let action = WhisperBlockAction::Block;
                orders.write(BlockOrder { list, action, name });
            }
        }
    }
    commands.entity(button.root).despawn();
}

#[cfg(test)]
mod test {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::queued;
    use crate::plugins::hud::modal_dialog::{box_app, press};

    /// The box for a friend asks the server, the one for a list gives the order, and what does
    /// not count is only closed.
    #[test]
    fn a_typed_name_goes_where_the_box_is_for() {
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = box_app();
        app.init_resource::<PlayerVitals>()
            .add_message::<BlockOrder>();
        let world = app.world_mut();
        world.resource_mut::<PlayerVitals>().name = "Ahri".into();
        world.spawn((connection, AgentConnection));
        let on_this_computer = NameBox::Blocked(BlockList::Chat);
        for (what, name, confirms) in [
            (NameBox::Friend, "Bex", true),
            (NameBox::Friend, "Ahri", true),
            (NameBox::Friend, "", true),
            (NameBox::Friend, "Devi", false),
            (on_this_computer, "*Crow", true),
            (on_this_computer, "", true),
        ] {
            let open = move |boxes: BoxBuilder, mut commands: Commands| {
                open_name_box(what, name, &boxes, &mut commands);
            };
            world.run_system_once(open).expect("a box");
            let mut fields = world.query_filtered::<&mut EditableText, With<NameField>>();
            let mut field = fields.single_mut(world).expect("its field");
            assert_eq!(field.pending_edits, [TextEdit::Insert(name.into())]);
            *field = EditableText::new(name);
            press(world, confirms);
            assert!(world.query::<&NameBox>().iter(world).next().is_none());
        }

        let request = [&[3, 0][..], b"Bex"].concat();
        assert_eq!(queued::<AgentConnection>(world), [(0x7302_u16, request)]);
        let mut orders = world.resource_mut::<Messages<BlockOrder>>();
        let orders: Vec<_> = orders.drain().collect();
        let expected = BlockOrder {
            list: BlockList::Chat,
            action: WhisperBlockAction::Block,
            name: "*Crow".into(),
        };
        assert_eq!(orders, [expected]);
    }
}
