//! The box in which the player writes a line for all players, the original's `CIFWholeChat`
//! `[F OpenVSRO, e404152d5: CIFWholeChat]`. Using the item opens it, and each line that is sent
//! uses one of them up.

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;
use packets::agent::prelude::ItemUseRequest;

use crate::plugins::hud::message_box::MessageBoxes;
use crate::plugins::hud::system_message::model::SystemMessageLog;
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
const NOTHING_WRITTEN: (&str, &str) = (
    "UIIT_STT_WHOLECHAT_INPUTMSG",
    "Send your message to all players",
);

// The controls of the file, by their `ID`. The ground is the one of every box.
const GROUND: i32 = 1;
const SEND: i32 = 31;
const CANCEL: i32 = 32;
const COUNT: i32 = 35;
const FIELD: i32 = 36;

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
    let Some(controls) = boxes.controls_in(FILE, SECTION, &[SEND, CANCEL, COUNT, FIELD]) else {
        return;
    };
    let root = (GlobalChatBox, Name::from("Global Chat"));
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
    let item = used.item(bag);
    let left = item.map_or(0, |item| stack_count(item).unwrap_or(1));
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
    mut log: ResMut<SystemMessageLog>,
    mut focus: ResMut<InputFocus>,
    mut uses: ItemUses,
) {
    todo!("WIP: see tausch-notizen 2g44")
}

fn on_cancel(_: On<Activate>, mut chat: ResMut<GlobalChat>) {
    chat.0 = None;
}
