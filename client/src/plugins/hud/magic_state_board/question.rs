//! Whether a buff that would go on through a death is to end `[F OpenVSRO, e404152d5]`.

use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui_widgets::Activate;

use super::end_request;
use crate::assets::resinfo::interface_text::Value;
use crate::net::out::NetOut;
use crate::plugins::hud::message_box::{change, place, MessageBoxes};
use crate::plugins::hud::system_message::alarm::CONFIRMATION;
use crate::scenes::SceneState;

const SECTION: &str = "MsgBoxINIF";
const SIZE: (f32, f32) = (308.0, 148.0);

// Its controls, by their `ID`.
const ASKED: i32 = 1;
const WARNING: i32 = 2;
const YES: i32 = 200;
const NO: i32 = 201;
const SHOWN: [i32; 4] = [ASKED, WARNING, YES, NO];

/// The skill of the buff that the player is asked about.
#[derive(Resource, Default)]
pub(super) struct Question(pub(super) Option<u32>);

#[derive(Component)]
pub(super) struct QuestionBox;

/// Ask the question, once the file of the box has come.
pub(super) fn ask(
    question: Res<Question>,
    open: Query<Entity, With<QuestionBox>>,
    mut boxes: MessageBoxes,
) {
    if question.0.is_none() {
        for old in &open {
            boxes.commands.entity(old).despawn();
        }
        return;
    }
    if !open.is_empty() {
        return;
    }
    let Some(mut controls) = boxes.controls(SECTION, &SHOWN) else {
        return;
    };
    for (id, key) in [
        (ASKED, "UIIT_MSG_QUESTION_SILKMALL_ITEM_USE_CANCLE_1"),
        (WARNING, "UIIT_MSG_QUESTION_SILKMALL_ITEM_USE_CANCLE_2"),
    ] {
        change(&mut controls, id, "Text", Value::Str(key.into()));
    }
    // The file has one line for the warning, which is longer than the box is wide.
    place(&mut controls, WARNING, [6, 70, 296, 28]);

    let gone_with = DespawnOnExit(SceneState::GameWorld);
    let root = (QuestionBox, gone_with, Name::from("Buff Question"));
    let Some(asked) = boxes.open(root, SIZE, CONFIRMATION) else {
        return;
    };
    let drawn = boxes.draw(&asked, 0.0, &controls, |id| SHOWN.contains(&id));
    if let Some(&warning) = drawn.text_by_id.get(&WARNING) {
        let lines = (TextLayout::justify(Justify::Center), LineHeight::default());
        boxes.commands.entity(warning).insert(lines);
    }
    let [yes, no] = [YES, NO].map(|id| drawn.by_id[&id]);
    for (button, ends) in [(yes, true), (no, false)] {
        boxes.button(button, "ifcommon/com_button").observe(
            move |_: On<Activate>, mut question: ResMut<Question>, out: NetOut| {
                if let Some(skill) = question.0.take().filter(|_| ends) {
                    out.send(end_request(skill, None));
                }
            },
        );
    }
    boxes.answers(&asked, yes, no);
}
