//! The box in which the player writes a line for all players, the original's `CIFWholeChat`
//! `[F OpenVSRO, e404152d5: CIFWholeChat]`. Using the item opens it, and each line that is sent
//! uses one of them up.

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::text::{EditableText, TextEdit};
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;
use packets::agent::prelude::ItemUseRequest;

use crate::plugins::hud::message_box::{place, MessageBoxes};
use crate::plugins::hud::underbar::cast::{pack_type_id, ItemUses, UseItemRequest};
use crate::plugins::net::inventory::{stack_count, Inventory};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// The type ids of the item.
pub const GLOBAL_CHAT: (u32, u32, u32, u32) = (3, 3, 3, 5);

const FILE: &str = "media://resinfo/ifwholechat.txt";
const SECTION: &str = "Create";
/// As `ginterface.txt` has it.
const SIZE: (f32, f32) = (433.0, 239.0);
const TITLE: (&str, &str) = ("UIIT_STT_WHOLECHAT", "Chat");
const NOTHING_WRITTEN: (&str, &str) = ("UIIT_STT_WHOLECHAT_INPUTMSG", "Your message to everyone");

// The controls of the file, by their `ID`. The ground is the one of every box.
const GROUND: i32 = 1;
const SEND: i32 = 31;
const CANCEL: i32 = 32;
const COUNT_WORDS: i32 = 34;
const COUNT: i32 = 35;
const FIELD: i32 = 36;

/// Where the words before the count and the count stand. The file gives the words 55 pixels; our face
/// runs wider, and the count stood on them. The box has the room to the right.
const COUNT_WORDS_AT: [i32; 4] = [143, 70, 100, 15];
const COUNT_AT: [i32; 4] = [247, 70, 43, 15];

/// In characters.
const LONGEST: usize = 100;
/// How many lines of them the field shows.
const LINES: f32 = 3.0;

/// The item whose box is open.
#[derive(Resource, Default)]
struct GlobalChat(Option<UseItemRequest>);

#[derive(Component)]
struct GlobalChatBox;

#[derive(Component)]
struct LineField;

/// How many of the item there still are.
#[derive(Component)]
struct Left;

#[derive(Component)]
struct SendButton;

/// A box that is open stays with the item that opened it.
fn open_by_use(
    mut uses: MessageReader<UseItemRequest>,
    tables: Res<Tables>,
    mut chat: ResMut<GlobalChat>,
) {
    for used in uses.read() {
        let row = tables.item_data.get(&(used.ref_id as i32));
        if row.and_then(|row| row.type_ids()) == Some(GLOBAL_CHAT) {
            chat.0.get_or_insert(*used);
        }
    }
}

/// Have the box on the screen as long as it is open. While the file of its layout is loading it
/// is tried again each frame.
fn sync_box(
    chat: Res<GlobalChat>,
    drawn: Query<Entity, With<GlobalChatBox>>,
    mut boxes: MessageBoxes,
    mut focus: ResMut<InputFocus>,
) {
    if chat.0.is_none() {
        for entity in &drawn {
            boxes.commands.entity(entity).despawn();
        }
        return;
    }
    if !drawn.is_empty() {
        return;
    }
    let Some(mut controls) = boxes.controls_in(FILE, SECTION, &[SEND, CANCEL, COUNT, FIELD]) else {
        return;
    };
    place(&mut controls, COUNT_WORDS, COUNT_WORDS_AT);
    place(&mut controls, COUNT, COUNT_AT);
    let root = (
        GlobalChatBox,
        Name::from("Global Chat"),
        DespawnOnExit(SceneState::GameWorld),
    );
    let Some(opened) = boxes.open(root, SIZE, TITLE) else {
        return;
    };
    let drawn = boxes.draw(&opened, 0.0, &controls, |id| id != GROUND);
    let [send, cancel, line] = [SEND, CANCEL, FIELD].map(|id| drawn.by_id[&id]);
    let mut button = boxes.commands.entity(send);
    button.insert(SendButton).observe(on_send);
    boxes.commands.entity(cancel).observe(on_cancel);
    boxes.answers(&opened, send, cancel);
    if let Some(&left) = drawn.text_by_id.get(&COUNT) {
        boxes.commands.entity(left).insert(Left);
    }
    let mut field = boxes.field(line, "", LONGEST, Justify::Left);
    field
        .entry::<EditableText>()
        .and_modify(|mut line| line.visible_lines = Some(LINES));
    let field = field.insert(LineField).id();
    focus.set(field, FocusCause::Navigated);
}

/// Without any of the item left nothing can be sent.
fn count_left(
    chat: Res<GlobalChat>,
    bags: Query<&Inventory, With<Player>>,
    mut texts: Query<&mut Text, With<Left>>,
    buttons: Query<(Entity, Has<InteractionDisabled>), With<SendButton>>,
    mut commands: Commands,
) {
    let (Some(used), Ok(bag)) = (chat.0, bags.single()) else {
        return;
    };
    let left = used
        .item(bag)
        .map_or(0, |item| stack_count(item).unwrap_or(1));
    for mut text in &mut texts {
        text.set_if_neq(Text(left.to_string()));
    }
    for (button, is_off) in &buttons {
        if left == 0 && !is_off {
            commands.entity(button).insert(InteractionDisabled);
        } else if left > 0 && is_off {
            commands.entity(button).remove::<InteractionDisabled>();
        }
    }
}

/// The box stays open for the next line.
fn on_send(
    _: On<Activate>,
    chat: Res<GlobalChat>,
    bags: Query<&Inventory, With<Player>>,
    mut fields: Query<(Entity, &mut EditableText), With<LineField>>,
    tables: Res<Tables>,
    mut uses: ItemUses,
    mut focus: ResMut<InputFocus>,
) {
    let (Some(used), Ok(bag), Ok((field, mut line))) = (chat.0, bags.single(), fields.single_mut())
    else {
        return;
    };
    // The click on the button took the keys away from the field.
    focus.set(field, FocusCause::Navigated);
    let Some(item) = used.item(bag) else {
        return;
    };
    let name = line.value().to_string();
    if name.is_empty() {
        let (key, english) = NOTHING_WRITTEN;
        uses.log.tell(tables.ui_strings.get_or(key, english));
        return;
    }
    let (t1, t2, t3, t4) = GLOBAL_CHAT;
    let request = ItemUseRequest::WithName {
        slot: item.slot,
        type_id: pack_type_id(t1, t2, t3, t4),
        name,
    };
    if uses.send(item.ref_id, request) {
        for edit in [TextEdit::SelectAll, TextEdit::Delete] {
            line.queue_edit(edit);
        }
    }
}

fn on_cancel(_: On<Activate>, mut chat: ResMut<GlobalChat>) {
    chat.0 = None;
}

fn close(mut chat: ResMut<GlobalChat>) {
    chat.0 = None;
}

pub struct GlobalChatPlugin;

impl Plugin for GlobalChatPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GlobalChat>()
            .add_systems(OnExit(SceneState::GameWorld), close)
            .add_systems(
                Update,
                (open_by_use, sync_box, count_left)
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::config::tests::example_config;
    use crate::plugins::cos::ActiveCosList;
    use crate::plugins::error_text::Refusal;
    use crate::plugins::hud::cos_command::CosBarSubject;
    use crate::plugins::hud::item_waits::ItemWaits;
    use crate::plugins::hud::message_box::testing::{
        box_app, control, file_comes_in, text_on, type_into,
    };
    use crate::plugins::hud::store::ui::testing::stack;
    use crate::plugins::hud::system_message::model::SystemMessageLog;
    use crate::plugins::hud::underbar::cast::{dispatch_item_use, ItemUseGate};
    use crate::plugins::textdata::ClientItemData;
    use crate::plugins::world_origin::WorldOrigin;

    const REF_ID: u32 = 3851;

    /// A player that has two of the item and has just used it.
    fn opened() -> App {
        let mut row = vec![String::from("0"); 161];
        let (t1, t2, t3, t4) = GLOBAL_CHAT;
        for (column, id) in (9..).zip([t1, t2, t3, t4]) {
            row[column] = id.to_string();
        }
        let items = ItemData([(REF_ID as i32, test_row(row))].into());
        let mut app = box_app();
        app.insert_resource(Tables {
            item_data: ClientItemData::from_data(items),
            ..default()
        })
        .insert_resource(example_config())
        .init_resource::<ActiveCosList>()
        .init_resource::<CosBarSubject>()
        .init_resource::<GlobalChat>()
        .init_resource::<ItemUseGate>()
        .init_resource::<ItemWaits>()
        .init_resource::<SystemMessageLog>()
        .init_resource::<Time>()
        .init_resource::<WorldOrigin>()
        .add_message::<Refusal>()
        .add_message::<UseItemRequest>()
        .add_systems(
            Update,
            (dispatch_item_use, open_by_use, sync_box, count_left).chain(),
        );
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut bag = Inventory {
            slots: vec![None; 45],
            ..default()
        };
        bag.slots[13] = Some(stack(REF_ID, 2));
        let world = app.world_mut();
        world.spawn((connection, AgentConnection));
        world.spawn((Player, bag));
        world.write_message(UseItemRequest {
            ref_id: REF_ID,
            slot: None,
            target_slot: None,
        });
        app.update();
        file_comes_in(&mut app, FILE, SECTION, [SEND, CANCEL, COUNT, FIELD]);
        app
    }

    /// Presses the control `id` and gives what the server gets.
    fn press(app: &mut App, id: i32) -> Vec<(u16, Vec<u8>)> {
        let entity = control(app.world_mut(), id).expect("a button");
        app.world_mut().trigger(Activate { entity });
        app.update();
        let mut servers = app.world_mut().query::<&SilkroadConnection>();
        let server = servers.single(app.world()).expect("one server");
        server.queued()
    }

    /// Nothing goes out when the item is used, nor for an empty line. After a line the box
    /// stays, and its field is empty and has the keys.
    #[test]
    fn each_line_uses_one_of_the_item() {
        let mut app = opened();
        assert_eq!(press(&mut app, SEND), []);
        let told = app.world().resource::<SystemMessageLog>().iter().count();
        assert_eq!(told, 1);

        type_into::<LineField>(&mut app, "Hi");
        app.world_mut().resource_mut::<InputFocus>().clear();
        let line = b"\x0d\xec\x29\x02\0Hi".to_vec();
        assert_eq!(press(&mut app, SEND), [(0x704C, line)]);
        let world = app.world_mut();
        let mut fields = world.query_filtered::<(Entity, &EditableText), With<LineField>>();
        let (field, line) = fields.single(world).expect("the box is open");
        let emptied = [TextEdit::SelectAll, TextEdit::Delete];
        assert!(line.pending_edits.ends_with(&emptied));
        assert_eq!(world.resource::<InputFocus>().get(), Some(field));
    }

    #[test]
    fn without_the_item_nothing_is_sent() {
        let mut app = opened();
        assert_eq!(text_on(app.world_mut(), COUNT).as_deref(), Some("2"));

        let world = app.world_mut();
        let mut bags = world.query::<&mut Inventory>();
        bags.single_mut(world).expect("one bag").slots[13] = None;
        app.update();
        let world = app.world_mut();
        assert_eq!(text_on(world, COUNT).as_deref(), Some("0"));
        let button = control(world, SEND).expect("a button");
        assert!(world.entity(button).contains::<InteractionDisabled>());
        type_into::<LineField>(&mut app, "Hi");
        assert_eq!(press(&mut app, SEND), []);

        press(&mut app, CANCEL);
        assert_eq!(control(app.world_mut(), SEND), None);
    }
}
