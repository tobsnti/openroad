//! The question before the player sells something that no store gives back.
//!
//! The original asks it for what lies in the player's own bag, and only then how many. The goods in
//! the bag of a transport go without it `[F OpenVSRO, e404152d5: CIFStoreForPackage]`.

use bevy::prelude::*;
use bevy::text::LineHeight;

use super::model::PendingStoreOp;
use super::ui::{self, QuantityModal, QuantityPrompt};
use crate::net::out::NetOut;
use crate::plugins::hud::message_box::{place, MessageBoxes};
use crate::plugins::hud::yes_no::{Answered, Asker, UiText, YesNo};

pub(in crate::plugins::hud) const SECTION: &str = "MsgBoxSimple";
const HEIGHT: f32 = 151.0;

// Its controls, by their `ID`.
pub(super) const WORDS: i32 = 251;
pub(in crate::plugins::hud) const YES: i32 = 252;
pub(in crate::plugins::hud) const NO: i32 = 253;
pub(in crate::plugins::hud) const SHOWN: [i32; 3] = [WORDS, YES, NO];

const QUESTION: &[UiText] = &[(
    "UIIT_MSG_CANNOT_BUYBACK_ITEM_SELL",
    "This item is not available for repurchase. Are you sure you want to sell the item?",
)];

/// The sale that waits for a yes.
#[derive(Resource, Default)]
pub struct SaleForGood {
    pub prompt: Option<QuantityPrompt>,
    /// It is a quick trade: nobody asks how many.
    pub at_once: bool,
}

/// Ask about a sale that comes to wait, and take the question back when the sale goes without an
/// answer. After a yes the box for how many comes, after a no the sale is gone.
pub fn ask_first(
    mut sale: ResMut<SaleForGood>,
    mut question: ResMut<YesNo>,
    mut answers: MessageReader<Answered>,
    mut modal: ResMut<QuantityModal>,
    mut pending: ResMut<PendingStoreOp>,
    out: NetOut,
) {
    if sale.is_changed() {
        if sale.prompt.is_some() {
            question.ask(Asker::SaleForGood, QUESTION);
        } else {
            question.withdraw(Asker::SaleForGood);
        }
    }
    for answer in answers.read() {
        if answer.asker != Asker::SaleForGood {
            continue;
        }
        let Some(prompt) = sale.prompt.take().filter(|_| answer.yes) else {
            continue;
        };
        if sale.at_once {
            let all = prompt.max;
            ui::trade(prompt, all, &out, &mut pending);
        } else {
            modal.prompt = Some(prompt);
        }
    }
}

/// The box of `root` with these `rows` of words, a yes and a no: the two buttons, or `None` until
/// its file has come. It has room for two lines. For the questions that still draw a box of their
/// own; a new one asks [`YesNo`].
pub(in crate::plugins::hud) fn ask(
    boxes: &mut MessageBoxes,
    root: impl Bundle,
    width: i32,
    rows: &[(&str, &str)],
) -> Option<[Entity; 2]> {
    let mut controls = boxes.controls(SECTION, &SHOWN)?;
    let middle = width / 2;
    place(&mut controls, WORDS, [30, 65, width - 60, 29]);
    place(&mut controls, YES, [middle - 81, 114, 76, 24]);
    place(&mut controls, NO, [middle + 5, 114, 76, 24]);

    let title = ("UIIT_STT_CONFIRM_BOX", "Confirmation window");
    let asked = boxes.open(root, (width as f32, HEIGHT), title)?;
    let drawn = boxes.draw(&asked, 0.0, &controls, |id| SHOWN.contains(&id));
    let words: Vec<_> = rows.iter().map(|&row| boxes.word(row)).collect();
    boxes.write(&drawn, WORDS, words.join("\n"));
    if let Some(&text) = drawn.text_by_id.get(&WORDS) {
        let lines = (TextLayout::justify(Justify::Center), LineHeight::default());
        boxes.commands.entity(text).insert(lines);
    }
    let [yes, no] = [YES, NO].map(|id| drawn.by_id[&id]);
    for button in [yes, no] {
        boxes.button(button, "ifcommon/com_button");
    }
    boxes.answers(&asked, yes, no);
    Some([yes, no])
}

#[cfg(test)]
mod tests {
    use bevy::picking::hover::Hovered;
    use bevy::ui_widgets::Activate;
    use packets::agent::prelude::{InventoryOperationRequest, StoreSellRequest};

    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::{queued, sent_by};
    use crate::plugins::hud::message_box::testing::{box_app, control, text_on};
    use crate::plugins::hud::npc_dialog::taxes::test::say_rate;
    use crate::plugins::hud::store::goods::GoodsPrices;
    use crate::plugins::hud::store::ui::testing::{drop_slot_13, store_of, tables};
    use crate::plugins::hud::store::ui::{sell_drop_on_store, StoreWindowRoot, Trade};
    use crate::plugins::hud::yes_no::testing::{file_comes, the_box, NO, WORDS, YES};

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
                .init_resource::<PendingStoreOp>()
                .init_resource::<SaleForGood>()
                .add_systems(Update, ask_first);
            the_box(&mut app);
            app.world_mut().spawn((StoreWindowRoot, Hovered(true)));
            say_rate(app.world_mut(), 0);
            drop_slot_13(app.world_mut(), sell_drop_on_store);
            app.update();
            if item == GARLIC {
                file_comes(&mut app);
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
    /// After the yes to a quick trade all of it goes, and nobody asks how many.
    #[test]
    fn a_quick_sale_goes_out_with_the_yes() {
        let (slot, npc_id) = (13, 7);
        let mut app = box_app();
        let (connection, _peer) = SilkroadConnection::loopback();
        app.world_mut().spawn((connection, AgentConnection));
        app.init_resource::<QuantityModal>()
            .init_resource::<PendingStoreOp>()
            .insert_resource(SaleForGood {
                prompt: Some(QuantityPrompt {
                    trade: Trade::Sell { slot },
                    ref_id: 7,
                    name: String::new(),
                    prices: Vec::new(),
                    tax: 0,
                    max: 5,
                    npc_id,
                }),
                at_once: true,
            })
            .add_systems(Update, ask_first);
        the_box(&mut app);
        app.update();
        file_comes(&mut app);

        let world = app.world_mut();
        let entity = control(world, YES).expect("the box is drawn");
        world.trigger(Activate { entity });
        app.update();
        let world = app.world_mut();
        assert!(world.resource::<QuantityModal>().prompt.is_none());
        let want = sent_by(move |out: NetOut| {
            out.send(InventoryOperationRequest::Sell(StoreSellRequest {
                slot,
                quantity: 5,
                npc_unique_id: npc_id,
            }));
        });
        assert_eq!(queued::<AgentConnection>(world), want);
    }
}
