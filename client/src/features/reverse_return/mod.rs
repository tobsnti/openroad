//! Where the reverse return scroll is to take its reader, asked in a box of the original's
//! `CIFMessageBox` [F OpenVSRO, e404152d5: CIFMessageBox, CGInterface::OnMessageBoxResult].
//! Using the scroll opens the box; one button names the place where the character last
//! returned from, one the place where it died, and the third cancels. The scroll is used
//! with the number that the server knows the place by, and not before.
//!
//! The original has a fourth button, for a place that the player picks on the world map. The
//! world map has no such mode here, so the box has none.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use crate::plugins::hud::message_box::{place, MessageBoxes};
use crate::plugins::hud::underbar::cast::UseItemRequest;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// The type ids of the scroll.
pub const REVERSE_RETURN: (u32, u32, u32, u32) = (3, 3, 3, 3);

/// What the server knows the places by, behind the item in 0x704C.
const RETURNED_FROM: u8 = 2;
const DIED_AT: u8 = 3;

/// The section of `ifmessagebox.txt` of the plain boxes, and the `ID`s of its controls that the
/// box uses: the question, the first, the second and the cancelling button.
const SECTION: &str = "MsgBoxINIF";
const QUESTION: i32 = 1;
const FIRST: i32 = 200;
const CANCEL: i32 = 201;
const SECOND: i32 = 202;
const SHOWN: [i32; 4] = [QUESTION, FIRST, SECOND, CANCEL];

/// The original draws the box 300 units wide with its buttons one under another, 252 by 24 and 31
/// apart, and moves the controls there. With three of them instead of four it is 31 lower.
const SIZE: (f32, f32) = (300.0, 173.0);
const PLACES: [(i32, [i32; 4]); 4] = [
    (QUESTION, [27, 48, 246, 20]),
    (FIRST, [25, 76, 252, 24]),
    (SECOND, [25, 107, 252, 24]),
    (CANCEL, [25, 138, 252, 24]),
];
const BUTTON_ART: &str = "ifcommon/com_return_button";

const TITLE: (&str, &str) = ("UIIT_STT_CONFIRM_BOX", "Confirmation window");
const WORDS: [(i32, (&str, &str)); 4] = [
    (
        QUESTION,
        (
            "UIIT_MSG_QUESTION_SILKMALL_ITEM_USE_REVERSE_PORTAL",
            "Select the location used by the reverse return scroll.",
        ),
    ),
    (
        FIRST,
        (
            "UIIT_MSG_ITEM_USE_REVERSE_PORTAL_RETRUN_TO_LAST_RETURN",
            "Move to the last recall point.",
        ),
    ),
    (
        SECOND,
        (
            "UIIT_MSG_ITEM_USE_REVERSE_PORTAL_RETRUN_TO_LAST_DEATH",
            "Move to the place where you died.",
        ),
    ),
    (CANCEL, ("UIO_COMMON_CTL_CANCEL", "Cancel")),
];

/// The scroll that the player is asked about: the item that its use named.
#[derive(Clone, Copy)]
struct Scroll {
    ref_id: u32,
    slot: Option<u8>,
}

/// The scroll whose box is open.
#[derive(Resource, Default)]
struct Question(Option<Scroll>);

#[derive(Component)]
struct QuestionBox;

/// The use of a scroll that names no place opens the box. A use that names one is the answer.
fn open_by_use(
    mut uses: MessageReader<UseItemRequest>,
    tables: Res<Tables>,
    mut question: ResMut<Question>,
) {
    for used in uses.read().filter(|used| used.target_slot.is_none()) {
        let row = tables.item_data.get(&(used.ref_id as i32));
        if row.and_then(|row| row.type_ids()) == Some(REVERSE_RETURN) {
            question.0 = Some(Scroll {
                ref_id: used.ref_id,
                slot: used.slot,
            });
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
    if question.0.is_none() {
        for entity in &drawn {
            boxes.commands.entity(entity).despawn();
        }
        return;
    }
    if !drawn.is_empty() {
        return;
    }
    let Some(mut controls) = boxes.controls(SECTION, &SHOWN) else {
        return;
    };
    for (id, rect) in PLACES {
        place(&mut controls, id, rect);
    }
    let root = (
        QuestionBox,
        Name::from("Reverse Return Question"),
        DespawnOnExit(SceneState::GameWorld),
    );
    let Some(asked) = boxes.open(root, SIZE, TITLE) else {
        return;
    };
    let shown = boxes.draw(&asked, 0.0, &controls, |id| SHOWN.contains(&id));
    for (id, (key, english)) in WORDS {
        let words = boxes.tables.ui_strings.get_plain_or(key, english);
        boxes.write(&shown, id, words);
    }
    for (id, named) in [(FIRST, RETURNED_FROM), (SECOND, DIED_AT)] {
        boxes.button(shown.by_id[&id], BUTTON_ART).observe(
            move |_: On<Activate>,
                  mut question: ResMut<Question>,
                  mut uses: MessageWriter<UseItemRequest>| {
                if let Some(Scroll { ref_id, slot }) = question.0.take() {
                    let target_slot = Some(named);
                    uses.write(UseItemRequest {
                        ref_id,
                        slot,
                        target_slot,
                    });
                }
            },
        );
    }
    let cancel = shown.by_id[&CANCEL];
    boxes
        .button(cancel, BUTTON_ART)
        .observe(|_: On<Activate>, mut question: ResMut<Question>| question.0 = None);
    // Enter takes the first place, as it takes the first button of any plain box
    // [F OpenVSRO, e404152d5: CIFMessageBox::HandleMessageBoxKey].
    boxes.answers(&asked, shown.by_id[&FIRST], cancel);
}

fn close(mut question: ResMut<Question>) {
    question.0 = None;
}

#[derive(Default)]
pub struct ReverseReturnPlugin;

impl Plugin for ReverseReturnPlugin {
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
    use crate::plugins::hud::focus::{HudDialog, HudWindow};
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes, text_on};
    use crate::plugins::textdata::ClientItemData;

    const SCROLL: u32 = 3795;
    const POTION: u32 = 4;

    /// The itemdata rows of the scroll and of a potion.
    fn tables() -> Tables {
        let rows = [(SCROLL, REVERSE_RETURN), (POTION, (3, 3, 1, 1))];
        let rows = rows.map(|(ref_id, (t1, t2, t3, t4))| {
            let mut row = vec![String::from("0"); 161];
            for (column, id) in (9..).zip([t1, t2, t3, t4]) {
                row[column] = id.to_string();
            }
            (ref_id as i32, test_row(row))
        });
        Tables {
            item_data: ClientItemData::from_data(ItemData(rows.into())),
            ..default()
        }
    }

    /// The player has used the item `ref_id` from the slot 13 of its bag, naming `target_slot`.
    fn used(ref_id: u32, target_slot: Option<u8>) -> App {
        let mut app = box_app();
        app.insert_resource(tables())
            .init_resource::<Question>()
            .add_message::<UseItemRequest>()
            .add_systems(Update, (open_by_use, sync_box).chain());
        app.world_mut().write_message(UseItemRequest {
            ref_id,
            slot: Some(13),
            target_slot,
        });
        app.update();
        app
    }

    /// The same for the scroll, and the file of the box has come.
    fn asked() -> App {
        let mut app = used(SCROLL, None);
        file_comes(&mut app, SECTION, SHOWN);
        app
    }

    #[test]
    fn using_the_scroll_asks_where_it_is_to_lead() {
        let mut app = asked();
        let world = app.world_mut();
        let ids = [QUESTION, FIRST, SECOND, CANCEL];
        let words = ids.map(|id| text_on(world, id));
        let said = [
            "Select the location used by the reverse return scroll.",
            "Move to the last recall point.",
            "Move to the place where you died.",
            "Cancel",
        ];
        assert_eq!(words, said.map(|words| Some(words.to_owned())));
    }

    /// A button gives the place, which the scroll is used with, and the box is gone; the last
    /// one gives none.
    #[test]
    fn a_button_names_the_place_and_uses_the_scroll() {
        for (button, named) in [(FIRST, Some(2)), (SECOND, Some(3)), (CANCEL, None)] {
            let mut app = asked();
            let world = app.world_mut();
            world.resource_mut::<Messages<UseItemRequest>>().clear();
            let entity = control(world, button).expect("the box is drawn");
            world.trigger(Activate { entity });
            let mut messages = world.resource_mut::<Messages<UseItemRequest>>();
            let sent: Vec<_> = messages
                .drain()
                .map(|request| (request.ref_id, request.slot, request.target_slot))
                .collect();
            let want = named.map(|named| (SCROLL, Some(13), Some(named)));
            assert_eq!(sent, Vec::from_iter(want));
            app.update();
            assert_eq!(control(app.world_mut(), button), None);
        }
    }

    #[test]
    fn enter_takes_the_first_place_and_escape_cancels() {
        let mut app = asked();
        let world = app.world_mut();
        let mut boxes = world.query::<(&HudDialog, &HudWindow)>();
        let (enter, escape) = boxes.single(world).expect("one box");
        let pressed = [enter.confirm_button, escape.close_button].map(Some);
        let buttons = [FIRST, CANCEL].map(|id| control(world, id));
        assert_eq!(pressed, buttons);
    }

    /// Another item opens no box, and neither does a use of the scroll that names a place.
    #[test]
    fn only_a_use_that_names_no_place_opens_the_box() {
        for (ref_id, target_slot) in [(POTION, None), (SCROLL, Some(2))] {
            let app = used(ref_id, target_slot);
            assert!(app.world().resource::<Question>().0.is_none());
        }
    }
}
