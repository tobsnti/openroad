//! The box in which an apprentice that graduates says what it thinks of its academy. The places
//! are those of `resinfo/ifapprenticeshipjudge.txt` [F OpenVSRO, e404152d5].
//!
//! **Two stated deviations (ADR 0009).** The words stand below their circles, since they are too
//! wide to stand beside them. And the button says that it confirms, as in all our boxes; the
//! original's says that it evaluates.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use super::circles::{spawn_circle, Picked};
use crate::plugins::hud::game_window::spawn_blacksquare;
use crate::plugins::hud::modal_dialog::{Area, BoxBuilder, BoxButton, BoxPlan};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::net::academy::AcademyAction;

const PLAN: BoxPlan = BoxPlan {
    size: (420.0, 174.0),
    title: (10.0, 11.0, 399.0, 12.0),
    title_text: ("UIIT_STT_TC_APPRAISAL_GUARDIAN", "Guardian Evaluation"),
    confirm: (128.0, 132.0, 76.0, 24.0),
    cancel: Some((216.0, 132.0, 76.0, 24.0)),
};
const GROUND: Area = (15.0, 44.0, 391.0, 72.0);
const GROUND_DDJ: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_e.ddj";

/// From the best opinion, which is worth 4, to the worst.
const OPINIONS: [(u8, &str, &str); 5] = [
    (
        4,
        "UIIT_STT_TC_APPRAISAL_VERY_SATISFACTION",
        "Very satisfied",
    ),
    (3, "UIIT_STT_TC_APPRAISAL_SATISFACTION", "Satisfied"),
    (2, "UIIT_STT_TC_APPRAISAL_NORMAL", "Average"),
    (1, "UIIT_STT_TC_APPRAISAL_DESPAIR", "Disappointed"),
    (0, "UIIT_STT_TC_APPRAISAL_VERY_DESPAIR", "Very disappointed"),
];
const SATISFIED: u8 = 3;

/// The first circle and its words, and how far it is to the next.
const CIRCLE: Area = (46.0, 56.0, 16.0, 16.0);
const WORDS: Area = (15.0, 77.0, 78.0, 28.0);
const STEP: f32 = 78.0;

#[derive(Component)]
pub struct AppraisalBox;

pub fn open_appraisal(boxes: &BoxBuilder, commands: &mut Commands) {
    let root = (AppraisalBox, Picked(SATISFIED));
    boxes.open(commands, root, &PLAN, on_button, |plate| {
        plate.spawn(boxes.art(GROUND, GROUND_DDJ));
        spawn_blacksquare(plate, &boxes.asset_server, GROUND, hud_scale());
        for (place, (opinion, key, english)) in OPINIONS.into_iter().enumerate() {
            let across = |(x, y, width, height): Area| (x + STEP * place as f32, y, width, height);
            spawn_circle(plate, boxes, across(CIRCLE), opinion);
            let words = boxes.text(key, english);
            plate.spawn(boxes.label(across(WORDS), words, Color::WHITE, Justify::Center));
        }
    });
}

/// The apprentice graduates, or stays.
fn on_button(
    press: On<Activate>,
    (buttons, boxes): (Query<&BoxButton>, Query<&Picked, With<AppraisalBox>>),
    mut actions: MessageWriter<AcademyAction>,
    mut commands: Commands,
) {
    let Ok(&BoxButton { root, confirms }) = buttons.get(press.entity) else {
        return;
    };
    if let (true, Ok(opinion)) = (confirms, boxes.get(root)) {
        actions.write(AcademyAction::Graduate(opinion.0));
    }
    commands.entity(root).despawn();
}
