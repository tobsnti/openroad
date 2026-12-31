//! The question before an item gives the bag or the storage more slots, a yes/no box of the
//! original `[F OpenVSRO, e404152d5]`. Using the item opens it, and only a yes uses it.

use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui_widgets::Activate;
use packets::agent::prelude::ItemUseRequest;

use crate::plugins::hud::message_box::{place, MessageBoxes};
use crate::plugins::hud::underbar::cast::{pack_type_id, ItemUses, UseItemRequest};
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// The type ids of the items.
pub const MORE_ROOM: (u32, u32, u32, u32) = (3, 3, 13, 17);

/// The `Param2` of the item that is for the bag. The one for the storage has 1 `[V PK2]`.
const FOR_BAG: i64 = 0;

const SECTION: &str = "MsgBoxSimple";
const SIZE: (f32, f32) = (400.0, 144.0);
const TITLE: (&str, &str) = ("UIIT_STT_CONFIRM_BOX", "Confirmation window");
const MORE_BAG: (&str, &str) = (
    "UIIT_STT_STORAGE_EXPANSION_INVENTORY_ADDITION_ITEM_USE",
    "Inventory will be expended to 32 rooms permanently. Do you want to use it now?",
);
const MORE_STORAGE: (&str, &str) = (
    "UIIT_STT_STORAGE_EXPANSION_WAREHOUSE_ADDITION_ITEM_USE",
    "Personal Storage will be expended to 30 rooms permanently. Do you want to use it now?",
);

// The controls of the section, by their `ID`.
const WORDS: i32 = 251;
const YES: i32 = 252;
const NO: i32 = 253;
const SHOWN: [i32; 3] = [WORDS, YES, NO];

/// The item that waits for a yes.
#[derive(Resource, Default)]
struct Question(Option<UseItemRequest>);

#[derive(Component)]
struct QuestionBox;

/// A box that is open stays with the item that opened it.
fn open_by_use(
    mut uses: MessageReader<UseItemRequest>,
    tables: Res<Tables>,
    mut question: ResMut<Question>,
) {
    for used in uses.read() {
        let row = tables.item_data.get(&(used.ref_id as i32));
        if row.and_then(|row| row.type_ids()) == Some(MORE_ROOM) {
            question.0.get_or_insert(*used);
        }
    }
}

/// Have the box on the screen as long as it is open. While the file of its layout is loading it
/// is tried again each frame.
fn sync_box(
    question: Res<Question>,
    drawn: Query<Entity, With<QuestionBox>>,
    mut boxes: MessageBoxes,
) {
    let Some(used) = question.0 else {
        for entity in &drawn {
            boxes.commands.entity(entity).despawn();
        }
        return;
    };
    if !drawn.is_empty() {
        return;
    }
    let Some(mut controls) = boxes.controls(SECTION, &SHOWN) else {
        return;
    };
    place(&mut controls, WORDS, [30, 60, 340, 29]);
    place(&mut controls, YES, [119, 107, 76, 24]);
    place(&mut controls, NO, [205, 107, 76, 24]);
    let root = (
        QuestionBox,
        Name::from("Storage Room Question"),
        DespawnOnExit(SceneState::GameWorld),
    );
    let Some(asked) = boxes.open(root, SIZE, TITLE) else {
        return;
    };
    let drawn = boxes.draw(&asked, 0.0, &controls, |id| SHOWN.contains(&id));
    let row = boxes.tables.item_data.get(&(used.ref_id as i32));
    let is_for_bag = row.and_then(|row| row.param(2)) == Some(FOR_BAG);
    let words = boxes.word(if is_for_bag { MORE_BAG } else { MORE_STORAGE });
    boxes.write(&drawn, WORDS, words);
    if let Some(&text) = drawn.text_by_id.get(&WORDS) {
        let lines = (TextLayout::justify(Justify::Center), LineHeight::default());
        boxes.commands.entity(text).insert(lines);
    }
    let [yes, no] = [YES, NO].map(|id| drawn.by_id[&id]);
    boxes.button(yes, "ifcommon/com_button").observe(on_yes);
    boxes.button(no, "ifcommon/com_button").observe(on_no);
    boxes.answers(&asked, yes, no);
}

fn on_yes(
    _: On<Activate>,
    mut question: ResMut<Question>,
    bags: Query<&Inventory, With<Player>>,
    mut uses: ItemUses,
) {
    let (Some(used), Ok(bag)) = (question.0.take(), bags.single()) else {
        return;
    };
    let Some(item) = used.item(bag) else {
        return;
    };
    let (t1, t2, t3, t4) = MORE_ROOM;
    let request = ItemUseRequest::Simple {
        slot: item.slot,
        type_id: pack_type_id(t1, t2, t3, t4),
    };
    uses.send(item.ref_id, request);
}

fn on_no(_: On<Activate>, mut question: ResMut<Question>) {
    question.0 = None;
}

fn close(mut question: ResMut<Question>) {
    question.0 = None;
}

#[derive(Default)]
pub struct StorageRoomPlugin;

impl Plugin for StorageRoomPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Question>()
            .add_systems(OnExit(SceneState::GameWorld), close)
            .add_systems(
                Update,
                (open_by_use, sync_box)
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::config::tests::example_config;
    use crate::plugins::cos::ActiveCosList;
    use crate::plugins::error_text::Refusal;
    use crate::plugins::hud::cos_command::CosBarSubject;
    use crate::plugins::hud::item_waits::ItemWaits;
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes, text_on};
    use crate::plugins::hud::store::ui::testing::stack;
    use crate::plugins::hud::system_message::model::SystemMessageLog;
    use crate::plugins::hud::underbar::cast::{dispatch_item_use, ItemUseGate};
    use crate::plugins::textdata::ClientItemData;
    use crate::plugins::world_origin::WorldOrigin;

    const REF_ID: u32 = 24366;

    /// A player that has just used the item, whose `Param2` is `param2`, from the slot 13.
    fn asked(param2: &str) -> App {
        let mut row = vec![String::from("0"); 161];
        let (t1, t2, t3, t4) = MORE_ROOM;
        for (column, id) in (9..).zip([t1, t2, t3, t4]) {
            row[column] = id.to_string();
        }
        row[120] = param2.into();
        let items = ItemData([(REF_ID as i32, test_row(row))].into());
        let mut app = box_app();
        app.insert_resource(Tables {
            item_data: ClientItemData::from_data(items),
            ..default()
        })
        .insert_resource(example_config())
        .init_resource::<ActiveCosList>()
        .init_resource::<CosBarSubject>()
        .init_resource::<ItemUseGate>()
        .init_resource::<ItemWaits>()
        .init_resource::<Question>()
        .init_resource::<SystemMessageLog>()
        .init_resource::<Time>()
        .init_resource::<WorldOrigin>()
        .add_message::<Refusal>()
        .add_message::<UseItemRequest>()
        .add_systems(Update, (dispatch_item_use, open_by_use, sync_box).chain());
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut bag = Inventory {
            slots: vec![None; 45],
            ..default()
        };
        bag.slots[13] = Some(stack(REF_ID, 1));
        let world = app.world_mut();
        world.spawn((connection, AgentConnection));
        world.spawn((Player, bag));
        world.write_message(UseItemRequest {
            ref_id: REF_ID,
            slot: Some(13),
            target_slot: None,
        });
        app.update();
        file_comes(&mut app, SECTION, SHOWN);
        app
    }

    fn sent(app: &mut App) -> Vec<(u16, Vec<u8>)> {
        let mut servers = app.world_mut().query::<&SilkroadConnection>();
        let server = servers.single(app.world()).expect("one server");
        server.queued()
    }

    #[test]
    fn only_a_yes_uses_the_item() {
        for (param2, asks, answer, uses) in [
            ("0", "Inventory will be", YES, 1),
            ("1", "Personal Storage will be", YES, 1),
            ("1", "Personal Storage will be", NO, 0),
        ] {
            let mut app = asked(param2);
            assert_eq!(sent(&mut app), []);
            let words = text_on(app.world_mut(), WORDS).expect("the question");
            assert!(words.starts_with(asks), "{words}");

            let entity = control(app.world_mut(), answer).expect("a button");
            app.world_mut().trigger(Activate { entity });
            app.update();
            let used = (0x704C, b"\x0d\xec\x8e".to_vec());
            assert_eq!(sent(&mut app), vec![used; uses]);
            assert_eq!(control(app.world_mut(), answer), None, "the box is gone");
        }
    }
}
