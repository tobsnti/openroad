//! Buyer half of the player stall (#780): entering a stall, its listing, and
//! buying a row.
//!
//! Idea: the stall is **server-driven end to end**, exactly like the exchange
//! window (`hud/exchange/mod.rs` — "opens on the server's word, never on a
//! click"). Nothing here predicts: a click on a player with a stall asks to
//! enter (`0x70B3`, `cursor/interactions/npcs.rs`) and the window opens with the
//! answer's snapshot (`0xB0B3`); the grid is replaced wholesale from the rows
//! the server re-sends after every purchase (`0x30B7` action 3), and the window
//! closes on the `0xB0B5` leave ack.
//!
//! **A bought item is moved by the clients.** The server sends neither side a
//! bag packet: on `0xB0B4` the buyer's client copies the item out of the row
//! into the first free slot of its bag, where the server put it as well, and on
//! the `0x30B7` behind it the owner's client takes the item out of its own bag
//! [F OpenVSRO, e404152d5]. The gold comes ahead of both, on `0x304E`.
//!
//! **Buy carries no quantity.** `StallBuyRequest` is `{stall_slot: u8}` and
//! nothing else — the whole row is what is bought. The question before it shows
//! the count and the price and has nothing to type (`stock.rs`).
//!
//! Error feedback: a refused request is told by its code, as [`Refusal::Stall`].

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use packets::agent::character_data::InventoryItem;

use packets::agent::prelude::{CharacterDied, GameReset, LogoutResponse};
use packets::agent::stall::{
    StallBuyResponse, StallDestroyRequest, StallEntityAction, StallItemRow, StallLeaveRequest,
    StallLeaveResponse, StallTalkResponse,
};

use crate::net::out::NetOut;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::stall::model::{StallRow, StallState, StallTradingState};
use crate::plugins::hud::stall::stock::{row_prompt, StallCarry, StockModal};
use crate::plugins::hud::stall::ui::{StallSlot, STALL_SLOTS};
use crate::plugins::net::entities::NetworkEntities;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::net::stall::StallOwner;
use crate::plugins::player::Player;
use crate::plugins::textdata::{item_name, Tables};

/// Tell the player of a refused stall request. The original has no text for some
/// codes; the log keeps every one.
pub fn report_refusal(request: &str, code: u16, refusals: &mut MessageWriter<Refusal>) {
    warn!("stall: {request} refused, error {code:#06X}");
    refusals.write(Refusal::Stall(code));
}

/// What a `0xB0B4` means, decoded once so the system stays a thin shell and
/// the branching is testable headless.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuyOutcome {
    /// `result == 1` — the server sold us the item in this stall slot.
    Bought(u8),
    /// Any other result, with the server's error code.
    Failed(u16),
    /// A body the model could not complete — neither tail was present.
    Malformed,
}

/// The `result == 1` / `result != 1` split is the original's own branching
/// (`docs/net-stall-0x30B7.md` §0xB0B4), not `== 2` like the other three acks.
pub fn buy_outcome(response: &StallBuyResponse) -> BuyOutcome {
    match (response.result, response.stall_slot, response.error_code) {
        (1, Some(slot), _) => BuyOutcome::Bought(slot),
        (1, None, _) => BuyOutcome::Malformed,
        (_, _, Some(code)) => BuyOutcome::Failed(code),
        _ => BuyOutcome::Malformed,
    }
}

/// Place wire rows into the ten grid slots by their own stall slot.
///
/// Replaced wholesale, never diffed: type-2/3 and action-3 both re-send the
/// **whole** list (`docs/re/systems/stall.md` §3), so a diff would keep a row
/// the server just dropped. A row outside the ten-slot capacity is reported
/// rather than dropped silently — it would mean the capacity fact is wrong.
pub fn rows_to_slots(
    rows: &[StallItemRow],
    name_of: impl Fn(u32) -> String,
) -> Vec<Option<StallRow>> {
    let mut slots = vec![None; STALL_SLOTS];
    for row in rows {
        let index = row.item.slot as usize;
        let Some(cell) = slots.get_mut(index) else {
            warn!(
                "stall: row in slot {} but the window holds {} — capacity fact refuted, \
                 capture packet_dump/0x30B7.log",
                row.item.slot, STALL_SLOTS
            );
            continue;
        };
        *cell = Some(StallRow {
            item: row.item.clone(),
            inventory_slot: row.inventory_slot,
            name: name_of(row.item.ref_id),
            quantity: row.quantity,
            price: row.price,
        });
    }
    slots
}

/// `0xB0B3` — we entered a stall, or why not. The answer has everything the
/// window shows but the title, which came with the owner's spawn or its
/// `0x30B8` [F OpenVSRO, 3fd41c714].
pub fn on_stall_talk_response(
    mut reader: MessageReader<StallTalkResponse>,
    tables: Res<Tables>,
    entities: Res<NetworkEntities>,
    owners: Query<&StallOwner>,
    mut state: ResMut<StallState>,
    mut refusals: MessageWriter<Refusal>,
) {
    let item_data = &tables.item_data;
    for response in reader.read() {
        let (unique_id, message, is_open) = match response {
            StallTalkResponse::Success {
                unique_id,
                message,
                is_open,
                ..
            } => (*unique_id, message, *is_open),
            StallTalkResponse::Failure { result, error_code } => {
                match error_code {
                    Some(code) => report_refusal("enter", *code, &mut refusals),
                    None => warn!("stall: enter refused with result {result} (0xB0B3)"),
                }
                continue;
            }
        };
        info!("stall: entered the stall of {unique_id} (0xB0B3)");
        let rows = response.snapshot(item_data).map(|snapshot| snapshot.rows);
        if rows.is_none() {
            warn!("stall: 0xB0B3 rows did not decode — the grid stays empty");
        }
        let owner = entities.get(unique_id).and_then(|e| owners.get(e).ok());
        *state = StallState {
            open: true,
            unique_id: Some(unique_id),
            owner: false,
            title: owner.map(|owner| owner.title.clone()).unwrap_or_default(),
            greeting: message.clone(),
            trading: match is_open {
                true => StallTradingState::Open,
                false => StallTradingState::Modifying,
            },
            in_network: false,
            slots: rows_to_slots(&rows.unwrap_or_default(), |ref_id| {
                item_name(item_data, &tables.text_names, ref_id)
            }),
        };
    }
}

/// `0x30B7` — a purchase went through, or another visitor came or went, which
/// `chat.rs` shows.
pub fn on_stall_entity_action(
    mut reader: MessageReader<StallEntityAction>,
    tables: Res<Tables>,
    out: NetOut,
    mut inventories: Query<&mut Inventory, With<Player>>,
    mut state: ResMut<StallState>,
) {
    let item_data = &tables.item_data;
    for action in reader.read() {
        let (stall_slot, buyer_name) = match action {
            StallEntityAction::Buy {
                stall_slot,
                buyer_name,
                ..
            } => (*stall_slot, buyer_name),
            StallEntityAction::Enter { unique_id } | StallEntityAction::Exit { unique_id } => {
                debug!("stall: visitor {unique_id} came or went (0x30B7)");
                continue;
            }
            StallEntityAction::Unknown { action, .. } => {
                warn!("stall: 0x30B7 action {action} is described by no source — ignored");
                continue;
            }
        };
        if state.owner {
            let sold = state.slots.get(usize::from(stall_slot)).cloned().flatten();
            for mut inventory in inventories.iter_mut() {
                if let Some(row) = &sold {
                    inventory.take_slot(row.inventory_slot);
                }
            }
        }
        // The refreshed rows are the stall's whole remaining listing.
        let Some(rows) = action.rows(item_data) else {
            warn!("stall: 0x30B7 buy rows did not decode — grid left unchanged");
            continue;
        };
        info!(
            "stall: {buyer_name} bought slot {stall_slot}; {} row(s) left",
            rows.len()
        );
        state.slots = rows_to_slots(&rows, |ref_id| {
            item_name(item_data, &tables.text_names, ref_id)
        });
        // The original's client closes its own stall when it is sold out; the
        // server never does [F OpenVSRO, 3fd41c714].
        if state.owner && rows.is_empty() {
            out.send(StallDestroyRequest);
        }
    }
}

/// `0xB0B4` — the buy ack. The bought row is ours now ([module note](self)); the
/// grid keeps it until the server re-sends the listing on `0x30B7` action 3.
pub fn on_stall_buy_response(
    mut reader: MessageReader<StallBuyResponse>,
    state: Res<StallState>,
    mut inventories: Query<&mut Inventory, With<Player>>,
    mut refusals: MessageWriter<Refusal>,
) {
    for response in reader.read() {
        match buy_outcome(response) {
            BuyOutcome::Bought(slot) => {
                info!("stall: bought slot {slot} (0xB0B4)");
                let Some(row) = state.slots.get(usize::from(slot)).and_then(Option::as_ref) else {
                    warn!("stall: slot {slot} was bought but holds no row — relog to resync");
                    continue;
                };
                for mut inventory in inventories.iter_mut() {
                    if !take_home(&mut inventory, &row.item) {
                        warn!("stall: no free bag slot for a bought item — relog to resync");
                    }
                }
            }
            BuyOutcome::Failed(code) => report_refusal("buy", code, &mut refusals),
            BuyOutcome::Malformed => {
                warn!("stall: 0xB0B4 carried neither a slot nor an error code — ignored");
            }
        }
    }
}

/// The bought item goes into the first free slot of the bag, never onto a stack
/// that is there already [F OpenVSRO, e404152d5]. Whether there was one.
pub fn take_home(inventory: &mut Inventory, item: &InventoryItem) -> bool {
    let Some(slot) = inventory.first_free_bag_slot() else {
        return false;
    };
    inventory.gain_item(InventoryItem {
        slot,
        ..item.clone()
    });
    true
}

/// `0xB0B5` — the leave ack. The window closes on the ack, never on the click, and
/// on a refusal as well: the only one there is says that the server has us at no
/// stall [F OpenVSRO, 3fd41c714].
pub fn on_stall_leave_response(
    mut reader: MessageReader<StallLeaveResponse>,
    mut state: ResMut<StallState>,
) {
    for response in reader.read() {
        info!("stall: left, result {} (0xB0B5)", response.result);
        state.open = false;
    }
}

/// The server takes who dies or asks to log out off the stall. It does not tell a
/// visitor so [F OpenVSRO, 3fd41c714]; that the window closes then is **Ours**, and that
/// it closes for who is taken elsewhere.
pub fn on_taken_off(
    mut deaths: MessageReader<CharacterDied>,
    mut logouts: MessageReader<LogoutResponse>,
    mut resets: MessageReader<GameReset>,
    mut state: ResMut<StallState>,
) {
    let died = deaths.read().count() > 0;
    let leaves = logouts.read().filter(|answer| answer.result == 1).count() > 0;
    let elsewhere = resets.read().count() > 0;
    if died || leaves || elsewhere {
        *state = StallState::default();
    }
}

/// A press on a listed row asks a visitor whether to buy it, and lifts it off
/// the owner's own stall.
#[allow(clippy::too_many_arguments)]
pub fn on_stall_slot_press(
    press: On<PointerPress>,
    cells: Query<&StallSlot>,
    state: Res<StallState>,
    mut modal: ResMut<StockModal>,
    inv_state: Res<InventoryState>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut carry: ResMut<StallCarry>,
    mut commands: Commands,
) {
    let item_data = &tables.item_data;
    if press.button != PointerButton::Primary {
        return;
    }
    let Ok(cell) = cells.get(press.entity) else {
        return;
    };
    if state.slots.get(cell.0).and_then(Option::as_ref).is_none() {
        return;
    }
    // You cannot buy from your own stall. The owner's two acts on a row are
    // the ones the row template declares: the `CIFButton` re-prices
    // (`ui::on_stall_modify_button`) and the `CIFSlotWithHelp` socket is a
    // drag — pressing the row lifts it for take-down, and the drop decides
    // whether `0x70BA` type 3 goes out (`stock::finish_stall_carry`).
    if state.owner {
        if carry.0.is_some() || inv_state.drag.is_some() {
            return;
        }
        carry.0 = super::stock::begin_take_down(
            &state,
            cell.0,
            &item_data,
            &asset_server,
            cam_query.single().ok(),
            &mut commands,
        );
        return;
    }
    let Ok(slot) = u8::try_from(cell.0) else {
        return;
    };
    modal.prompt = row_prompt(&state, slot);
}

/// The close button is a **protocol act**, not a UI hide: leaving a stall is
/// `0x70B5` and the window goes away on the `0xB0B5` ack (the exchange window's
/// exit rule, `hud/exchange/ui.rs::on_exit_button`).
///
/// With no agent connection there is nobody to ack, so the offline preview
/// scenes close the window locally instead of hanging it open.
pub fn on_stall_close_button(_: On<Activate>, out: NetOut, mut state: ResMut<StallState>) {
    // Closing OUR stall is a destroy (0x70B2); closing somebody else's window
    // is a leave (0x70B5). Same button, two protocol acts (#781).
    let sent = if state.owner {
        out.send(StallDestroyRequest)
    } else {
        out.send(StallLeaveRequest)
    };
    if !sent {
        state.open = false;
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::error_text::refusals_told;
    use crate::plugins::hud::window_smoke::hud_app;
    use crate::plugins::net::entities::{NetworkEntitiesPlugin, NetworkId};
    use bytes::Bytes;
    use packets::agent::character_data::{ItemTypeData, RentInfo};
    use packets::agent::stall::{EntityStallDestroy, StallBuyRequest, StallSnapshot};
    use packets::Packet;

    fn row(stall_slot: u8, ref_id: u32, quantity: u16, price: u64) -> StallItemRow {
        StallItemRow {
            item: InventoryItem {
                slot: stall_slot,
                rent: RentInfo::default(),
                ref_id,
                data: ItemTypeData::Expendable {
                    stack_count: quantity as u16,
                    assimilation_prob: None,
                    mag_params: vec![],
                },
            },
            inventory_slot: 13,
            quantity,
            price,
        }
    }

    /// The listing is placed by the row's OWN stall slot, not by arrival
    /// order: a stall with a gap renders that gap, and a wholesale replace
    /// drops what the server dropped.
    #[test]
    fn rows_land_in_their_own_stall_slots_and_replace_the_grid() {
        let slots = rows_to_slots(&[row(3, 111, 2, 900), row(0, 222, 1, 12)], |id| {
            format!("item{id}")
        });
        assert_eq!(slots.len(), STALL_SLOTS);
        assert_eq!(slots[0].as_ref().map(|r| r.price), Some(12));
        assert_eq!(
            slots[3].as_ref().map(|r| r.name.clone()),
            Some("item111".into())
        );
        assert_eq!(slots[3].as_ref().map(|r| r.quantity), Some(2));
        assert!(slots[1].is_none(), "an unlisted slot stays empty");
        assert_eq!(slots.iter().filter(|s| s.is_some()).count(), 2);
        // the item is kept, not only the name derived from its ref: the
        // take-down carry draws its icon and a buyer takes it home
        assert_eq!(slots[3].as_ref().map(|r| r.item.ref_id), Some(111));
        assert_eq!(slots[0].as_ref().map(|r| r.item.ref_id), Some(222));
    }

    /// A row past the ten-slot capacity must not panic or land in slot 0.
    #[test]
    fn a_row_past_the_capacity_is_reported_and_not_wrapped() {
        let slots = rows_to_slots(&[row(200, 111, 1, 5)], |id| format!("item{id}"));
        assert!(slots.iter().all(Option::is_none));
    }

    /// 0xB0B4 branches on `result == 1`, not `== 2` — the two differ for every
    /// other result value, which is exactly where a copy-paste from the
    /// create/destroy acks would go wrong.
    #[test]
    fn buy_outcome_branches_on_result_one() {
        assert_eq!(
            buy_outcome(&StallBuyResponse {
                result: 1,
                stall_slot: Some(4),
                error_code: None,
            }),
            BuyOutcome::Bought(4)
        );
        assert_eq!(
            buy_outcome(&StallBuyResponse {
                result: 2,
                stall_slot: None,
                error_code: Some(0x3C11),
            }),
            BuyOutcome::Failed(0x3C11)
        );
        // result 3 is not `== 2`; it must still read as a failure
        assert_eq!(
            buy_outcome(&StallBuyResponse {
                result: 3,
                stall_slot: None,
                error_code: Some(0x3C0E),
            }),
            BuyOutcome::Failed(0x3C0E)
        );
        assert_eq!(
            buy_outcome(&StallBuyResponse {
                result: 1,
                stall_slot: None,
                error_code: None,
            }),
            BuyOutcome::Malformed
        );
    }

    /// A refused buy is told by its code. Runs the real system, so its
    /// parameters are validated as in the app.
    #[test]
    fn a_refused_buy_is_told_by_its_code() {
        let mut app = App::new();
        app.init_resource::<StallState>()
            .add_message::<StallBuyResponse>()
            .add_message::<Refusal>()
            .add_systems(Update, on_stall_buy_response);
        app.world_mut().write_message(StallBuyResponse {
            result: 2,
            stall_slot: None,
            error_code: Some(0x3C11),
        });
        app.update();
        assert_eq!(refusals_told(&mut app), [Refusal::Stall(0x3C11)]);
    }

    const POTION: i32 = 4;
    const OWNER: u32 = 77;

    /// A client at the stall systems, with a connection and a bag whose first
    /// free slot is 14.
    fn at_the_stall(state: StallState) -> (App, Entity, std::net::TcpStream) {
        use crate::assets::textdata::itemdata::ItemData;
        use crate::assets::textdata::test_row;
        use crate::plugins::textdata::ClientItemData;
        let mut potion = vec![String::from("0"); 161];
        for (at, type_id) in (9..).zip(["3", "3", "1", "1"]) {
            potion[at] = type_id.into();
        }
        let rows = [(POTION, test_row(potion))].into();
        let (connection, peer) = SilkroadConnection::loopback();
        let mut app = App::new();
        app.add_plugins(NetworkEntitiesPlugin)
            .insert_resource(state)
            .insert_resource(Tables {
                item_data: ClientItemData::from_data(ItemData(rows)),
                ..default()
            })
            .add_message::<StallTalkResponse>()
            .add_message::<StallEntityAction>()
            .add_message::<StallBuyResponse>()
            .add_message::<Refusal>()
            .add_systems(
                Update,
                (
                    on_stall_talk_response,
                    on_stall_buy_response,
                    on_stall_entity_action,
                )
                    .chain(),
            );
        app.world_mut().spawn((connection, AgentConnection));
        let mut bag = Inventory {
            slots: vec![None; 20],
            ..default()
        };
        bag.slots[13] = Some(row(13, POTION as u32, 9, 0).item);
        let player = app.world_mut().spawn((Player, bag)).id();
        (app, player, peer)
    }

    fn sent(app: &mut App) -> Vec<(u16, Vec<u8>)> {
        let mut connections = app.world_mut().query::<&SilkroadConnection>();
        connections.single(app.world()).expect("one").queued()
    }

    /// The refs and counts in the bag, by slot.
    fn bag(app: &App, player: Entity) -> Vec<(u8, u16)> {
        let bag = app.world().get::<Inventory>(player).expect("a bag");
        let held = bag.slots.iter().flatten();
        held.map(|item| match item.data {
            ItemTypeData::Expendable { stack_count, .. } => (item.slot, stack_count),
            _ => (item.slot, 1),
        })
        .collect()
    }

    /// The window opens with the answer to our 0x70B3, and shows the note and
    /// the rows of its snapshot under the title its owner carries.
    #[test]
    fn the_snapshot_opens_the_window() {
        let (mut app, ..) = at_the_stall(StallState::default());
        app.world_mut().spawn((
            NetworkId(OWNER),
            StallOwner {
                title: "Shop".into(),
                decoration_id: 0,
            },
        ));
        let snapshot = StallSnapshot {
            rows: vec![row(3, POTION as u32, 5, 120)],
            viewers: vec![8, 9],
        };
        let item_data = &app.world().resource::<Tables>().item_data;
        let raw_tail = snapshot.write(item_data).expect("the row can be written");
        app.world_mut().write_message(StallTalkResponse::Success {
            unique_id: OWNER,
            message: "Welcome".into(),
            is_open: true,
            flea_market_mode: 0,
            raw_tail,
        });

        app.update();

        let state = app.world().resource::<StallState>();
        assert!(state.open && !state.owner);
        assert_eq!(state.unique_id, Some(OWNER));
        assert_eq!((&*state.title, &*state.greeting), ("Shop", "Welcome"));
        assert_eq!(state.trading, StallTradingState::Open);
        let listed = state.slots[3].as_ref().expect("the row's own slot");
        assert_eq!((listed.quantity, listed.price), (5, 120));
    }

    #[test]
    fn a_refused_visit_opens_nothing_and_is_told_by_its_code() {
        let (mut app, ..) = at_the_stall(StallState::default());
        let refused = StallTalkResponse::try_from(Bytes::from_static(&[2, 0x16, 0x3C]));
        app.world_mut()
            .write_message(refused.expect("a refusal decodes"));

        app.update();

        assert!(!app.world().resource::<StallState>().open);
        assert_eq!(refusals_told(&mut app), [Refusal::Stall(0x3C16)]);
    }

    /// No bag packet comes with a sale: the buyer's client puts the row's item
    /// into its first free slot, next to the potions it has already, also when
    /// both frames arrive at once.
    #[test]
    fn a_buyer_takes_the_item_out_of_the_row() {
        let mut stall = StallState {
            open: true,
            unique_id: Some(OWNER),
            ..default()
        };
        stall.slots = rows_to_slots(&[row(0, POTION as u32, 5, 120)], |_| "Herb".into());
        let (mut app, player, _peer) = at_the_stall(stall);
        app.world_mut().write_message(StallBuyResponse {
            result: 1,
            stall_slot: Some(0),
            error_code: None,
        });
        app.world_mut().write_message(sold_out(0));

        app.update();

        assert_eq!(bag(&app, player), [(13, 9), (14, 5)]);
        assert!(app.world().resource::<StallState>().slots[0].is_none());
        assert_eq!(sent(&mut app), [], "it is not our stall to close");
    }

    /// The owner's client takes the sold item out of the bag, and closes the
    /// stall once nothing is left in it.
    #[test]
    fn an_owner_loses_the_sold_item_and_closes_the_empty_stall() {
        let mut stall = StallState {
            open: true,
            owner: true,
            ..default()
        };
        stall.slots = rows_to_slots(&[row(0, POTION as u32, 9, 120)], |_| "Herb".into());
        let (mut app, player, _peer) = at_the_stall(stall);
        app.world_mut().write_message(sold_out(0));

        app.update();

        assert_eq!(bag(&app, player), []);
        assert_eq!(sent(&mut app), [(0x70B2, vec![])]);
    }

    /// Bela bought what was in `stall_slot`, and nothing is left.
    fn sold_out(stall_slot: u8) -> StallEntityAction {
        StallEntityAction::Buy {
            stall_slot,
            buyer_name: "Bela".into(),
            by_network: false,
            raw_rows: Bytes::from_static(&[0xFF]),
        }
    }

    /// The client of who sold the last item closes the stall, so a slow frame gets the
    /// sale and the end at once.
    #[test]
    fn a_sale_counts_although_the_stall_closes_behind_it() {
        for owner in [false, true] {
            let mut app = hud_app();
            let mut bag = Inventory {
                slots: vec![None; 20],
                ..default()
            };
            if owner {
                bag.slots[13] = Some(row(13, POTION as u32, 9, 0).item);
            }
            let world = app.world_mut();
            let player = world.spawn((Player, bag)).id();
            *world.resource_mut::<StallState>() = StallState {
                open: true,
                unique_id: Some(7),
                owner,
                slots: rows_to_slots(&[row(0, POTION as u32, 9, 120)], |_| "Herb".into()),
                ..default()
            };
            if !owner {
                world.write_message(StallBuyResponse {
                    result: 1,
                    stall_slot: Some(0),
                    error_code: None,
                });
            }
            world.write_message(sold_out(0));
            world.write_message(EntityStallDestroy {
                unique_id: 7,
                error_code: 0x3C17,
            });

            app.update();

            let world = app.world();
            assert!(!world.resource::<StallState>().open);
            let bag = world.get::<Inventory>(player).unwrap();
            assert_eq!(bag.slots[13].is_some(), !owner);
        }
    }

    /// Whom the server has at no stall any more is not held at the window.
    #[test]
    fn a_visitor_taken_off_the_stall_loses_the_window() {
        let ends: [fn(&mut World); 4] = [
            |world| {
                world.write_message(GameReset { region: 0x61A7 });
            },
            |world| {
                world.write_message(CharacterDied { death_cause: 4 });
            },
            |world| {
                world.write_message(LogoutResponse {
                    result: 1,
                    countdown: Some(5),
                    mode: Some(1),
                    error: None,
                });
            },
            |world| {
                world.write_message(StallLeaveResponse {
                    result: 2,
                    error_code: Some(0x3C0F),
                });
            },
        ];
        for end in ends {
            let mut app = hud_app();
            app.world_mut().resource_mut::<StallState>().open = true;
            app.update();
            end(app.world_mut());

            app.update();

            assert!(!app.world().resource::<StallState>().open);
        }
    }

    /// The request the buy button builds: opcode 0x70B4, slot only — there is
    /// no quantity field on it (see the module note).
    #[test]
    fn a_buy_request_leaves_as_0x70b4_carrying_only_the_stall_slot() {
        let (opcode, body) = Packet::from(StallBuyRequest { stall_slot: 9 }).into_serialize();
        assert_eq!(opcode, 0x70B4);
        assert_eq!(&body[..], &[9u8][..]);
        // and the leave the close button sends is the empty-bodied 0x70B5
        let (opcode, body) = Packet::from(StallLeaveRequest).into_serialize();
        assert_eq!(opcode, 0x70B5);
        assert!(body.is_empty());
    }
}
