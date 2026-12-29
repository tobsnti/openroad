//! Whether a buff that would go on through a death is to end `[F OpenVSRO, e404152d5]`.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use super::end_request;
use crate::net::out::NetOut;
use crate::plugins::hud::message_box::MessageBoxes;
use crate::plugins::hud::store::for_good;
use crate::scenes::SceneState;

/// Wide enough for each row on a line of its own.
const WIDTH: i32 = 400;
const ROWS: [(&str, &str); 2] = [
    (
        "UIIT_MSG_QUESTION_SILKMALL_ITEM_USE_CANCLE_1",
        "Will you cancel the use of the selected item?",
    ),
    (
        "UIIT_MSG_QUESTION_SILKMALL_ITEM_USE_CANCLE_2",
        "If you cancel the use of the selected item, its effect will be lost.",
    ),
];

/// The skill of the buff that the player is asked about.
#[derive(Resource, Default)]
pub(super) struct Question(pub(super) Option<u32>);

#[derive(Component)]
pub(super) struct QuestionBox;

pub(super) fn draw(
    question: Res<Question>,
    drawn: Query<Entity, With<QuestionBox>>,
    mut boxes: MessageBoxes,
) {
    if question.0.is_none() {
        for old in &drawn {
            boxes.commands.entity(old).despawn();
        }
        return;
    }
    if !drawn.is_empty() {
        return;
    }
    let gone_with = DespawnOnExit(SceneState::GameWorld);
    let root = (QuestionBox, gone_with, Name::from("Buff Question"));
    let Some([yes, no]) = for_good::ask(&mut boxes, root, WIDTH, &ROWS) else {
        return;
    };
    boxes.commands.entity(yes).observe(on_yes);
    boxes.commands.entity(no).observe(on_no);
}

fn on_yes(_: On<Activate>, mut question: ResMut<Question>, out: NetOut) {
    if let Some(skill) = question.0.take() {
        out.send(end_request(skill, None));
    }
}

fn on_no(_: On<Activate>, mut question: ResMut<Question>) {
    question.0 = None;
}
