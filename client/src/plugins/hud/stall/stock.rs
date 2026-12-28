//! Stocking the owner's stall, and the box that asks for every price.
//!
//! An item dropped on the own stall goes on sale, a row dropped on the bag comes
//! off it. The box is the game's `MsgBoxStoreMoney`: it asks the owner what an
//! item or a row should cost, and a visitor whether to buy a row [F OpenVSRO,
//! e404152d5: `CIFStall`, `CIFInventory`]. A count is only shown, for what lies
//! in a slot goes as a whole.
//!
//! Nothing here changes [`StallState`]. The server owns the stall, and its
//! answer has the new listing.

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;

use packets::agent::character_data::ItemTypeData;
use packets::agent::stall::{StallBuyRequest, StallUpdateRequest};

use crate::assets::resinfo::interface_text::Value;
use crate::net::out::NetOut;
use crate::plugins::cursor::Carried;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::inventory::ui::InventoryRoot;
use crate::plugins::hud::layer;
use crate::plugins::hud::message_box::{change, read_number, MessageBoxes};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::stall::model::{StallState, StallTradingState};
use crate::plugins::hud::stall::ui::{StallSlot, StallWindowRoot};
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::textdata::{ClientItemData, Tables};

/// What the box is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StockTarget {
    /// Wire slot of the inventory item being listed.
    Inventory(u8),
    /// A row of our own stall being re-priced.
    Stall(u8),
    /// A row of another's stall being bought.
    Purchase(u8),
}

/// The pending question, as it was when the box was raised: a server push may
/// rewrite the slot before the player answers.
#[derive(Clone, Debug, PartialEq)]
pub struct StockPrompt {
    pub target: StockTarget,
    pub ref_id: u32,
    pub name: String,
    pub amount: u16,
    pub price: u64,
}

/// The raised question, or `None`. A resource rather than a message because
/// the box is modal: a second question raised while one is up would have
/// nowhere to go.
#[derive(Resource, Default)]
pub struct StockModal {
    pub prompt: Option<StockPrompt>,
}

#[derive(Component)]
pub struct StockModalRoot;

#[derive(Component)]
pub struct StockPriceInput;

/// `0x70BA`'s trailing `unknown0`, written as `0` by the original in every
/// captured body of this family (`packets/src/agent/stall.rs`).
const UPDATE_UNKNOWN0: u16 = 0;
/// `flea_market_tid_group`: the original writes the literal `1`
/// (`StallUpdateRequest::ItemAdded`'s own doc).
const FLEA_MARKET_TID_GROUP: u32 = 1;

/// The highest price of a slot [F OpenVSRO, 3fd41c714], and the code that
/// refuses another one.
const PRICE_MAX: u64 = 9_999_999_999;
const WRONG_PRICE: u16 = 0x3C08;

/// The section of the box, and its size.
const SECTION: &str = "MsgBoxStoreMoney";
const SIZE: (f32, f32) = (308.0, 148.0);

// The controls of the section that are shown, by their `ID`.
const NAME: i32 = 1;
const AMOUNT: i32 = 3;
const AMOUNT_UNIT: i32 = 4;
const PRICE_UNIT: i32 = 7;
const PRICE_LABEL: i32 = 8;
const PICTURE_FRAME: i32 = 10;
const PRICE: i32 = 11;
const PICTURE: i32 = 12;
const OK: i32 = 215;
const CANCEL: i32 = 216;
const SHOWN: [i32; 10] = [
    NAME,
    AMOUNT,
    AMOUNT_UNIT,
    PRICE_UNIT,
    PRICE_LABEL,
    PICTURE_FRAME,
    PRICE,
    PICTURE,
    OK,
    CANCEL,
];

/// Raise the box when a carried item is released over the owner's stall.
///
/// Mirrors `store::ui::sell_drop_on_store` down to the edge it polls: the
/// inventory carries with press/release rather than `bevy_picking`'s drag, so
/// a catcher is "mouse edge + a live carry + this window hovered".
pub fn stock_drop_on_stall(
    buttons: Res<ButtonInput<MouseButton>>,
    stall: Res<StallState>,
    stall_roots: Query<&Hovered, With<StallWindowRoot>>,
    inventories: Query<&Inventory, With<Player>>,
    tables: Res<Tables>,
    ghosts: Query<Entity, With<crate::plugins::hud::inventory::ui::DragGhost>>,
    mut inv_state: ResMut<InventoryState>,
    mut modal: ResMut<StockModal>,
    mut commands: Commands,
) {
    let item_data = &tables.item_data;
    let names = &tables.text_names;
    if !buttons.just_released(MouseButton::Left) && !buttons.just_pressed(MouseButton::Left) {
        return;
    }
    // Only our own stall takes stock, not while it is on sale [F OpenVSRO, e404152d5:
    // `CIFStall::PlaceItem`], and only one question at a time.
    let stocking = stall.open && stall.owner && stall.trading == StallTradingState::Modifying;
    if !stocking || modal.prompt.is_some() {
        return;
    }
    let Some(slot) = inv_state.drag else {
        return;
    };
    if !stall_roots.iter().any(|hovered| hovered.get()) {
        return;
    }
    // The drop is ours from here: take the carry over so the inventory's own
    // catcher does not also send a 0x7034 move for it.
    inv_state.drag = None;
    for ghost in ghosts.iter() {
        commands.entity(ghost).despawn();
    }
    let Some(item) = inventories
        .single()
        .ok()
        .and_then(|inventory| inventory.get(slot).cloned())
    else {
        // The carry outlived the item it started from (a server push emptied
        // the slot); there is nothing to ask about.
        return;
    };
    let row = item_data.get(&(item.ref_id as i32));
    // What cannot be traded raises no question [F OpenVSRO, e404152d5: CIFStall::PlaceItem].
    if row.is_some_and(|row| !row.can_trade()) {
        return;
    }
    let name = row
        .and_then(|row| row.name_key())
        .and_then(|key| names.name(key))
        .map(String::from)
        .unwrap_or_else(|| format!("Item #{}", item.ref_id));
    let amount = match &item.data {
        ItemTypeData::Expendable { stack_count, .. } => (*stack_count).max(1),
        _ => 1,
    };
    modal.prompt = Some(StockPrompt {
        target: StockTarget::Inventory(slot),
        ref_id: item.ref_id,
        name,
        amount,
        price: 1,
    });
}

/// The question about a row the server sent us: what it should cost in our own
/// stall, and whether to buy it in another's.
pub fn row_prompt(stall: &StallState, slot: u8) -> Option<StockPrompt> {
    let row = stall.slots.get(usize::from(slot))?.as_ref()?;
    Some(StockPrompt {
        target: match stall.owner {
            true => StockTarget::Stall(slot),
            false => StockTarget::Purchase(slot),
        },
        ref_id: row.item.ref_id,
        name: row.name.clone(),
        amount: row.quantity,
        price: row.price,
    })
}

/// The box goes with the stall, and with the row it asks about. **Ours**: a
/// purchase names only the slot, so the player would pay for whatever the owner
/// has put there by then.
pub fn clear_stock_with_stall(stall: Res<StallState>, mut modal: ResMut<StockModal>) {
    let Some(prompt) = &modal.prompt else {
        return;
    };
    let stands = match prompt.target {
        StockTarget::Inventory(_) => true,
        StockTarget::Stall(slot) | StockTarget::Purchase(slot) => {
            row_prompt(&stall, slot).as_ref() == Some(prompt)
        }
    };
    if !stall.open || !stands {
        modal.prompt = None;
    }
}

/// Draw the box when there is something new to ask. On its first opening the
/// file of its layout may still be loading, so a box that is not drawn yet is
/// tried again each frame.
pub fn sync_stock_modal(
    modal: Res<StockModal>,
    existing: Query<Entity, With<StockModalRoot>>,
    mut boxes: MessageBoxes,
    mut focus: ResMut<InputFocus>,
) {
    if modal.is_changed() {
        for entity in existing.iter() {
            boxes.commands.entity(entity).despawn();
        }
    } else if !existing.is_empty() {
        return;
    }
    let Some(prompt) = &modal.prompt else {
        return;
    };
    let Some(mut controls) = boxes.controls(SECTION, &SHOWN) else {
        return;
    };
    let buys = matches!(prompt.target, StockTarget::Purchase(_));
    let (title, answer) = match buys {
        true => (
            ("UIIT_STT_AGREEMENT_BOX", "Agreement window"),
            ("UIIT_STT_BUY", "Buy"),
        ),
        false => (
            ("UIIT_STT_CONFIRM_BOX", "Confirmation window"),
            ("UIIT_CTL_STALL_REGISTER", "Register"),
        ),
    };
    let root = (StockModalRoot, Name::from("Stall Stock Box"));
    let Some(asked) = boxes.open(root, SIZE, title) else {
        return;
    };

    for (id, text) in [
        (NAME, prompt.name.clone()),
        (AMOUNT, prompt.amount.to_string()),
        (OK, boxes.word(answer)),
        (CANCEL, boxes.word(("UIIT_CTL_CANCEL", "Cancel"))),
    ] {
        change(&mut controls, id, "Text", Value::Str(text));
    }
    let drawn = boxes.draw(&asked, 0.0, &controls, |id| SHOWN.contains(&id));
    let [picture, price, ok, cancel] = [PICTURE, PRICE, OK, CANCEL].map(|id| drawn.by_id[&id]);
    let item = boxes.tables.item_data.get(&(prompt.ref_id as i32));
    if let Some(icon) = item.and_then(|row| row.icon_path()) {
        boxes.picture(picture, icon);
    }
    boxes.button(ok, "ifcommon/com_button").observe(on_ok);
    boxes
        .button(cancel, "ifcommon/com_button")
        .observe(on_cancel);
    boxes.answers(&asked, ok, cancel);
    if buys {
        boxes.write(&drawn, PRICE, prompt.price.to_string());
        return;
    }
    let mut field = boxes.number_field(price, prompt.price, PRICE_MAX);
    let field = field.insert(StockPriceInput).id();
    focus.set(field, FocusCause::Navigated);
}

/// A price above the highest becomes the highest.
pub fn watch_price(mut fields: Query<&mut EditableText, With<StockPriceInput>>) {
    for field in &mut fields {
        read_number(field, PRICE_MAX);
    }
}

/// **Ours**: without a price nothing goes out, and the box stays. The original
/// sends 0, and its server gives the item away for nothing [F OpenVSRO,
/// 3fd41c714].
fn on_ok(
    _: On<Activate>,
    mut fields: Query<(Entity, &mut EditableText), With<StockPriceInput>>,
    out: NetOut,
    mut modal: ResMut<StockModal>,
    mut refusals: MessageWriter<Refusal>,
    mut focus: ResMut<InputFocus>,
) {
    let Some(prompt) = &modal.prompt else {
        return;
    };
    let typed = fields.single_mut().ok();
    let price = typed
        .and_then(|(_, field)| read_number(field, PRICE_MAX))
        .unwrap_or(0);
    let quantity = prompt.amount;
    match prompt.target {
        StockTarget::Purchase(stall_slot) => {
            info!("stall: buying slot {stall_slot} (0x70B4)");
            out.send(StallBuyRequest { stall_slot });
        }
        _ if price == 0 => {
            refusals.write(Refusal::Stall(WRONG_PRICE));
            // The click on the button took the keys away from the field.
            if let Ok((field, _)) = fields.single() {
                focus.set(field, FocusCause::Navigated);
            }
            return;
        }
        StockTarget::Inventory(inventory_slot) => {
            info!("stall: selling {quantity} of slot {inventory_slot} for {price} (0x70BA)");
            out.send(StallUpdateRequest::ItemAdded {
                // The server takes the first free row when this one is not.
                stall_slot: 0,
                inventory_slot,
                quantity,
                price,
                flea_market_tid_group: FLEA_MARKET_TID_GROUP,
                unknown0: UPDATE_UNKNOWN0,
            });
        }
        StockTarget::Stall(stall_slot) => {
            info!("stall: slot {stall_slot} is to cost {price} (0x70BA)");
            out.send(StallUpdateRequest::ItemUpdate {
                stall_slot,
                quantity,
                price,
                unknown0: UPDATE_UNKNOWN0,
            });
        }
    }
    modal.prompt = None;
}

fn on_cancel(_: On<Activate>, mut modal: ResMut<StockModal>) {
    modal.prompt = None;
}

/// A row lifted off our own stall, on its way back to the bag.
///
/// Mirror image of [`stock_drop_on_stall`]: that one carries an item *into*
/// the stall and raises the price box, this one carries a listed row *out* and
/// sends `0x70BA` type 3 on release over the inventory.
///
/// Why a drag at all, and what is `[S]` about it: the row template's icon
/// socket `GDR_STALLSLOT_ICON` is a **`CIFSlotWithHelp`**
/// (`ifstallslot.txt:82`), the corpus class for a slot that carries
/// drag-and-drop — the row's other control, `GDR_STALLSLOT_MODIFY`, is a plain
/// `CIFButton` and already does the re-pricing. So the data says this socket
/// takes a gesture, and taking the row off sale is the only remaining act the
/// wire has a type for. What is **not** measured is the original's exact
/// gesture (no capture, no decompile arm) — hence `[S]`, and hence nothing is
/// invented beyond "drag out of the window, like every other item socket in
/// this tree".
#[derive(Resource, Default)]
pub struct StallCarry(pub Option<StallCarryData>);

pub struct StallCarryData {
    /// The carried row's stall slot — the only field `0x70BA` type 3 has.
    pub stall_slot: u8,
    pub ghost: Entity,
    /// True until the pickup press's own `just_pressed` frame has passed.
    pub just_picked: bool,
}

/// The take-down carry's cursor-following icon.
#[derive(Component)]
#[require(Carried)]
pub struct StallCarryGhost;

/// Lift row `index` off our own stall: spawns the ghost and describes the
/// carry. `None` when there is no row, no itemdata icon for it, or the index
/// is not a wire slot — no ghost, no carry, nothing sent.
///
/// A row with no icon happens for real: `ref_id` is only as good as the user's
/// itemdata, and the offline preview builds rows by hand. Refusing the carry
/// there is better than a carry the player cannot see.
pub fn begin_take_down(
    state: &StallState,
    index: usize,
    item_data: &ClientItemData,
    asset_server: &AssetServer,
    camera: Option<Entity>,
    commands: &mut Commands,
) -> Option<StallCarryData> {
    let row = state.slots.get(index).and_then(Option::as_ref)?;
    let stall_slot = u8::try_from(index).ok()?;
    let icon = item_data
        .get(&(row.item.ref_id as i32))
        .and_then(|item| item.icon_path())?;
    let size = super::ui::SLOT_ICON.2 * hud_scale();
    let mut ghost = commands.spawn((
        StallCarryGhost,
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(-1000.0),
            top: Val::Px(-1000.0),
            width: Val::Px(size),
            height: Val::Px(size),
            ..default()
        },
        ImageNode {
            image: asset_server.load(icon),
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
        layer::DRAGGED,
        Pickable::IGNORE,
    ));
    if let Some(camera) = camera {
        ghost.insert(bevy::ui::UiTargetCamera(camera));
    }
    Some(StallCarryData {
        stall_slot,
        ghost: ghost.id(),
        just_picked: true,
    })
}

/// Cursor-follow for the take-down ghost.
pub fn update_stall_ghost(
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut ghosts: Query<&mut Node, With<StallCarryGhost>>,
) {
    if ghosts.is_empty() {
        return;
    }
    let Some(cursor) = windows
        .single()
        .ok()
        .and_then(|window| window.cursor_position())
    else {
        return;
    };
    let size = super::ui::SLOT_ICON.2 * hud_scale();
    for mut node in ghosts.iter_mut() {
        node.left = Val::Px(cursor.x - size / 2.0);
        node.top = Val::Px(cursor.y - size / 2.0);
    }
}

/// Route the take-down carry's drop: the inventory window → `0x70BA` type 3,
/// the row it came from → stay a click-carry, anywhere else → cancel.
///
/// Why the drop target cannot be more precise than "the inventory": type 3 is
/// `{stall_slot, unknown0}` and has **no** target slot, so a hovered bag slot
/// and the window body are the same request. The server decides where the item
/// lands, and the `0xB0BA` ack re-sends the whole listing — which is why
/// nothing here writes into [`StallState`].
///
/// Dropping on a *different* row is a cancel rather than a re-order: `0x70BA`
/// has no type that moves a row within the stall (1 re-prices, 2 adds, 3
/// removes), so there is nothing to send for that gesture.
#[allow(clippy::too_many_arguments)]
pub fn finish_stall_carry(
    buttons: Res<ButtonInput<MouseButton>>,
    stall: Res<StallState>,
    inv_state: Res<InventoryState>,
    cells: Query<(&StallSlot, &Hovered)>,
    inv_roots: Query<&Hovered, With<InventoryRoot>>,
    out: NetOut,
    mut carry: ResMut<StallCarry>,
    mut commands: Commands,
) {
    let Some(data) = &carry.0 else {
        return;
    };
    if buttons.just_pressed(MouseButton::Right) || !stall.open || !stall.owner {
        let data = carry.0.take().expect("checked above");
        commands.entity(data.ghost).despawn();
        return;
    }
    let clicked = buttons.just_pressed(MouseButton::Left);
    let released = buttons.just_released(MouseButton::Left);
    if !clicked && !released {
        return;
    }
    if clicked && data.just_picked {
        // the pickup press itself
        if let Some(data) = carry.0.as_mut() {
            data.just_picked = false;
        }
        return;
    }

    let source = data.stall_slot;
    let over_own_row = cells
        .iter()
        .any(|(cell, hovered)| hovered.get() && cell.0 == source as usize);
    if over_own_row && released {
        // release over the picked row keeps it a click-carry, the same vanilla
        // feel the warehouse windows reproduce
        return;
    }
    let over_inventory =
        inv_state.hovered_slot.is_some() || inv_roots.iter().any(|hovered| hovered.get());

    let data = carry.0.take().expect("checked above");
    commands.entity(data.ghost).despawn();
    if !over_inventory || over_own_row {
        return;
    }
    info!("stall: taking slot {source} off sale (0x70BA type 3)");
    // The grid is not touched here: the `0xB0BA` ack re-sends the whole listing
    // and `owner::on_stall_update_response` applies it.
    out.send(StallUpdateRequest::ItemRemoved {
        stall_slot: source,
        unknown0: UPDATE_UNKNOWN0,
    });
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::character_data::InventoryItem;

    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row as item_data_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::error_text::refusals_told;
    use crate::plugins::hud::focus::{HudDialog, HudWindow};
    use crate::plugins::hud::message_box::testing::{box_app, file_comes};
    use crate::plugins::hud::stall::model::test_row;

    fn prompt(target: StockTarget) -> StockPrompt {
        StockPrompt {
            target,
            ref_id: 4,
            name: "Potion".into(),
            amount: 5,
            price: 70,
        }
    }

    /// The box with this question, and a server that hears the answer.
    fn asked(target: StockTarget) -> (App, std::net::TcpStream) {
        let (connection, peer) = SilkroadConnection::loopback();
        let mut app = box_app();
        app.add_message::<Refusal>()
            .insert_resource(StockModal {
                prompt: Some(prompt(target)),
            })
            .add_systems(Update, sync_stock_modal);
        app.world_mut().spawn((connection, AgentConnection));
        app.update();
        file_comes(&mut app, SECTION, SHOWN);
        (app, peer)
    }

    fn text_on(world: &mut World, id: i32) -> String {
        let name = Name::from(format!("CONTROL_{id}"));
        let mut controls = world.query::<(&Name, &Children)>();
        let mut found = controls.iter(world).filter(|(found, _)| **found == name);
        let (_, on_it) = found.next().expect("the control is drawn");
        let texts = on_it.iter().filter_map(|child| world.get::<Text>(child));
        texts.map(|text| text.0.as_str()).collect()
    }

    fn sent(world: &mut World) -> Vec<(u16, Vec<u8>)> {
        let mut servers = world.query::<&SilkroadConnection>();
        servers.single(world).expect("one server").queued()
    }

    /// An item of the bag let go over the owner's stall raises the question of its price, unless
    /// players may not trade it.
    #[test]
    fn what_cannot_be_traded_raises_no_question() {
        for (can_trade, asked) in [("1", true), ("0", false)] {
            let mut columns = vec![String::from("0"); 161];
            columns[16] = can_trade.into();
            let mut mouse = ButtonInput::<MouseButton>::default();
            mouse.press(MouseButton::Left);
            mouse.release(MouseButton::Left);
            let mut slots = vec![None; 45];
            slots[13] = Some(InventoryItem {
                slot: 13,
                rent: default(),
                ref_id: 4,
                data: ItemTypeData::Expendable {
                    stack_count: 1,
                    assimilation_prob: None,
                    mag_params: vec![],
                },
            });
            let mut world = World::new();
            world.insert_resource(mouse);
            world.insert_resource(StallState {
                open: true,
                owner: true,
                trading: StallTradingState::Modifying,
                ..default()
            });
            world.insert_resource(Tables {
                item_data: ClientItemData::from_data(ItemData(
                    [(4, item_data_row(columns))].into(),
                )),
                ..default()
            });
            world.insert_resource(InventoryState {
                drag: Some(13),
                ..default()
            });
            world.init_resource::<StockModal>();
            world.spawn((StallWindowRoot, Hovered(true)));
            world.spawn((Player, Inventory { slots, ..default() }));
            world
                .run_system_cached(stock_drop_on_stall)
                .expect("stock_drop_on_stall failed");
            let asked_for = world.resource::<StockModal>().prompt.is_some();
            assert_eq!(asked_for, asked, "can_trade {can_trade}");
        }
    }

    /// The owner types a price over the one that is there. A visitor sees it
    /// and has nothing to type.
    #[test]
    fn the_box_asks_for_a_price_or_for_a_purchase() {
        for (target, answer, typed) in [
            (StockTarget::Inventory(13), "Register", Some("70")),
            (StockTarget::Stall(2), "Register", Some("70")),
            (StockTarget::Purchase(2), "Buy", None),
        ] {
            let (mut app, _peer) = asked(target);
            let world = app.world_mut();
            let mut fields =
                world.query_filtered::<(Entity, &EditableText), With<StockPriceInput>>();
            let field = fields.iter(world).next();
            let price = field.map(|(_, field)| field.value().to_string());
            let field = field.map(|(entity, _)| entity);
            assert_eq!(price.as_deref(), typed, "{target:?}");
            assert_eq!(world.resource::<InputFocus>().get(), field, "{target:?}");
            if field.is_none() {
                assert_eq!(text_on(world, PRICE), "70");
            }
            assert_eq!(text_on(world, OK), answer, "{target:?}");
            assert_eq!(text_on(world, NAME), "Potion", "{target:?}");
            assert_eq!(text_on(world, AMOUNT), "5", "{target:?}");

            let mut boxes = world.query::<&HudWindow>();
            let entity = boxes.single(world).expect("one box").close_button;
            world.trigger(Activate { entity });
            assert_eq!(world.resource::<StockModal>().prompt, None, "{target:?}");
            assert_eq!(sent(world), [], "{target:?}");
        }
    }

    #[test]
    fn ok_sends_the_answer_but_no_item_without_a_price() {
        let cases: [(StockTarget, &str, Option<(u16, &[u8])>); 6] = [
            (
                StockTarget::Inventory(13),
                "900",
                Some((
                    0x70BA,
                    b"\x02\0\x0D\x05\0\x84\x03\0\0\0\0\0\0\x01\0\0\0\0\0",
                )),
            ),
            (
                StockTarget::Inventory(13),
                "10000000000",
                Some((
                    0x70BA,
                    b"\x02\0\x0D\x05\0\xFF\xE3\x0B\x54\x02\0\0\0\x01\0\0\0\0\0",
                )),
            ),
            (
                StockTarget::Stall(2),
                "50",
                Some((0x70BA, b"\x01\x02\x05\0\x32\0\0\0\0\0\0\0\0\0")),
            ),
            (StockTarget::Purchase(2), "", Some((0x70B4, b"\x02"))),
            (StockTarget::Inventory(13), "", None),
            (StockTarget::Stall(2), "0", None),
        ];
        for (target, typed, answer) in cases {
            let case = format!("{target:?} {typed:?}");
            let (mut app, _peer) = asked(target);
            let world = app.world_mut();
            let mut fields =
                world.query_filtered::<(Entity, &mut EditableText), With<StockPriceInput>>();
            let mut price_field = None;
            for (entity, mut field) in fields.iter_mut(world) {
                *field = EditableText::new(typed);
                price_field = Some(entity);
            }
            let mut boxes = world.query::<&HudDialog>();
            let entity = boxes.single(world).expect("one box").confirm_button;
            world.resource_mut::<InputFocus>().clear();
            world.trigger(Activate { entity });

            let expected = answer.map(|(opcode, body)| (opcode, body.to_vec()));
            assert_eq!(sent(world), Vec::from_iter(expected), "{case}");
            let stays = world.resource::<StockModal>().prompt.is_some();
            assert_eq!(stays, answer.is_none(), "{case}");
            let keys = world.resource::<InputFocus>().get();
            assert_eq!(keys, price_field.filter(|_| stays), "{case}");
            let refused = stays.then_some(Refusal::Stall(0x3C08));
            assert_eq!(refusals_told(&mut app), Vec::from_iter(refused), "{case}");
        }
    }

    #[test]
    fn the_box_goes_with_the_stall_and_with_its_row() {
        for (target, open, price, stays) in [
            (StockTarget::Inventory(13), true, 70, true),
            (StockTarget::Inventory(13), false, 70, false),
            (StockTarget::Purchase(2), true, 70, true),
            (StockTarget::Purchase(2), true, 90, false),
            (StockTarget::Purchase(2), false, 70, false),
        ] {
            let mut stall = StallState { open, ..default() };
            stall.slots[2] = Some(test_row("Potion", 5, price));
            let mut world = World::new();
            world.insert_resource(stall);
            world.insert_resource(StockModal {
                prompt: Some(prompt(target)),
            });
            world
                .run_system_once(clear_stock_with_stall)
                .expect("the system runs");
            let there = world.resource::<StockModal>().prompt.is_some();
            assert_eq!(there, stays, "{target:?} at {price}, open: {open}");
        }
    }

    #[test]
    fn a_row_is_priced_by_its_owner_and_bought_by_a_visitor() {
        let mut stall = StallState::default();
        stall.slots[2] = Some(test_row("Potion", 5, 70));
        for (owner, target) in [
            (true, StockTarget::Stall(2)),
            (false, StockTarget::Purchase(2)),
        ] {
            stall.owner = owner;
            assert_eq!(row_prompt(&stall, 2), Some(prompt(target)));
        }
        assert_eq!(row_prompt(&stall, 3), None);
    }
}
