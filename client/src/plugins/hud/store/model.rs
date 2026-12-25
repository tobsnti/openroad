//! NPC store session state + buy/sell application.
//!
//! Idea: the dialog's "Trade in the shop." option emits `OpenStore`; the
//! session snapshot is built here from `ClientShops` (the denormalized
//! ref-shop chain keyed by the NPC's characterdata codename) and closed
//! whenever the underlying talk session ends. Buys and sells go out as the
//! EXPERIMENTAL 0x7034 op-8/op-9 requests and are **never** applied
//! optimistically: [`PendingStoreOp`] remembers what was requested, and the
//! 0xB034 ack applies it — inserting the bought item at the server-named
//! slots (best-effort tail decode, see `packets::agent::inventory`) or
//! shrinking the sold stack. Gold flows through the already-consumed 0x304E.
//! What was sold also goes to the end of the session's buyback tray. It holds
//! five, and out of a full one the oldest goes first, as in the server's list.

use bevy::prelude::*;

use packets::agent::character_data::{EquipmentData, InventoryItem, ItemTypeData, RentInfo};
use packets::agent::inventory::{
    InventoryOperationResponse, InventoryOperationResult, ItemRepairResponse, BUYBACK_SLOT_NONE,
};

use crate::assets::textdata::shops::ShopLayout;
use crate::plugins::error_text::{self, error_line};
use crate::plugins::hud::chat::model::{ChatHistory, ChatLine};
use crate::plugins::hud::npc_dialog::model::{NpcDialogState, OpenStore};
use crate::plugins::net::entities::{CharacterRef, DisplayName, NetworkId};
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::textdata::{ClientCharacterData, ClientItemData, ClientShops, ClientUiStrings};

#[derive(Resource, Default)]
pub struct StoreState {
    pub session: Option<StoreSession>,
}

/// The itemdata ref id of the shop good under the cursor, for the shared item
/// tooltip (`inventory::tooltip`).
///
/// A ref id and not an [`InventoryItem`] because a shop good is a CATALOG row,
/// not an instance: it has no opt level, no variance roll, no durability and
/// no magic options yet — those are rolled by the server at purchase. The
/// tooltip renders the type-level block for it (see `catalog_tooltip_lines`).
///
/// Deliberately its own resource rather than a field of [`StoreState`], for
/// the same reason [`super::super::storage::model::StorageHoveredItem`] is:
/// `sync_store_window` rebuilds the whole window when `StoreState` changes,
/// so hover state living there would respawn the grid on every mouse move.
#[derive(Resource, Default)]
pub struct StoreHoveredGood(pub Option<u32>);

#[derive(Clone, Debug)]
pub struct StoreSession {
    /// The NPC entity — kept for consumers that need more than the network
    /// id (e.g. a future face/portrait header).
    #[allow(dead_code)]
    pub npc: Entity,
    pub npc_id: u32,
    pub title: String,
    pub layout: ShopLayout,
    /// Tab within the current tab group.
    pub tab: usize,
    /// Spinner page — an index into `ui::page_entries` (tab group × slot
    /// chunk), NOT a raw group index.
    pub page: usize,
    /// The buyback tray: what this session sold, oldest first, at most
    /// [`BUYBACK_TRAY_DEPTH`]. A place in it is the index a
    /// `StoreBuyBackRequest` names.
    pub buyback: Vec<BuybackEntry>,
}

/// The 5 buyback slots the original tray holds (xBot
/// `PacketParser.cs:1872-1874`).
pub const BUYBACK_TRAY_DEPTH: usize = 5;

/// One item sitting in the buyback tray, as named by a sell ack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuybackEntry {
    pub ref_id: u32,
    pub quantity: u16,
}

/// The last store request sent, so the ack can be applied server-confirmed.
#[derive(Resource, Default)]
pub struct PendingStoreOp(pub Option<StoreOp>);

#[derive(Clone, Copy, Debug)]
pub enum StoreOp {
    Buy {
        ref_id: i32,
        opt_level: u8,
        /// The requested quantity; the ack echoes its own (authoritative)
        /// count, so this is Debug-log context only.
        #[allow(dead_code)]
        quantity: u16,
    },
    Sell {
        slot: u8,
        quantity: u16,
    },
}

/// Single-item repair armed: the "Repair" button was clicked and the next
/// click on an inventory slot sends the 0x703E One request (vanilla's
/// hammer-cursor mode, minus the cursor art for now). Cleared on use, on
/// store close, or by a non-slot click.
#[derive(Resource, Default)]
pub struct RepairMode(pub bool);

#[derive(Clone, Copy, Debug)]
pub enum RepairOp {
    One(u8),
    All,
}

/// The vanilla pre-repair confirmation msgbox (repairing costs gold):
/// Confirm sends the 0x703E request, Cancel just closes.
#[derive(Resource, Default)]
pub struct RepairConfirm {
    pub prompt: Option<RepairPrompt>,
}

#[derive(Clone, Debug)]
pub struct RepairPrompt {
    pub op: RepairOp,
    /// The msgbox body (UIIT_MSG_MSGBOX_REPAIR_ITEM for All, the item name
    /// for One).
    pub message: String,
    /// Durability-prorated cost estimate — the server's actual deduction
    /// (via 0x304E) is authoritative.
    pub cost: u64,
}

/// What the repair costs if the gold goes far enough, as the original shows it
/// and its server takes it [F OpenVSRO, e404152d5]: each lost point its share of
/// the item's CostRepair (col 27), and at least 1 gold. A broken item pays its
/// CostRevive (col 28) on top and gets one point for that.
pub fn repair_cost_estimate(
    inventory: &Inventory,
    item_data: &ClientItemData,
    magic_options: &crate::plugins::textdata::ClientMagicOptions,
    op: RepairOp,
) -> u64 {
    let slot_cost = |slot: u8| -> u64 {
        let Some(item) = inventory.get(slot) else {
            return 0;
        };
        let ItemTypeData::Equipment(eq) = &item.data else {
            return 0;
        };
        let Some(row) = item_data.get(&(item.ref_id as i32)) else {
            return 0;
        };
        let (Some(cost), Some(max)) = (
            row.cost_repair(),
            crate::plugins::net::inventory::max_durability(row, eq),
        ) else {
            return 0;
        };
        if eq.durability >= max {
            return 0;
        }
        let (left, revive) = match eq.durability {
            0 => (1, row.revive_cost()),
            left => (left, Some(0)),
        };
        let per_point = (cost as f64 / f64::from(max)).max(1.0);
        revive.map_or(0, |revive| {
            revive + (per_point * f64::from(max - left)) as u64
        })
    };
    match op {
        RepairOp::One(slot) => slot_cost(slot),
        RepairOp::All => inventory
            .damaged_slots(item_data, magic_options)
            .into_iter()
            .map(slot_cost)
            .sum(),
    }
}

/// 0xB03E ends a repair. What it changed was told before, the durability with
/// 0x3052 and the gold with 0x304E: the gold may have paid for a part only. So a
/// success changes nothing here, and a refusal shows its text, as in the original
/// [F OpenVSRO, e404152d5].
pub fn on_repair_response(
    mut reader: MessageReader<ItemRepairResponse>,
    ui: Res<ClientUiStrings>,
    mut history: ResMut<ChatHistory>,
) {
    for code in reader.read().filter_map(|msg| msg.error) {
        info!("store: repair refused, code {code:#06X}");
        if let Some(line) = error_line(error_text::INTERACTION, code, &ui) {
            history.push(ChatLine::system(line));
        }
    }
}

/// The repair mode + confirm dialog are bound to the store session.
pub fn clear_repair_mode_with_store(
    state: Res<StoreState>,
    mut repair: ResMut<RepairMode>,
    mut confirm: ResMut<RepairConfirm>,
) {
    if state.session.is_none() {
        if repair.0 {
            repair.0 = false;
        }
        if confirm.prompt.is_some() {
            confirm.prompt = None;
        }
    }
}

/// Open the store window for an NPC (dialog "Trade in the shop." option).
/// Vanilla flow: the shop swaps in for the dialog (hidden by the dialog ui
/// while a session is open — NOT state-closed, that would end the store via
/// [`close_store_with_dialog`]) and the inventory opens alongside, ready
/// for the drag-to-buy/sell carries.
pub fn open_store(
    mut requests: MessageReader<OpenStore>,
    npcs: Query<(&CharacterRef, &NetworkId, Option<&DisplayName>)>,
    char_data: Res<ClientCharacterData>,
    shops: Res<ClientShops>,
    mut state: ResMut<StoreState>,
    mut inventory: ResMut<crate::plugins::hud::inventory::model::InventoryState>,
) {
    for OpenStore { npc } in requests.read() {
        let Ok((char_ref, network_id, display_name)) = npcs.get(*npc) else {
            warn!("store: OpenStore for an entity without NPC identity");
            continue;
        };
        let Some(codename) = char_data
            .get(&(char_ref.0 as i32))
            .map(|row| row.code_name())
        else {
            warn!("store: no characterdata row for ref {}", char_ref.0);
            continue;
        };
        let Some(layout) = shops.shop_for_npc(codename) else {
            warn!("store: no shop data for {codename}");
            continue;
        };
        state.session = Some(StoreSession {
            npc: *npc,
            npc_id: network_id.0,
            title: display_name.map(|n| n.0.clone()).unwrap_or_default(),
            layout: layout.clone(),
            tab: 0,
            page: 0,
            buyback: Vec::new(),
        });
        inventory.open = true;
    }
}

/// The store lives inside the talk session: when the dialog closes (walked
/// away, deselected, ended), the store closes with it.
pub fn close_store_with_dialog(dialog: Res<NpcDialogState>, mut state: ResMut<StoreState>) {
    // Clear the session once the dialog no longer belongs to this NPC — not only
    // on Closed. A lingering session (shop used, then a different NPC's dialog
    // opens) otherwise deadlocks: `hide_dialog_while_store_open` hides the fresh
    // dialog and this never fired because the dialog was Open, not Closed (#217).
    if let Some(session) = state.session.as_ref() {
        if dialog.npc() != Some(session.npc) {
            state.session = None;
        }
    }
}

/// Apply the 0xB034 buy/sell acks against the pending request.
pub fn on_store_response(
    mut reader: MessageReader<InventoryOperationResponse>,
    mut pending: ResMut<PendingStoreOp>,
    mut store: ResMut<StoreState>,
    mut inventories: Query<&mut Inventory, With<Player>>,
    item_data: Res<ClientItemData>,
) {
    for msg in reader.read() {
        let Some(operation) = &msg.operation else {
            // rejections drop the pending op (the error itself is logged by
            // the inventory handler)
            if pending.0.take().is_some() {
                warn!("store: operation rejected (error {:?})", msg.error);
            }
            continue;
        };
        match operation {
            op @ InventoryOperationResult::Buy { tail } => {
                let Some(StoreOp::Buy {
                    ref_id, opt_level, ..
                }) = pending.0.take()
                else {
                    warn!("store: unsolicited 0xB034 buy ack");
                    continue;
                };
                let Some((slots, echoed_quantity)) = op.bought() else {
                    warn!(
                        "store: buy ack tail {} not understood — capture 0xB034 for decode \
                         (inventory now stale until next login)",
                        packets::hexdump(tail, 24)
                    );
                    continue;
                };
                let stackable = item_data
                    .get(&ref_id)
                    .and_then(|row| row.type_ids())
                    .map(|(_, tid2, _, _)| tid2 == 3)
                    .unwrap_or(false);
                for slot in slots {
                    let data = if stackable {
                        ItemTypeData::Expendable {
                            stack_count: echoed_quantity,
                            assimilation_prob: None,
                            mag_params: Vec::new(),
                        }
                    } else {
                        ItemTypeData::Equipment(EquipmentData {
                            opt_level,
                            variance: 0,
                            durability: 0,
                            mag_params: Vec::new(),
                            socket_tag: 1,
                            sockets: Vec::new(),
                            elixir_tag: 2,
                            adv_elixirs: Vec::new(),
                        })
                    };
                    debug!("store: bought ref {ref_id} x{echoed_quantity} into slot {slot}");
                    for mut inventory in inventories.iter_mut() {
                        inventory.gain_item(InventoryItem {
                            slot,
                            rent: RentInfo::default(),
                            ref_id: ref_id as u32,
                            data: data.clone(),
                        });
                    }
                }
            }
            op @ InventoryOperationResult::Sell { tail } => {
                let Some(StoreOp::Sell { slot, quantity }) = pending.0.take() else {
                    warn!("store: unsolicited 0xB034 sell ack");
                    continue;
                };
                let (slot, quantity) = op.sold().unwrap_or_else(|| {
                    debug!(
                        "store: sell ack tail {} not understood, applying the request",
                        packets::hexdump(tail, 24)
                    );
                    (slot, quantity)
                });
                debug!("store: sold x{quantity} from slot {slot}");
                let sold_ref_id = inventories
                    .iter()
                    .find_map(|inventory| inventory.get(slot).map(|item| item.ref_id));
                for mut inventory in inventories.iter_mut() {
                    inventory.remove_amount(slot, quantity);
                }
                if let (Some(session), Some(ref_id), Some((_, number))) =
                    (store.session.as_mut(), sold_ref_id, op.sold_buyback())
                {
                    let sold = BuybackEntry { ref_id, quantity };
                    record_buyback(&mut session.buyback, number, sold);
                }
            }
            _ => {}
        }
    }
}

/// Put a sold stack at the end of the tray; out of a full one the oldest goes
/// first, as in the server's list. The `number` of the sell ack only tells
/// whether that list took it ([`BUYBACK_SLOT_NONE`] if not).
fn record_buyback(tray: &mut Vec<BuybackEntry>, number: u8, sold: BuybackEntry) {
    if number == BUYBACK_SLOT_NONE {
        return;
    }
    if tray.len() == BUYBACK_TRAY_DEPTH {
        tray.remove(0);
    }
    tray.push(sold);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::textdata::itemdata::ItemData;

    /// A blade of 42 durability that costs 198 gold to repair, and 297 on top
    /// once it is broken: the server takes the same (`npc/repair.rs`).
    #[test]
    fn a_repair_costs_what_the_server_takes() {
        let mut columns = vec![String::from("0"); 161];
        let of_the_blade = [(9, 3), (10, 1), (11, 6), (23, 1), (27, 198), (28, 297)];
        for (column, value) in [(63, 42), (64, 42)].into_iter().chain(of_the_blade) {
            columns[column] = value.to_string();
        }
        let rows = [(107, crate::assets::textdata::test_row(columns))];
        let item_data = ClientItemData::from_data(ItemData(rows.into()));
        let blade = |slot, durability| {
            let blade = EquipmentData {
                opt_level: 0,
                variance: 0,
                durability,
                mag_params: Vec::new(),
                socket_tag: 1,
                sockets: Vec::new(),
                elixir_tag: 2,
                adv_elixirs: Vec::new(),
            };
            Some(InventoryItem {
                slot,
                rent: RentInfo::default(),
                ref_id: 107,
                data: ItemTypeData::Equipment(blade),
            })
        };
        let inventory = Inventory {
            slots: vec![blade(0, 32), blade(1, 0), blade(2, 42)],
            ..default()
        };
        let cost = |op| repair_cost_estimate(&inventory, &item_data, &default(), op);
        let each = [0, 1, 2].map(|slot| cost(RepairOp::One(slot)));
        assert_eq!(each, [47, 490, 0]);
        assert_eq!(cost(RepairOp::All), 537);
    }

    /// 0xB03E after a repair that went through says nothing, and what was
    /// refused is said in the original's words. A code without a text stays
    /// silent.
    #[test]
    fn a_repair_that_is_refused_says_why() {
        let mut app = App::new();
        app.init_resource::<ClientUiStrings>()
            .init_resource::<ChatHistory>()
            .add_message::<ItemRepairResponse>()
            .add_systems(Update, on_repair_response);
        for error in [None, Some(0x1C07), Some(0x1C09), Some(0x1C12)] {
            let result = if error.is_none() { 1 } else { 2 };
            let answer = ItemRepairResponse { result, error };
            app.world_mut().write_message(answer);
        }
        app.update();

        let history = app.world().resource::<ChatHistory>();
        let lines: Vec<&str> = history.iter().map(|line| line.text.as_str()).collect();
        let not_revived = "The selected item is unreproducable.";
        assert_eq!(lines, ["Not enough gold", not_revived]);
    }

    /// Seven sales, the second of which cannot be bought back: the tray keeps the
    /// last five of the others, the newest at the end.
    #[test]
    fn the_buyback_tray_keeps_the_last_five_sales_in_order() {
        let mut tray = Vec::new();
        let numbers = [1, BUYBACK_SLOT_NONE, 2, 3, 4, 5, 5];
        for (ref_id, number) in (1..).zip(numbers) {
            let sold = BuybackEntry {
                ref_id,
                quantity: 1,
            };
            record_buyback(&mut tray, number, sold);
        }
        let kept: Vec<u32> = tray.iter().map(|sold| sold.ref_id).collect();
        assert_eq!(kept, [3, 4, 5, 6, 7]);
    }
}
