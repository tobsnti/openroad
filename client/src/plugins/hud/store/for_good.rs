//! The question before the player sells something that no store gives back.
//!
//! The original asks it for what lies in the player's own bag, and only then how many. The goods in
//! the bag of a transport go without it `[F OpenVSRO, e404152d5: CIFStoreForPackage]`.

use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui_widgets::Activate;

use super::ui::{QuantityModal, QuantityPrompt};
use crate::plugins::hud::message_box::{place, MessageBoxes};
use crate::scenes::SceneState;

const SECTION: &str = "MsgBoxSimple";
/// The original makes the box wider for longer words. Here they take a second line.
const SIZE: (f32, f32) = (360.0, 151.0);

// Its controls, by their `ID`.
const WORDS: i32 = 251;
const YES: i32 = 252;
const NO: i32 = 253;
const SHOWN: [i32; 3] = [WORDS, YES, NO];

/// The sale that waits for a yes.
#[derive(Resource, Default)]
pub struct SaleForGood(pub Option<QuantityPrompt>);

#[derive(Component)]
pub struct ForGoodBox;

pub fn draw_question(
    sale: Res<SaleForGood>,
    drawn: Query<Entity, With<ForGoodBox>>,
    mut boxes: MessageBoxes,
) {
    if sale.is_changed() {
        for old in &drawn {
            boxes.commands.entity(old).despawn();
        }
    } else if !drawn.is_empty() {
        return;
    }
    if sale.0.is_none() {
        return;
    }
    let Some(mut controls) = boxes.controls(SECTION, &SHOWN) else {
        return;
    };
    place(&mut controls, WORDS, [30, 65, 300, 29]);
    place(&mut controls, YES, [99, 114, 76, 24]);
    place(&mut controls, NO, [185, 114, 76, 24]);

    let gone_with = DespawnOnExit(SceneState::GameWorld);
    let root = (ForGoodBox, gone_with, Name::from("Sale For Good"));
    let title = ("UIIT_STT_CONFIRM_BOX", "Confirmation window");
    let Some(asked) = boxes.open(root, SIZE, title) else {
        return;
    };
    let drawn = boxes.draw(&asked, 0.0, &controls, |id| SHOWN.contains(&id));
    let words = boxes.word((
        "UIIT_MSG_CANNOT_BUYBACK_ITEM_SELL",
        "This item is not available for repurchase. Are you sure you want to sell the item?",
    ));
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

fn on_yes(_: On<Activate>, mut sale: ResMut<SaleForGood>, mut modal: ResMut<QuantityModal>) {
    if let Some(prompt) = sale.0.take() {
        modal.prompt = Some(prompt);
    }
}

fn on_no(_: On<Activate>, mut sale: ResMut<SaleForGood>) {
    sale.0 = None;
}

#[cfg(test)]
mod tests {
    use bevy::picking::hover::Hovered;

    use super::*;
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes, text_on};
    use crate::plugins::hud::store::goods::GoodsPrices;
    use crate::plugins::hud::store::ui::testing::{drop_slot_13, store_of, tables};
    use crate::plugins::hud::store::ui::{sell_drop_on_store, StoreWindowRoot};

    /// Garlic is of an event. The box for how many comes at once for a potion, and for garlic only
    /// after a yes.
    #[test]
    fn what_no_store_gives_back_is_asked_about_first() {
        const POTION: &str = "ITEM_ETC_HP_POTION_01";
        const GARLIC: &str = "ITEM_ETC_E051003_GARLIC";
        for (item, answer, is_sold) in [
            (POTION, None, true),
            (GARLIC, None, false),
            (GARLIC, Some(YES), true),
            (GARLIC, Some(NO), false),
        ] {
            let mut app = box_app();
            app.insert_resource(store_of(7))
                .insert_resource(tables(item, 3))
                .init_resource::<GoodsPrices>()
                .init_resource::<SaleForGood>()
                .add_systems(Update, draw_question);
            app.world_mut().spawn((StoreWindowRoot, Hovered(true)));
            drop_slot_13(app.world_mut(), sell_drop_on_store);
            app.update();
            if item == GARLIC {
                file_comes(&mut app, SECTION, SHOWN);
                let words = text_on(app.world_mut(), WORDS).expect("the question");
                assert!(words.starts_with("This item is not available for repurchase."));
            }
            if let Some(answer) = answer {
                let entity = control(app.world_mut(), answer).expect("the box is drawn");
                app.world_mut().trigger(Activate { entity });
                app.update();
                assert_eq!(control(app.world_mut(), answer), None, "the box is gone");
            }
            let asks = &app.world().resource::<QuantityModal>().prompt;
            assert_eq!(asks.is_some(), is_sold, "{item}, answer {answer:?}");
        }
    }
}
