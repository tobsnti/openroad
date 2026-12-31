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
//!
//! What was sold goes to the end of the buyback list too. It holds five, and out
//! of a full one the oldest goes first, as in the server's list. Like that one it
//! outlives the window: a place in it is what a `StoreBuyBackRequest` names.

use bevy::prelude::*;

use packets::agent::character_data::{InventoryItem, ItemClassResolver, ItemTypeData, RentInfo};
use packets::agent::inventory::{
    InventoryOperationResponse, InventoryOperationResult, ItemRepairResponse, StoreBuyBackResponse,
    BUYBACK_SLOT_NONE,
};

use super::closing::BargainSale;
use super::goods::is_for_a_sale;
use crate::assets::textdata::shops::{ShopCurrency, ShopLayout};
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::npc_dialog::model::{NpcDialogState, OpenStore};
use crate::plugins::hud::slot::ShownItem;
use crate::plugins::net::entities::{CharacterRef, DisplayName, NetworkId};
use crate::plugins::net::inventory::{max_durability, set_stack, Inventory};
use crate::plugins::player::Player;
use crate::plugins::textdata::{ClientItemData, Tables};

#[derive(Resource, Default)]
pub struct StoreState {
    pub session: Option<StoreSession>,
    /// What can be bought back, oldest first, at most [`BUYBACK_DEPTH`]: each
    /// item as it was, since the server names only its place when it comes back.
    pub buyback: Vec<InventoryItem>,
    /// What the 30 cells of the goods grid show, as `view.rs` works it out from the session.
    pub cells: Vec<Option<ShownItem>>,
    /// Whether the NPC repairs: the options its dialog lists include `npc_dialog::model::REPAIR`
    /// (`NpcDialogState::listed_offers`). The repair buttons are there only then.
    pub repair_offered: bool,
    /// Whether the player has an item that lost durability and can be repaired
    /// (`Inventory::damaged_slots` is not empty). The repair buttons are free only then.
    pub something_damaged: bool,
}

/// What the store window has under the cursor, for the shared item tooltip
/// (`inventory::tooltip`).
///
/// Deliberately its own resource rather than a field of [`StoreState`], for
/// the same reason [`super::super::storage::model::StorageHoveredItem`] is:
/// `sync_store_window` rebuilds the whole window when `StoreState` changes,
/// so hover state living there would respawn the grid on every mouse move.
#[derive(Resource, Default, PartialEq)]
pub enum StoreHover {
    #[default]
    Nothing,
    /// A good: its itemdata ref id and all that one costs. Not an
    /// [`InventoryItem`], because it is a CATALOG row and no instance: it has no
    /// opt level, no variance roll, no durability and no magic options yet —
    /// those are rolled by the server at purchase.
    Good {
        ref_id: u32,
        prices: Vec<(ShopCurrency, u64)>,
    },
    /// An item that can be bought back.
    Sold(InventoryItem),
}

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
}

/// How many items can be bought back, one for each slot of the strip (xBot
/// `PacketParser.cs:1872-1874`).
const BUYBACK_DEPTH: usize = 5;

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
        let max = max_durability(row, eq, magic_options);
        let (Some(cost), Some(max)) = (row.cost_repair(), max) else {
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
/// success changes nothing here, and a refusal is told, as in the original
/// [F OpenVSRO, e404152d5].
pub fn on_repair_response(
    mut reader: MessageReader<ItemRepairResponse>,
    mut refusals: MessageWriter<Refusal>,
) {
    for code in reader.read().filter_map(|msg| msg.error) {
        info!("store: repair refused, code {code:#06X}");
        refusals.write(Refusal::Interaction(code));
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
/// for the drag-to-buy/sell carries. At a trader that is the bag of the
/// transport (see [`super::goods::open_transport_bag`]).
pub fn open_store(
    mut requests: MessageReader<OpenStore>,
    npcs: Query<(&CharacterRef, &NetworkId, Option<&DisplayName>)>,
    tables: Res<Tables>,
    mut state: ResMut<StoreState>,
    mut inventory: ResMut<crate::plugins::hud::inventory::model::InventoryState>,
    mut sale: ResMut<BargainSale>,
) {
    let char_data = &tables.character_data;
    let shops = &tables.shops;
    for OpenStore { npc, bargains } in requests.read() {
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
        let mut layout = layout.clone();
        let has_sale = *bargains == Some(true);
        if !has_sale {
            for tab in layout.pages.iter_mut().flat_map(|page| &mut page.tabs) {
                tab.goods.retain(|good| {
                    let ref_id = tables.item_index.id(&good.item_codename);
                    !ref_id.is_some_and(|ref_id| is_for_a_sale(&tables.item_data, ref_id as u32))
                });
            }
        }
        *sale = BargainSale::of_store(has_sale);
        state.session = Some(StoreSession {
            npc: *npc,
            npc_id: network_id.0,
            title: display_name.map(|n| n.0.clone()).unwrap_or_default(),
            layout,
            tab: 0,
            page: 0,
        });
        inventory.open = bargains.is_none();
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

/// Apply the 0xB034 buy/sell acks against the pending request, and the answer
/// to a buy-back, which names all it changes.
pub fn on_store_response(
    mut reader: MessageReader<InventoryOperationResponse>,
    mut pending: ResMut<PendingStoreOp>,
    mut store: ResMut<StoreState>,
    mut inventories: Query<&mut Inventory, With<Player>>,
    tables: Res<Tables>,
) {
    let item_data = &tables.item_data;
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
            op @ (InventoryOperationResult::Buy { .. }
            | InventoryOperationResult::BuyForTokens { .. }) => {
                let Some(StoreOp::Buy {
                    ref_id, opt_level, ..
                }) = pending.0.take()
                else {
                    warn!("store: unsolicited 0xB034 buy ack");
                    continue;
                };
                let Some((slots, quantity)) = op.bought() else {
                    warn!(
                        "store: {op:?} not understood — capture 0xB034 for decode \
                         (inventory now stale until next login)"
                    );
                    continue;
                };
                // One stack in one slot, or one piece in each.
                let count = quantity / (slots.len() as u16).max(1);
                let class = item_data.item_class(ref_id as u32);
                let mut data =
                    ItemTypeData::new_item(class, count, 0).unwrap_or(ItemTypeData::Unknown);
                if let (ItemTypeData::Equipment(equipment), Some(row)) =
                    (&mut data, item_data.get(&ref_id))
                {
                    equipment.opt_level = opt_level;
                    let whole = max_durability(row, equipment, &tables.magic_options);
                    equipment.durability = whole.unwrap_or(0);
                }
                debug!("store: bought ref {ref_id} x{quantity} into slots {slots:?}");
                for slot in slots {
                    for mut inventory in inventories.iter_mut() {
                        inventory.gain_item(InventoryItem {
                            slot,
                            rent: RentInfo::default(),
                            ref_id: ref_id as u32,
                            data: data.clone(),
                        });
                    }
                }
                if let InventoryOperationResult::BuyForTokens { left, .. } = op {
                    for mut inventory in inventories.iter_mut() {
                        for &(slot, count) in left {
                            inventory.set_stack_count(slot, count);
                        }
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
                let sold = inventories
                    .iter()
                    .find_map(|inventory| inventory.get(slot).cloned());
                for mut inventory in inventories.iter_mut() {
                    inventory.remove_amount(slot, quantity);
                }
                if let (Some(mut sold), Some((_, number))) = (sold, op.sold_buyback()) {
                    set_stack(Some(&mut sold), quantity);
                    record_buyback(&mut store.buyback, number, sold);
                }
            }
            InventoryOperationResult::BuyBack {
                slot,
                slot_buyback,
                quantity,
            } => {
                let index = usize::from(*slot_buyback);
                if index >= store.buyback.len() {
                    warn!("store: bought back number {index}, which the list does not hold");
                    continue;
                }
                let mut item = store.buyback.remove(index);
                item.slot = *slot;
                set_stack(Some(&mut item), *quantity);
                for mut inventory in inventories.iter_mut() {
                    inventory.gain_item(item.clone());
                }
            }
            _ => {}
        }
    }
}

/// Put a sold stack at the end of the list; out of a full one the oldest goes
/// first, as in the server's. The `number` of the sell ack only tells whether
/// that one took it ([`BUYBACK_SLOT_NONE`] if not).
pub(super) fn record_buyback(list: &mut Vec<InventoryItem>, number: u8, sold: InventoryItem) {
    if number == BUYBACK_SLOT_NONE {
        return;
    }
    if list.len() == BUYBACK_DEPTH {
        list.remove(0);
    }
    list.push(sold);
}

/// 0xB168 refuses a buy-back. One that went through is answered with 0xB034 alone.
pub fn on_buyback_refused(
    mut reader: MessageReader<StoreBuyBackResponse>,
    mut refusals: MessageWriter<Refusal>,
) {
    for code in reader.read().filter_map(|msg| msg.error) {
        info!("store: buy-back refused, code {code:#06X}");
        refusals.write(Refusal::ItemOperation(code));
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use packets::agent::character_data::MagicParam;

    use super::*;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::magicoption::MagicOptionData;
    use crate::assets::textdata::shops::ShopTable;
    use crate::assets::textdata::test_row;
    use crate::plugins::error_text::refusals_told;
    use crate::plugins::hud::inventory::model::InventoryState;
    use crate::plugins::hud::store::ui::testing::store;
    use crate::plugins::textdata::{
        ClientCharacterData, ClientItemIndex, ClientMagicOptions, ClientShops,
    };

    const BLADE: u32 = 107;
    const POTION: u32 = 4;

    /// The player's own bag opens too, but not at a trader, who trades with the transport.
    #[test]
    fn the_goods_of_a_sale_are_not_in_the_store_without_one() {
        let good = |tid4: &str| {
            let mut fields = vec![String::from("0"); 161];
            for (column, value) in [(9, "3"), (10, "3"), (11, "8"), (12, tid4)] {
                fields[column] = value.into();
            }
            test_row(fields)
        };
        let goods = ItemData([(1, good("1")), (2, good("2"))].into());
        let ids = [("ITEM_SILK", 1), ("ITEM_SALE", 2)];
        let ids = ids.map(|(code, id)| (code.to_owned(), id));
        let mut trader = vec![String::from("0"); 105];
        trader[2] = "NPC_CH_SPECIAL".into();
        let traders = CharacterData([(3, test_row(trader))].into());
        let stores = [(
            "NPC_CH_SPECIAL".to_owned(),
            store(&["ITEM_SILK", "ITEM_SALE"]),
        )];
        let mut world = World::new();
        world.insert_resource(Tables {
            character_data: ClientCharacterData::from_table(traders),
            item_data: ClientItemData::from_data(goods),
            item_index: ClientItemIndex::from_pairs(ids),
            shops: ClientShops::from_table(ShopTable {
                by_npc: stores.into(),
                ..default()
            }),
            ..default()
        });
        world.init_resource::<StoreState>();
        world.init_resource::<InventoryState>();
        world.init_resource::<BargainSale>();
        let npc = world.spawn((CharacterRef(3), NetworkId(7))).id();
        for (bargains, goods, own_bag) in [
            (None, &["ITEM_SILK"][..], true),
            (Some(false), &["ITEM_SILK"], false),
            (Some(true), &["ITEM_SILK", "ITEM_SALE"], false),
        ] {
            world.insert_resource(Messages::<OpenStore>::default());
            world.write_message(OpenStore { npc, bargains });

            world.run_system_once(open_store).expect("the system runs");
            let session = world.resource::<StoreState>().session.as_ref();
            let shown = &session.expect("the store").layout.pages[0].tabs[0].goods;
            let shown = shown.iter().map(|good| good.item_codename.as_str());
            assert_eq!(shown.collect::<Vec<_>>(), goods);
            assert_eq!(world.resource::<InventoryState>().open, own_bag);
        }
    }

    /// A blade of 42 durability that costs 198 gold to repair and 297 on top
    /// once it is broken, and a potion.
    fn item_data() -> ClientItemData {
        let of_the_blade = [
            (9, 3),
            (10, 1),
            (11, 6),
            (23, 1),
            (27, 198),
            (28, 297),
            (63, 42),
            (64, 42),
        ];
        let of_the_potion = [(9, 3), (10, 3), (11, 1), (12, 1)];
        let row = |values: &[(usize, u32)]| {
            let mut columns = vec![String::from("0"); 161];
            for (column, value) in values {
                columns[*column] = value.to_string();
            }
            test_row(columns)
        };
        let rows = [
            (BLADE as i32, row(&of_the_blade)),
            (POTION as i32, row(&of_the_potion)),
        ];
        ClientItemData::from_data(ItemData(rows.into()))
    }

    fn item(slot: u8, ref_id: u32, count: u16, durability: u32) -> InventoryItem {
        let class = item_data().item_class(ref_id);
        InventoryItem {
            slot,
            rent: RentInfo::default(),
            ref_id,
            data: ItemTypeData::new_item(class, count, durability).unwrap(),
        }
    }

    fn blade(slot: u8, durability: u32) -> InventoryItem {
        item(slot, BLADE, 1, durability)
    }

    fn potions(slot: u8, count: u16) -> InventoryItem {
        item(slot, POTION, count, 0)
    }

    /// A player with `bag` behind the 13 slots of what it wears.
    fn app_with_bag(bag: Vec<Option<InventoryItem>>) -> App {
        let mut app = App::new();
        app.init_resource::<StoreState>()
            .init_resource::<PendingStoreOp>()
            .insert_resource(crate::plugins::textdata::Tables {
                item_data: item_data(),
                ..Default::default()
            })
            .add_message::<InventoryOperationResponse>()
            .add_systems(Update, on_store_response);
        let mut slots = vec![None; 13];
        slots.extend(bag);
        app.world_mut()
            .spawn((Player, Inventory { slots, ..default() }));
        app
    }

    /// The bag after the server answered `asked` with `operation`.
    fn bag_after(
        app: &mut App,
        asked: Option<StoreOp>,
        operation: InventoryOperationResult,
    ) -> Vec<Option<InventoryItem>> {
        app.world_mut().resource_mut::<PendingStoreOp>().0 = asked;
        app.world_mut().write_message(InventoryOperationResponse {
            result: 1,
            operation: Some(operation),
            error: None,
        });
        app.update();
        let mut inventories = app.world_mut().query::<&Inventory>();
        let inventory = inventories.single(app.world()).unwrap();
        inventory.slots[13..].to_vec()
    }

    /// A worn, a broken and a whole blade: the server takes the same
    /// (`npc/repair.rs`).
    #[test]
    fn a_repair_costs_what_the_server_takes() {
        let worn = [(0, 32), (1, 0), (2, 42)].map(|(slot, durability)| blade(slot, durability));
        let inventory = Inventory {
            slots: worn.map(Some).into(),
            ..default()
        };
        let cost = |op| repair_cost_estimate(&inventory, &item_data(), &default(), op);
        let each = [0, 1, 2].map(|slot| cost(RepairOp::One(slot)));
        assert_eq!(each, [47, 490, 0]);
        assert_eq!(cost(RepairOp::All), 537);
    }

    /// A blade that lost 40 percent of its 42 points for good is whole with 26, and one
    /// that lasts 50 percent longer is worn with 42.
    #[test]
    fn a_repair_goes_by_what_blue_values_leave_of_the_durability() {
        let options = [("3", "MATTR_DEC_MAXDUR"), ("80", "MATTR_DUR")];
        let options = options.map(|(id, name)| {
            let mut columns = ["0"; 49];
            (columns[0], columns[1], columns[2]) = ("1", id, name);
            columns.join("\t")
        });
        let options = MagicOptionData::parse(&options.join("\n")).unwrap();
        let options = ClientMagicOptions::from_data(options);
        let with = |slot, durability, kind, value| {
            let mut blade = blade(slot, durability);
            if let ItemTypeData::Equipment(equipment) = &mut blade.data {
                equipment.mag_params = vec![MagicParam { kind, value }];
            }
            Some(blade)
        };
        let inventory = Inventory {
            slots: vec![with(0, 26, 3, 40), with(1, 42, 80, 50)],
            ..default()
        };
        assert_eq!(inventory.damaged_slots(&item_data(), &options), [1]);
        let cost = |op| repair_cost_estimate(&inventory, &item_data(), &options, op);
        assert_eq!(cost(RepairOp::One(0)), 0);
        assert_eq!(cost(RepairOp::One(1)), 66);
    }

    /// 0xB03E after a repair that went through says nothing, and one that was
    /// refused is told by its code.
    #[test]
    fn a_repair_that_is_refused_is_told_by_its_code() {
        let mut app = App::new();
        app.add_message::<ItemRepairResponse>()
            .add_message::<Refusal>()
            .add_systems(Update, on_repair_response);
        for (result, error) in [(1, None), (2, Some(0x1C07))] {
            let answer = ItemRepairResponse { result, error };
            app.world_mut().write_message(answer);
        }
        app.update();
        assert_eq!(refusals_told(&mut app), [Refusal::Interaction(0x1C07)]);
    }

    /// Seven sales, the second of which cannot be bought back: the list keeps the
    /// last five of the others, the newest at the end.
    #[test]
    fn the_buyback_list_keeps_the_last_five_sales_in_order() {
        let mut list = Vec::new();
        let numbers = [1, BUYBACK_SLOT_NONE, 2, 3, 4, 5, 5];
        for (slot, number) in (1..).zip(numbers) {
            record_buyback(&mut list, number, blade(slot, 42));
        }
        let kept: Vec<u8> = list.iter().map(|sold| sold.slot).collect();
        assert_eq!(kept, [3, 4, 5, 6, 7]);
    }

    /// Two blades come whole, and so do two pieces of a good that stacks but
    /// lands piece by piece: one to a slot. Seven potions of a stack share one.
    #[test]
    fn what_was_bought_is_new_and_lies_as_the_server_put_it() {
        let mut app = app_with_bag(vec![None; 5]);
        let mut buy = |ref_id: u32, slots: &[u8], quantity| {
            let asked = StoreOp::Buy {
                ref_id: ref_id as i32,
                opt_level: 0,
                quantity,
            };
            let bought = InventoryOperationResult::buy(0, 0, slots, quantity);
            bag_after(&mut app, Some(asked), bought)
        };
        buy(BLADE, &[13, 14], 2);
        buy(POTION, &[15, 16], 2);
        let bag = buy(POTION, &[17], 7);
        let bought = [
            blade(13, 42),
            blade(14, 42),
            potions(15, 1),
            potions(16, 1),
            potions(17, 7),
        ];
        assert_eq!(bag, bought.map(Some));
    }

    /// One stack of tokens is gone and one has three left.
    #[test]
    fn a_good_for_tokens_takes_them_out_of_the_bag() {
        let mut app = app_with_bag(vec![Some(potions(13, 4)), Some(potions(14, 5))]);
        let asked = StoreOp::Buy {
            ref_id: BLADE as i32,
            opt_level: 0,
            quantity: 1,
        };
        let bought = InventoryOperationResult::BuyForTokens {
            tab: 0,
            slot: 0,
            destinations: vec![15],
            quantity: 1,
            left: vec![(13, 0), (14, 3)],
        };
        let bag = bag_after(&mut app, Some(asked), bought);
        assert_eq!(bag, [None, Some(potions(14, 3)), Some(blade(15, 42))]);
    }

    /// A worn blade and a part of a stack are sold and bought back: each comes
    /// back as it was sold, into the slot the server names, and leaves the list.
    /// No store window has to be open for it.
    #[test]
    fn what_was_sold_comes_back_as_it_was() {
        let mut app = app_with_bag(vec![Some(blade(13, 32)), Some(potions(14, 50))]);
        for (slot, quantity, number) in [(13, 1, 1), (14, 30, 2)] {
            let sale = InventoryOperationResult::sell(slot, quantity, 0xD7, number);
            bag_after(&mut app, Some(StoreOp::Sell { slot, quantity }), sale);
        }
        let blade_back = InventoryOperationResult::BuyBack {
            slot: 15,
            slot_buyback: 0,
            quantity: 1,
        };
        let bag = bag_after(&mut app, None, blade_back);
        assert_eq!(bag, [None, Some(potions(14, 20)), Some(blade(15, 32))]);
        let list = |app: &App| app.world().resource::<StoreState>().buyback.clone();
        assert_eq!(list(&app), [potions(14, 30)]);
        let potions_back = InventoryOperationResult::BuyBack {
            slot: 13,
            slot_buyback: 0,
            quantity: 30,
        };
        let bag = bag_after(&mut app, None, potions_back);
        assert_eq!(bag[0], Some(potions(13, 30)));
        assert!(list(&app).is_empty());
    }

    /// A refused buy-back is told like a refused repair, out of another category.
    #[test]
    fn a_buy_back_that_is_refused_is_told_by_its_code() {
        let mut app = App::new();
        app.add_message::<StoreBuyBackResponse>()
            .add_message::<Refusal>()
            .add_systems(Update, on_buyback_refused);
        app.world_mut().write_message(StoreBuyBackResponse {
            result: 2,
            error: Some(0x18D3),
        });
        app.update();
        assert_eq!(refusals_told(&mut app), [Refusal::ItemOperation(0x18D3)]);
    }
}
