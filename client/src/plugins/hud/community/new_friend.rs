//! The box that tells a player who has become a friend, `CIFMessageBox` (1, 360x151).
//!
//! Its layout is in no file: [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use packets::agent::friend::FriendUpdate;

use crate::plugins::hud::community::page::LABEL_COLOR;
use crate::plugins::hud::modal_dialog::{close_box, Area, BoxBuilder, BoxPlan};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::system_message::model::format_template;

const PLAN: BoxPlan = BoxPlan {
    size: (360.0, 151.0),
    title: (10.0, 11.0, 340.0, 12.0),
    title_text: ("UIIT_STT_CONFIRM_BOX", "Confirmation window"),
    confirm: (141.0, 114.0, 76.0, 24.0),
    cancel: None,
};
const WHO: Area = (8.0, 49.0, 343.0, 12.0);
const WHAT: Area = (25.0, 78.0, 308.0, 12.0);

/// 0x3B07 has put somebody new on the list.
pub fn on_new_friend(
    mut updates: MessageReader<FriendUpdate>,
    vitals: Res<PlayerVitals>,
    boxes: BoxBuilder,
    mut commands: Commands,
) {
    for update in updates.read() {
        let FriendUpdate::Added { name, .. } = update else {
            continue;
        };
        let who = boxes.text("UIIT_MSG_YOUNME", "[%s]and [%s]'s");
        let who = format_template(&who, &[name, &vitals.name]);
        let what = boxes.text(
            "UIIT_MSG_FRIEND_CONCLUSION",
            "The proposal to make friends was accepted.",
        );
        let root = Name::from("New Friend");
        boxes.open(&mut commands, root, &PLAN, close_box, |plate| {
            plate.spawn(boxes.label(WHO, who, LABEL_COLOR, Justify::Center));
            plate.spawn(boxes.label(WHAT, what, Color::WHITE, Justify::Center));
        });
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::hud::modal_dialog::{box_app, press, BoxButton};

    #[test]
    fn a_new_friend_is_told_with_both_names() {
        let mut app = box_app();
        app.insert_resource(PlayerVitals {
            name: "Ahri".into(),
            ..default()
        })
        .add_message::<FriendUpdate>()
        .add_systems(Update, on_new_friend);
        app.world_mut().write_message(FriendUpdate::Added {
            char_id: 2,
            name: "Bex".into(),
            char_model: 1907,
        });
        app.update();

        let world = app.world_mut();
        let mut texts = world.query::<&Text>();
        assert!(texts.iter(world).any(|text| text.0 == "[Bex]and [Ahri]'s"));
        press(world, true);
        let mut buttons = world.query::<&BoxButton>();
        assert_eq!(buttons.iter(world).count(), 0);
    }
}
