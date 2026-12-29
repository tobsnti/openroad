//! What the player is told in a box of its own, which stands until it is confirmed: the original's
//! `CIFMessageBox` with one button `[F OpenVSRO, e404152d5]`.

use std::collections::VecDeque;

use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui_widgets::Activate;

use crate::assets::resinfo::interface_text::Value;
use crate::plugins::hud::message_box::{change, place, MessageBoxes};
use crate::scenes::SceneState;

const SECTION: &str = "MsgBoxSimple";
/// The original makes the box wider for longer words. Here they take a second line.
const SIZE: (f32, f32) = (360.0, 151.0);

// Its controls, by their `ID`.
const WORDS: i32 = 251;
const CONFIRM: i32 = 252;
const SHOWN: [i32; 2] = [WORDS, CONFIRM];

/// The titles of the original's boxes, with their English.
pub const ALARM: (&str, &str) = ("UIIT_STT_EVENTGUIDE", "Alarm");
pub const CONFIRMATION: (&str, &str) = ("UIIT_STT_CONFIRM_BOX", "Confirmation window");

/// Tells the player `text` in a box with this title.
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct Alarm {
    pub title: (&'static str, &'static str),
    pub text: String,
}

/// What the player has still to be told. **Ours**: one box waits for the other, where the original
/// lays them on top of each other.
#[derive(Resource, Default)]
pub struct Alarms(VecDeque<Alarm>);

#[derive(Component)]
pub struct AlarmBox;

pub fn draw_alarm(
    mut reader: MessageReader<Alarm>,
    mut alarms: ResMut<Alarms>,
    drawn: Query<(), With<AlarmBox>>,
    mut boxes: MessageBoxes,
) {
    alarms.0.extend(reader.read().cloned());
    if !drawn.is_empty() {
        return;
    }
    let Some(alarm) = alarms.0.front() else {
        return;
    };
    let Some(mut controls) = boxes.controls(SECTION, &SHOWN) else {
        return;
    };
    place(&mut controls, WORDS, [30, 65, 300, 29]);
    place(&mut controls, CONFIRM, [142, 114, 76, 24]);
    let confirm = Value::Str("UIIT_CTL_CONFIRM".into());
    change(&mut controls, CONFIRM, "Text", confirm);

    let gone_with = DespawnOnExit(SceneState::GameWorld);
    let root = (AlarmBox, gone_with, Name::from("Alarm"));
    let Some(told) = boxes.open(root, SIZE, alarm.title) else {
        return;
    };
    let drawn = boxes.draw(&told, 0.0, &controls, |id| SHOWN.contains(&id));
    boxes.write(&drawn, WORDS, alarm.text.clone());
    if let Some(&text) = drawn.text_by_id.get(&WORDS) {
        let lines = (TextLayout::justify(Justify::Center), LineHeight::default());
        boxes.commands.entity(text).insert(lines);
    }
    let confirm = drawn.by_id[&CONFIRM];
    boxes
        .button(confirm, "ifcommon/com_button")
        .observe(on_confirm);
    boxes.answers(&told, confirm, confirm);
    alarms.0.pop_front();
}

fn on_confirm(_: On<Activate>, drawn: Query<Entity, With<AlarmBox>>, mut commands: Commands) {
    for told in &drawn {
        commands.entity(told).despawn();
    }
}

/// Who leaves the game is told nothing of it at the next login.
pub fn forget_alarms(mut alarms: ResMut<Alarms>) {
    alarms.0.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes, text_on};

    #[test]
    fn one_alarm_waits_until_the_other_is_confirmed() {
        let mut app = box_app();
        app.add_message::<Alarm>()
            .init_resource::<Alarms>()
            .add_systems(Update, draw_alarm);
        for text in ["Won the war", "Lost the war"] {
            app.world_mut().write_message(Alarm {
                title: ALARM,
                text: text.into(),
            });
        }
        app.update();
        file_comes(&mut app, SECTION, SHOWN);
        for text in ["Won the war", "Lost the war"] {
            let told = text_on(app.world_mut(), WORDS);
            assert_eq!(told.as_deref(), Some(text));
            let entity = control(app.world_mut(), CONFIRM).expect("the box is drawn");
            app.world_mut().trigger(Activate { entity });
            app.update();
        }
        assert_eq!(control(app.world_mut(), CONFIRM), None);
    }
}
