//! The question how many of a good the player buys, the buy, and what comes of it.
//!
//! The box is that of the original [F OpenVSRO, e404152d5], drawn from the user's own
//! `ifnewitemmallconfirmbuy.txt`: a line for the silk that is due and one for the room in the bag.

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;

use packets::agent::character_data::{InventoryItem, ItemClassResolver, ItemTypeData, RentInfo};
use packets::agent::inventory::{
    InventoryOperationRequest, InventoryOperationResponse, InventoryOperationResult,
};

use super::model::{good_at, ItemMallState, Offer, Place};
use crate::assets::resinfo::interface_text::{InterfaceText, InterfaceTextAsset};
use crate::net::out::NetOut;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::layout::HudLayouts;
use crate::plugins::hud::message_box::{place, read_number, write_number, MessageBoxes};
use crate::plugins::net::inventory::{Inventory, BAG_FIRST_SLOT};
use crate::plugins::net::silk::SilkBalance;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

const FILE: &str = "media://resinfo/ifnewitemmallconfirmbuy.txt";
const SECTION: &str = "Create";
/// The box itself stands with the tile, and its lines have a file of their own.
const BOX_FILE: &str = "ifnewitemmallshopitemslot.txt";
const LINE_FILE: &str = "ifnewitemmallconfirmslot.txt";

/// The size of the box without a line, and how much each of them adds.
const SIZE: (i32, i32) = (338, 212);
const LINE_PITCH: i32 = 30;
const LINES: i32 = 2;
/// Where the first line is, and how far above the lower edge the buttons are.
const FIRST_LINE: i32 = 140;
const BUTTONS_UP: i32 = 40;

// The controls the code works with, by their `ID`.
const BOX: i32 = 1000;
const GROUND: i32 = 4;
const TITLE: i32 = 5;
const ICON: i32 = 11;
const NAME: i32 = 40;
const COUNT: i32 = 42;
const UP: i32 = 50;
const DOWN: i32 = 51;
const BUY: i32 = 61;
const CANCEL: i32 = 62;
const FRAME: i32 = 1001;
const FRAME_GROUND: i32 = 1002;
const NEEDED: [i32; 9] = [GROUND, ICON, NAME, COUNT, UP, DOWN, BUY, CANCEL, FRAME];

// And those of a line.
const VALUE: i32 = 3;
const CAPTION: i32 = 4;
const UNIT: i32 = 5;

const NO_ROOM: u16 = 0x1807;
const NOT_ENOUGH_SILK: u16 = 0x1880;

/// The good the player is asked about.
#[derive(Resource, Default)]
pub struct Purchase(pub Option<Offer>);

#[derive(Component)]
pub struct PurchaseBox;

#[derive(Component)]
pub struct Quantity;

/// Shows the silk that is due for the quantity in the field.
#[derive(Component)]
pub struct Due;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PurchaseButton {
    Buy,
    Cancel,
    More,
    Fewer,
}

/// The files of the box, but for the one [`MessageBoxes`] reads itself.
pub fn request_layouts(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    for file in [BOX_FILE, LINE_FILE] {
        layouts.request(&asset_server, file);
    }
}

/// Draws the box when there is a new question. Until its files have loaded it is tried again each
/// frame.
pub fn ask(
    purchase: Res<Purchase>,
    existing: Query<Entity, With<PurchaseBox>>,
    inventories: Query<&Inventory, With<Player>>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    mut boxes: MessageBoxes,
    mut focus: ResMut<InputFocus>,
) {
    if purchase.is_changed() {
        for entity in &existing {
            boxes.commands.entity(entity).despawn();
        }
    } else if !existing.is_empty() {
        return;
    }
    let Some(offer) = &purchase.0 else {
        return;
    };
    let trees = [BOX_FILE, LINE_FILE].map(|file| layouts.get(file, &files));
    let (Some(mut controls), [Some(box_tree), Some(line_tree)]) =
        (boxes.controls_in(FILE, SECTION, &NEEDED), trees)
    else {
        return;
    };
    let section = |tree: &InterfaceText, name: &str| {
        let found = tree.0.iter().find(|section| section.name == name);
        found.map_or_else(Vec::new, |section| section.structs.clone())
    };
    let mut plate = section(box_tree, "ConfirmBuy");
    let line = section(line_tree, SECTION);

    let further = LINES * LINE_PITCH;
    let (width, height) = (SIZE.0, SIZE.1 + further);
    let title = ("UIIT_STT_SILKMALL_BUY", "Buy");
    let size = (width as f32, height as f32);
    let Some(question) = boxes.open(PurchaseBox, size, title) else {
        return;
    };
    place(&mut plate, BOX, [0, 0, width, height]);
    place(&mut controls, GROUND, [32, 44, 274, 144 + further]);
    place(&mut controls, FRAME, [9, 33, 321, 120 + further]);
    place(&mut controls, FRAME_GROUND, [49, 73, 241, 40 + further]);
    for (id, left) in [(BUY, 62), (CANCEL, 185)] {
        place(&mut controls, id, [left, height - BUTTONS_UP, 0, 0]);
    }
    // the box has a title already, but the plate of the mall covers it
    boxes.draw(&question, 0.0, &plate, |id| id == BOX);
    let drawn = boxes.draw(&question, 0.0, &controls, |_| true);
    boxes.write(&drawn, TITLE, boxes.word(title));
    boxes.write(&drawn, NAME, offer.name.clone());
    boxes.picture(drawn.by_id[&ICON], offer.icon.clone());

    let room = inventories.single().map_or(0, free_slots);
    let silk = ("UIIT_STT_ROLL_OF_CLOTH", "Silk");
    let lines = [
        (("UIIT_STT_SILKMALL_SILK", "Silk"), silk, offer.price),
        (
            ("UIIT_STT_SILKMALL_INVENTORY_MOD", "Remained space"),
            ("UIIT_STT_SILKMALL_INVENTORY_SPACE", "Slot"),
            room,
        ),
    ];
    for (number, (caption, unit, value)) in lines.into_iter().enumerate() {
        let down = FIRST_LINE + number as i32 * LINE_PITCH;
        let drawn = boxes.draw(&question, down as f32, &line, |_| true);
        let [caption, unit] = [caption, unit].map(|word| boxes.word(word));
        boxes.write(&drawn, CAPTION, caption);
        boxes.write(&drawn, UNIT, unit);
        boxes.write(&drawn, VALUE, value.to_string());
        if let (0, Some(value)) = (number, drawn.text_by_id.get(&VALUE)) {
            boxes.commands.entity(*value).insert(Due);
        }
    }

    for (button, id) in [
        (PurchaseButton::More, UP),
        (PurchaseButton::Fewer, DOWN),
        (PurchaseButton::Buy, BUY),
        (PurchaseButton::Cancel, CANCEL),
    ] {
        let mut control = boxes.commands.entity(drawn.by_id[&id]);
        control.insert(button).observe(on_button);
    }
    boxes.answers(&question, drawn.by_id[&BUY], drawn.by_id[&CANCEL]);
    let mut field = boxes.number_field(drawn.by_id[&COUNT], 1, offer.most.into());
    let field = field.insert(Quantity).id();
    focus.set(field, FocusCause::Navigated);
}

fn free_slots(inventory: &Inventory) -> u64 {
    let slots = BAG_FIRST_SLOT..inventory.size();
    slots.filter(|slot| inventory.get(*slot).is_none()).count() as u64
}

/// What is due follows the quantity. An empty field counts as one.
pub fn show_due(
    purchase: Res<Purchase>,
    mut fields: Query<&mut EditableText, With<Quantity>>,
    mut texts: Query<&mut Text, With<Due>>,
) {
    let (Some(offer), Ok(field)) = (&purchase.0, fields.single_mut()) else {
        return;
    };
    let quantity = read_number(field, offer.most.into()).unwrap_or(1).max(1);
    let due = (offer.price * quantity).to_string();
    for mut text in &mut texts {
        if text.0 != due {
            text.0 = due.clone();
        }
    }
}

/// Without the silk or the room for it nothing is asked of the server, as in the original.
fn on_button(
    press: On<Activate>,
    buttons: Query<&PurchaseButton>,
    inventories: Query<&Inventory, With<Player>>,
    (balance, tables): (Res<SilkBalance>, Res<Tables>),
    mut fields: Query<&mut EditableText, With<Quantity>>,
    mut purchase: ResMut<Purchase>,
    mut refusals: MessageWriter<Refusal>,
    out: NetOut,
) {
    let (Ok(button), Some(offer)) = (buttons.get(press.entity), &purchase.0) else {
        return;
    };
    let Ok(mut field) = fields.single_mut() else {
        return;
    };
    let most = u64::from(offer.most);
    let typed: u64 = field.value().to_string().parse().unwrap_or(1);
    let quantity = typed.clamp(1, most);
    match button {
        PurchaseButton::More => write_number(&mut field, (quantity + 1).min(most)),
        PurchaseButton::Fewer => write_number(&mut field, (quantity - 1).max(1)),
        PurchaseButton::Cancel => purchase.0 = None,
        PurchaseButton::Buy => {
            let needed = if offer.one_by_one { quantity } else { 1 };
            let room = inventories.single().map_or(0, free_slots);
            let silk = balance.0.as_ref().map_or(0, |silk| silk.own);
            if room < needed {
                refusals.write(Refusal::ItemOperation(NO_ROOM));
                return;
            }
            if u64::from(silk) < offer.price * quantity {
                refusals.write(Refusal::ItemOperation(NOT_ENOUGH_SILK));
            } else {
                let buy = offer.buy(&tables, quantity as u16);
                info!("item mall: buying {quantity} of {}", offer.name);
                out.send(InventoryOperationRequest::BuyFromMall(buy));
            }
            purchase.0 = None;
        }
    }
}

/// The question ends with the window.
pub fn drop_question(state: Res<ItemMallState>, mut purchase: ResMut<Purchase>) {
    if !state.open && purchase.0.is_some() {
        purchase.0 = None;
    }
}

/// Op 24 of 0xB034: what the mall sold lies in the bag. The answer names the good alone, so what it
/// is and how many come from the tables.
pub fn on_bought(
    mut reader: MessageReader<InventoryOperationResponse>,
    mut inventories: Query<&mut Inventory, With<Player>>,
    tables: Res<Tables>,
) {
    for response in reader.read() {
        let Some(InventoryOperationResult::BuyFromMall {
            group,
            shop,
            tab,
            slot,
            destinations,
            quantity,
        }) = &response.operation
        else {
            continue;
        };
        let place = Place {
            shop: *shop,
            tab: *tab,
            slot: *slot,
        };
        let good = good_at(&tables, *group, place);
        let bought = good.and_then(|good| {
            let ref_id = tables.item_index.id(&good.item_codename)?;
            let ref_id = u32::try_from(ref_id).ok()?;
            let class = tables.item_data.item_class(ref_id);
            let (_, count) = good.stacks(class, *quantity);
            Some((ref_id, ItemTypeData::new_item(class, count, 0)?))
        });
        let Some((ref_id, data)) = bought else {
            warn!("item mall: the server sold {place:?} of the group {group}, which is not there");
            continue;
        };
        for slot in destinations {
            for mut inventory in &mut inventories {
                inventory.gain_item(InventoryItem {
                    slot: *slot,
                    rent: RentInfo::default(),
                    ref_id,
                    data: data.clone(),
                });
            }
        }
    }
}
