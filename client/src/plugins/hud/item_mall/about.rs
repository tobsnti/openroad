//! What a good is, in a box of its own: its picture, its price and what it is for
//! [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use super::buy::Purchase;
use super::draw::Drawing;
use super::model::{ItemMallState, Offer};
use crate::plugins::hud::message_box::MessageBoxes;
use crate::plugins::hud::modal_dialog::{plate_node, Area};
use crate::plugins::hud::scroll_bar::spawn_scroll_list;

/// Its section has the grounds and the buttons. The good itself is not in the file.
const FILE: &str = "media://resinfo/ifnewitemmallmessagebox.txt";
const SECTION: &str = "ItemInfo";
const SIZE: (f32, f32) = (375.0, 355.0);

// The controls the code works with, by their `ID`.
const BUY: i32 = 1702;
const TRY_ON: i32 = 1703;
const RESERVE: i32 = 1704;
const NEEDED: [i32; 3] = [BUY, TRY_ON, RESERVE];

/// All about the good scrolls, for some goods have many words.
const LIST: Area = (12.0, 42.0, 331.0, 263.0);
const BAR: Area = (343.0, 58.0, 16.0, 215.0);
const LINE: f32 = 24.0;

// The places in the list.
const ICON: Area = (8.0, 0.0, 45.0, 45.0);
const PLATE: Area = (62.0, 0.0, 263.0, 103.0);
const PLATE_ART: &str = "media://interface/mall/mall_sub_frame.ddj";
const NAME: Area = (66.0, 4.0, 255.0, 22.0);
const PRICE: Area = (62.0, 72.0, 255.0, 22.0);
/// As high as its words are.
const WORDS: Area = (62.0, 112.0, 259.0, 0.0);

/// The good that the player reads about.
#[derive(Resource, Default)]
pub struct Reading(pub Option<Offer>);

#[derive(Component)]
pub struct AboutBox;

#[derive(Component, Clone, Copy)]
enum AboutButton {
    Buy,
    Reserve,
    Close,
}

/// Draws the box when there is a new good. Until its file has loaded it is tried again each frame.
pub fn show(
    mut reading: ResMut<Reading>,
    state: Res<ItemMallState>,
    existing: Query<Entity, With<AboutBox>>,
    mut boxes: MessageBoxes,
    with: Drawing,
) {
    if !state.open && reading.0.is_some() {
        reading.0 = None;
    }
    if reading.is_changed() {
        for entity in &existing {
            boxes.commands.entity(entity).despawn();
        }
    } else if !existing.is_empty() {
        return;
    }
    let Some(offer) = &reading.0 else {
        return;
    };
    let Some(controls) = boxes.controls_in(FILE, SECTION, &NEEDED) else {
        return;
    };
    let title = ("UIIT_STT_SILKMALL_ITEM_INFO", "Item information");
    let Some(question) = boxes.open(AboutBox, SIZE, title) else {
        return;
    };
    let drawn = boxes.draw(&question, 0.0, &controls, |_| true);
    boxes.write(&drawn, RESERVE, with.word(state.reserve_key(offer.place)));

    let price = format!("{} {}", offer.price, with.word("UIIT_STT_ROLL_OF_CLOTH"));
    let [name, price, words] =
        [&offer.name, &price, &offer.about].map(|words| boxes.line(words.clone()));
    let mut plate = boxes.commands.entity(question.plate);
    plate.with_children(|plate| {
        let mut list = spawn_scroll_list(plate, &with.asset_server, LIST, BAR, LINE, with.scale());
        list.with_children(|list| {
            list.spawn((plate_node(PLATE), with.picture(PLATE_ART)));
            list.spawn((plate_node(ICON), with.picture(&offer.icon)));
            list.spawn((plate_node(NAME), name));
            let right = TextLayout::justify(Justify::Right);
            list.spawn((plate_node(PRICE), price)).insert(right);
            let as_high_as_needed = Node {
                height: Val::Auto,
                ..plate_node(WORDS)
            };
            list.spawn((as_high_as_needed, words))
                .insert(TextLayout::default());
        });
    });

    let try_on = drawn.by_id[&TRY_ON];
    boxes.commands.entity(try_on).insert(InteractionDisabled);
    let cross = boxes.cross(&question).id();
    for (control, button) in [
        (drawn.by_id[&BUY], AboutButton::Buy),
        (drawn.by_id[&RESERVE], AboutButton::Reserve),
        (cross, AboutButton::Close),
    ] {
        let mut control = boxes.commands.entity(control);
        control.insert(button).observe(on_button);
    }
    boxes.answers(&question, None, cross);
}

/// Whatever is pressed, the box goes.
fn on_button(
    press: On<Activate>,
    buttons: Query<&AboutButton>,
    mut reading: ResMut<Reading>,
    mut state: ResMut<ItemMallState>,
    mut purchase: ResMut<Purchase>,
) {
    let (Ok(button), Some(offer)) = (buttons.get(press.entity), reading.0.take()) else {
        return;
    };
    match button {
        AboutButton::Buy => purchase.0 = Some(offer),
        AboutButton::Reserve => state.reserve(offer.place),
        AboutButton::Close => {}
    }
}
