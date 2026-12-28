//! What worn-down equipment shows in the window: the marks on the slots, and the
//! light over a slot whose item was repaired.

use bevy::prelude::*;

use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::inventory::ui::{EquipSlotCell, InventoryGridCell, Wearer};
use crate::plugins::hud::slot::{repair_flash, SlotMark};
use crate::plugins::net::inventory::{Inventory, BAG_FIRST_SLOT, SLOTS_PER_PAGE};
use crate::plugins::player::Player;

/// The durability of the item in `slot` was `before` and is `now` (0x3052).
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DurabilityChanged {
    pub slot: u8,
    pub before: u32,
    pub now: u32,
}

/// The slot of the inventory that a cell of the bag shows on `page`.
fn bag_slot(cell: &InventoryGridCell, page: u8) -> u8 {
    BAG_FIRST_SLOT + page * SLOTS_PER_PAGE + cell.index
}

pub fn mark_slots(
    state: Res<InventoryState>,
    inventories: Query<&Inventory, With<Player>>,
    wearer: Wearer,
    bag: Query<(&InventoryGridCell, &Children)>,
    gear: Query<(&EquipSlotCell, &Children)>,
    mut marks: Query<&mut SlotMark>,
) {
    let Ok(inventory) = inventories.single() else {
        return;
    };
    let bag = bag
        .iter()
        .map(|(cell, children)| (bag_slot(cell, state.active_page), children));
    let gear = gear.iter().map(|(cell, children)| (cell.slot, children));
    for (slot, children) in bag.chain(gear) {
        let mark = wearer.mark(inventory.get(slot), inventory);
        mark.put(children, &mut marks);
    }
}

pub fn flash_repaired(
    mut changes: MessageReader<DurabilityChanged>,
    state: Res<InventoryState>,
    bag: Query<(Entity, &InventoryGridCell)>,
    gear: Query<(Entity, &EquipSlotCell)>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for change in changes.read().filter(|change| change.now > change.before) {
        let in_bag = bag
            .iter()
            .filter(|(_, cell)| bag_slot(cell, state.active_page) == change.slot);
        let worn = gear.iter().filter(|(_, cell)| cell.slot == change.slot);
        let cells = in_bag
            .map(|(cell, _)| cell)
            .chain(worn.map(|(cell, _)| cell));
        for cell in cells {
            commands
                .entity(cell)
                .with_child(repair_flash(&asset_server));
        }
    }
}
