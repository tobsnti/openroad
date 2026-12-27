//! What the window asks before the merchant does something. Each question has a file of its own
//! `[F OpenVSRO, e404152d5: CNIFOpenMarketRegistrationPriceMsgBox::SetItem,
//! CNIFOpenMarketRegistrationConfirmationMsgBox::ShowEnterMessage,
//! CNIFOpenMarketRegistrationCancelMsgBox::SetMode, CNIFOpenMarketSearchPriceMsgBox::SetItem]`.

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::text::{EditableText, LineHeight};
use bevy::ui_widgets::Activate;
use packets::agent::consignment::{
    consignment_terms, ConsignmentBuyRequest, ConsignmentOffer, ConsignmentRegisterRequest,
    ConsignmentUnregisterRequest, FoundGood,
};
use sro_layout::tree::{LayoutDoc, LayoutNode, LayoutWindow};

use super::model::{Consignment, Fate, Line, TakeBack, Which};
use super::ui::{button, icon, name};
use crate::assets::twodt::TwoDtAsset;
use crate::net::out::NetOut;
use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::hud::layout::LayoutEntities;
use crate::plugins::hud::message_box::{read_number, MessageBoxes};
use crate::plugins::hud::system_message::model::{format_template, SystemMessageLog};
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

// The numbers of the controls in the files.
const PICTURE: i32 = 10;
const NAME: i32 = 15;
const PRICE: i32 = 16;
const PIECES: i32 = 17;
const WORDS: i32 = 25;
const DEPOSIT: i32 = 26;
const WARNING: i32 = 28;
const TICK: i32 = 30;
/// The ground and the title of the files. Every box has its own.
const LEFT_OUT: [i32; 3] = [2, 22, 20];

const DEPOSIT_COMES_TO: (&str, &str) = (
    "UIIT_MSG_OPEN_MARKET_ENTER",
    "The deposit comes to [%d] Gold.  The deposit for unsold items are not refundable. \
     Will you register the item(s)?",
);
const CAUTION: (&str, &str) = (
    "UIIT_MSG_OPEN_MARKET_WARNING",
    "(Caution) Unsold items or unsettled Gold amounts will be deleted in 28 days from the date \
     registered.",
);
const NOT_TICKED: (&str, &str) = (
    "UIIT_STT_OPEN_MARKET_CHECKBOX_ERROR",
    "Please check the warning.",
);
const TAKE_BACK_ONE: (&str, &str) = (
    "UIIT_STT_OPEN_MARKET_ENTER_CANCEL",
    "Will you cancel the registration for [%s]? Upon cancellation, the deposit will not be \
     refunded. Are you sure you want to cancel the registration?",
);
const TAKE_BACK_ALL: (&str, &str) = (
    "UIIT_STT_OPEN_MARKET_ENTER_CANCEL_ALL",
    "Will you cancel the registration for all items? Upon cancellation, the deposit will not be \
     refunded. Are you sure you want to cancel the registration?",
);
const NOT_LEAVE_ONE: (&str, &str) = (
    "UIIT_STT_OPEN_MARKET_TEMP_ENTER_CANCEL",
    "Will you remove [%s] from the registration pending list?",
);
const NOT_LEAVE_ALL: (&str, &str) = (
    "UIIT_STT_OPEN_MARKET_TEMP_ENTER_CANCEL_ALL",
    "Will you remove all items from the registration pending list?",
);

const TICK_ON: &str = "media://interface/ifcommon/com_checkbutton_on.ddj";
const TICK_OFF: &str = "media://interface/ifcommon/com_checkbutton_off.ddj";

/// What the window waits for the player to answer.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub enum Question {
    #[default]
    None,
    /// For how much the merchant is to sell this.
    Price(ConsignmentOffer),
    /// Whether the merchant is to take all that waits.
    Leave,
    TakeBack(TakeBack),
    Buy(FoundGood),
}

/// The file of a question, and the controls there that the code works with.
struct Form {
    file: &'static str,
    confirm: i32,
    cancel: i32,
    others: &'static [i32],
}

impl Question {
    fn form(&self) -> Option<Form> {
        let item = |file| Form {
            file,
            confirm: 3,
            cancel: 4,
            others: &[PICTURE, NAME, PRICE, PIECES],
        };
        let words = |file, others| Form {
            file,
            confirm: 23,
            cancel: 24,
            others,
        };
        match self {
            Self::None => None,
            Self::Price(_) => Some(item("media://res_ui/open_market_1_1.2dt")),
            Self::TakeBack(_) => Some(words("media://res_ui/open_market_1_2.2dt", &[WORDS])),
            Self::Leave => Some(words(
                "media://res_ui/open_market_1_3.2dt",
                &[DEPOSIT, WARNING, TICK],
            )),
            Self::Buy(_) => Some(item("media://res_ui/open_market_1_4.2dt")),
        }
    }
}

impl Form {
    /// The window in the file, if it has all the controls.
    fn read(&self, file: &TwoDtAsset) -> Option<LayoutWindow> {
        fn has(parts: &[LayoutNode], id: i32) -> bool {
            let mut parts = parts.iter();
            parts.any(|part| part.id == id || has(&part.children, id))
        }
        let layout = LayoutDoc::from_2dt(self.file, file);
        let layout = layout.inspect_err(|error| error_once!("{}: {error}", self.file));
        let mut window = layout.ok()?.windows.swap_remove(0);
        (window.rect.x, window.rect.y) = (0, 0);
        window.root = window.root.swap_remove(0).children;
        window.root.retain(|part| !LEFT_OUT.contains(&part.id));
        let buttons = [self.confirm, self.cancel];
        let mut needed = buttons.iter().chain(self.others);
        if let Some(id) = needed.find(|id| !has(&window.root, **id)) {
            error_once!("{}: there is no control {id}", self.file);
            return None;
        }
        Some(window)
    }
}

#[derive(Component)]
pub struct QuestionBox;

#[derive(Component)]
pub struct PriceField;

/// The box beside the warning, which the player confirms with the rest. It opens ticked.
#[derive(Component)]
pub struct Tick(bool);

/// Ask the question, once its file has come. It goes with the window.
#[allow(clippy::too_many_arguments)]
pub fn ask(
    state: Res<Consignment>,
    asset_server: Res<AssetServer>,
    files: Res<Assets<TwoDtAsset>>,
    open: Query<Entity, With<QuestionBox>>,
    mut file: Local<Option<Handle<TwoDtAsset>>>,
    mut question: ResMut<Question>,
    mut boxes: MessageBoxes,
    mut focus: ResMut<InputFocus>,
) {
    if state.npc.is_none() {
        question.set_if_neq(Question::None);
    }
    let form = question.form();
    if question.is_changed() {
        for entity in &open {
            boxes.commands.entity(entity).despawn();
        }
        *file = form.as_ref().map(|form| asset_server.load(form.file));
    } else if !open.is_empty() {
        return;
    }
    let file = file.as_ref().and_then(|file| files.get(file));
    let (Some(form), Some(file)) = (form, file) else {
        return;
    };
    let Some(window) = form.read(file) else {
        return;
    };
    let root = (
        QuestionBox,
        Name::from("Consignment Question"),
        DespawnOnExit(SceneState::GameWorld),
    );
    let size = (window.rect.w as f32, window.rect.h as f32);
    let title = ("UIIT_STT_CONFIRM_BOX", "Confirmation window");
    let Some(asked) = boxes.open(root, size, title) else {
        return;
    };
    let drawn = boxes.draw_window(&asked, &window);
    let [confirm, cancel] = [form.confirm, form.cancel].map(|id| drawn.by_id[&id]);
    let commands = &mut boxes.commands;
    commands
        .entity(confirm)
        .insert(button())
        .observe(on_confirm);
    commands.entity(cancel).insert(button()).observe(on_cancel);
    boxes.answers(&asked, confirm, cancel);

    match &*question {
        Question::None => {}
        Question::Price(offer) => {
            show_item(&mut boxes, &drawn, offer.ref_id, offer.pieces);
            let most = consignment_terms::HIGHEST_PRICE;
            let mut field = boxes.number_field(drawn.by_id[&PRICE], 1, most);
            field.insert(PriceField);
            focus.set(field.id(), FocusCause::Navigated);
        }
        Question::Buy(good) => {
            show_item(&mut boxes, &drawn, good.ref_id, good.pieces);
            boxes.write(&drawn, PRICE, format_thousands(good.price));
        }
        Question::Leave => {
            let prices = state.waiting.iter().map(|offer| offer.price);
            let deposit: u64 = prices.map(consignment_terms::deposit).sum();
            let words = boxes.word(DEPOSIT_COMES_TO);
            let words = format_template(&words, &[&format_thousands(deposit)]);
            write_lines(&mut boxes, &drawn, DEPOSIT, words);
            let words = boxes.word(CAUTION);
            write_lines(&mut boxes, &drawn, WARNING, words);
            let mut tick = boxes.commands.entity(drawn.by_id[&TICK]);
            tick.insert((Tick(true), button())).observe(on_tick);
        }
        Question::TakeBack(back) => {
            let words = take_back_words(&boxes, *back);
            write_lines(&mut boxes, &drawn, WORDS, words);
        }
    }
}

fn show_item(boxes: &mut MessageBoxes, drawn: &LayoutEntities, ref_id: u32, pieces: u32) {
    boxes.write(drawn, NAME, name(&boxes.tables, ref_id));
    boxes.write(drawn, PIECES, pieces.to_string());
    if let Some(icon) = icon(&boxes.tables, ref_id) {
        boxes.picture(drawn.by_id[&PICTURE], icon);
    }
}

/// Words that take more than one line.
fn write_lines(boxes: &mut MessageBoxes, drawn: &LayoutEntities, id: i32, words: String) {
    boxes.write(drawn, id, words);
    if let Some(&text) = drawn.text_by_id.get(&id) {
        let lines = (TextLayout::default(), LineHeight::default());
        boxes.commands.entity(text).insert(lines);
    }
}

fn take_back_words(boxes: &MessageBoxes, back: TakeBack) -> String {
    let of_one = |words, line: Line| {
        let name = name(&boxes.tables, line.ref_id);
        format_template(&boxes.word(words), &[&name])
    };
    match back {
        TakeBack::Chosen(line) if line.fate == Fate::Waiting => of_one(NOT_LEAVE_ONE, line),
        TakeBack::Chosen(line) => of_one(TAKE_BACK_ONE, line),
        TakeBack::AllWaiting => boxes.word(NOT_LEAVE_ALL),
        TakeBack::AllExpired => boxes.word(TAKE_BACK_ALL),
    }
}

/// A price above the highest becomes that.
pub fn watch_price(mut fields: Query<&mut EditableText, With<PriceField>>) {
    for field in &mut fields {
        read_number(field, consignment_terms::HIGHEST_PRICE);
    }
}

fn on_tick(
    activate: On<Activate>,
    asset_server: Res<AssetServer>,
    mut ticks: Query<(&mut Tick, &mut ImageNode)>,
) {
    if let Ok((mut tick, mut image)) = ticks.get_mut(activate.entity) {
        tick.0 = !tick.0;
        image.image = asset_server.load(if tick.0 { TICK_ON } else { TICK_OFF });
    }
}

fn on_cancel(_: On<Activate>, mut question: ResMut<Question>) {
    *question = Question::None;
}

/// The player said yes. Without a price the box stays.
#[allow(clippy::too_many_arguments)]
fn on_confirm(
    _: On<Activate>,
    out: NetOut,
    tables: Res<Tables>,
    ticks: Query<&Tick>,
    mut fields: Query<&mut EditableText, With<PriceField>>,
    mut state: ResMut<Consignment>,
    mut question: ResMut<Question>,
    mut log: ResMut<SystemMessageLog>,
) {
    match &*question {
        Question::None => {}
        Question::Price(offer) => {
            let field = fields.single_mut().ok();
            let price =
                field.and_then(|field| read_number(field, consignment_terms::HIGHEST_PRICE));
            let Some(price @ 1..) = price else {
                return;
            };
            let offer = offer.clone();
            state.waiting.push(ConsignmentOffer { price, ..offer });
        }
        Question::Leave if ticks.iter().any(|tick| !tick.0) => {
            let (key, english) = NOT_TICKED;
            log.tell(tables.ui_strings.get_or(key, english));
        }
        Question::Leave => {
            let offers = state.waiting.clone();
            if out.send(ConsignmentRegisterRequest { offers }) {
                state.leave();
            }
        }
        Question::TakeBack(back) => {
            match *back {
                TakeBack::Chosen(line) => match line.which {
                    Which::Waiting(slot) => state.waiting.retain(|offer| offer.slot != slot),
                    Which::Good(id) => {
                        out.send(ConsignmentUnregisterRequest::One { id });
                    }
                },
                TakeBack::AllWaiting => state.waiting.clear(),
                TakeBack::AllExpired => {
                    out.send(ConsignmentUnregisterRequest::AllExpired);
                }
            }
            state.chosen = None;
        }
        Question::Buy(good) => {
            out.send(ConsignmentBuyRequest {
                seller: good.seller.clone(),
                id: good.id,
                ref_id: good.ref_id,
            });
        }
    }
    *question = Question::None;
}

#[cfg(test)]
mod tests {
    use packets::agent::consignment::consignment_state;

    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::sent_by;

    fn offer(slot: u8, price: u64) -> ConsignmentOffer {
        ConsignmentOffer {
            slot,
            pieces: 5,
            ref_id: 4,
            kind: 0,
            price,
        }
    }

    /// The player says yes to `question`, while what lies in 13 and 14 waits. This is what is sent,
    /// what waits then, and whether the box closes.
    fn yes(question: Question, ticked: bool, price: &str) -> (Vec<(u16, Vec<u8>)>, Vec<u8>, bool) {
        let mut world = World::new();
        let mut state = Consignment::default();
        state.waiting.extend([offer(13, 300), offer(14, 300)]);
        world.insert_resource(state);
        world.insert_resource(question);
        world.init_resource::<Tables>();
        world.init_resource::<SystemMessageLog>();
        let (connection, _peer) = SilkroadConnection::loopback();
        world.spawn((connection, AgentConnection));
        world.spawn(Tick(ticked));
        world.spawn((PriceField, EditableText::new(price)));
        let entity = world.spawn_empty().observe(on_confirm).id();
        world.trigger(Activate { entity });

        let mut servers = world.query::<&SilkroadConnection>();
        let sent = servers.single(&world).expect("one server").queued();
        let waiting = &world.resource::<Consignment>().waiting;
        let waiting = waiting.iter().map(|offer| offer.slot).collect();
        (
            sent,
            waiting,
            *world.resource::<Question>() == Question::None,
        )
    }

    #[test]
    fn a_yes_does_what_was_asked() {
        let of_one = |which| {
            Question::TakeBack(TakeBack::Chosen(Line {
                which,
                ref_id: 4,
                pieces: 5,
                price: 300,
                fate: Fate::Waiting,
            }))
        };
        let good = FoundGood {
            id: 7,
            seller: "Seller".to_owned(),
            state: consignment_state::FOR_SALE,
            ref_id: 4,
            pieces: 1,
            price: 300,
            ends: 99,
        };
        let register = sent_by(|out: NetOut| {
            let offers = vec![offer(13, 300), offer(14, 300)];
            out.send(ConsignmentRegisterRequest { offers });
        });
        let one = sent_by(|out: NetOut| {
            out.send(ConsignmentUnregisterRequest::One { id: 7 });
        });
        let expired = sent_by(|out: NetOut| {
            out.send(ConsignmentUnregisterRequest::AllExpired);
        });
        let buy = sent_by(|out: NetOut| {
            out.send(ConsignmentBuyRequest {
                seller: "Seller".to_owned(),
                id: 7,
                ref_id: 4,
            });
        });
        for (question, sent, waiting) in [
            (Question::Leave, register, vec![]),
            (of_one(Which::Waiting(13)), vec![], vec![14]),
            (of_one(Which::Good(7)), one, vec![13, 14]),
            (Question::TakeBack(TakeBack::AllWaiting), vec![], vec![]),
            (
                Question::TakeBack(TakeBack::AllExpired),
                expired,
                vec![13, 14],
            ),
            (Question::Price(offer(15, 0)), vec![], vec![13, 14, 15]),
            (Question::Buy(good), buy, vec![13, 14]),
        ] {
            let case = format!("{question:?}");
            assert_eq!(yes(question, true, "70"), (sent, waiting, true), "{case}");
        }
    }

    /// `[F OpenVSRO, e404152d5:
    /// CNIFOpenMarketRegistrationConfirmationMsgBox::OnConfirmClicked]`
    #[test]
    fn nothing_is_left_without_the_tick() {
        assert_eq!(
            yes(Question::Leave, false, ""),
            (vec![], vec![13, 14], true)
        );
    }

    #[test]
    fn a_good_needs_a_price() {
        for price in ["", "0"] {
            let asked = Question::Price(offer(15, 0));
            assert_eq!(yes(asked, true, price), (vec![], vec![13, 14], false));
        }
    }
}
