//! What worn-down equipment shows in the window: the marks on the slots, and the
//! light over a slot whose item was repaired. And what a quickslot puts on.

use bevy::prelude::*;

use crate::core::hands::Hands;
use crate::net::out::NetOut;
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::hud::inventory::avatar;
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::inventory::ui::{
    wear_request, AvatarSlotCell, EquipSlotCell, InventoryGridCell, Wearer,
};
use crate::plugins::hud::slot::{repair_flash, SlotMark};
use crate::plugins::hud::underbar::cast::UseItemRequest;
use crate::plugins::net::entities::RemoteEntity;
use crate::plugins::net::inventory::{Inventory, BAG_FIRST_SLOT, SLOTS_PER_PAGE};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

/// The durability of the item in `slot` was `before` and is `now` (0x3052).
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DurabilityChanged {
    pub slot: u8,
    pub before: u32,
    pub now: u32,
}

/// The slot of the inventory that a cell of the bag shows on `page`.
pub(crate) fn bag_slot(cell: &InventoryGridCell, page: u8) -> u8 {
    BAG_FIRST_SLOT + page * SLOTS_PER_PAGE + cell.index
}

pub fn mark_slots(
    state: Res<InventoryState>,
    tables: Res<Tables>,
    inventories: Query<&Inventory, With<Player>>,
    wearer: Wearer,
    bag: Query<(&InventoryGridCell, &Children)>,
    gear: Query<(&EquipSlotCell, &Children)>,
    costumes: Query<(&AvatarSlotCell, &Children)>,
    mut marks: Query<&mut SlotMark>,
) {
    let Ok(inventory) = inventories.single() else {
        return;
    };
    let bag = bag
        .iter()
        .map(|(cell, children)| (inventory.get(bag_slot(cell, state.active_page)), children));
    let gear = gear
        .iter()
        .map(|(cell, children)| (inventory.get(cell.slot), children));
    let costumes = costumes.iter().map(|(cell, children)| {
        let costume = avatar::worn(inventory, &tables.item_data, cell.kind);
        (costume, children)
    });
    for (item, children) in bag.chain(gear).chain(costumes) {
        wearer.mark(item, inventory).put(children, &mut marks);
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

/// A quickslot with something to wear puts it on, but not while an NPC serves the player
/// [F OpenVSRO, e404152d5]. In a trade or at a stall it does.
pub fn wear_from_quickslot(
    mut uses: MessageReader<UseItemRequest>,
    hands: Option<Res<Hands>>,
    selected: Res<SelectedEntity>,
    kinds: Query<&RemoteEntity>,
    tables: Res<Tables>,
    inventories: Query<&Inventory, With<Player>>,
    out: NetOut,
) {
    let busy = hands.is_some_and(|hands| !hands.are_free());
    let talks =
        selected.0.and_then(|selected| kinds.get(selected).ok()) == Some(&RemoteEntity::Npc);
    let Ok(inventory) = inventories.single() else {
        return;
    };
    for request in uses.read().filter(|_| !(busy && talks)) {
        let item = request.item(inventory);
        // What is worn already stays on.
        let Some(item) = item.filter(|item| item.slot >= BAG_FIRST_SLOT) else {
            continue;
        };
        let row = tables.item_data.get(&(item.ref_id as i32));
        let type_ids = row.and_then(|row| row.type_ids());
        if let Some(asked) = type_ids.and_then(|ids| wear_request(item.slot, ids, inventory)) {
            out.send(asked);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::core::hands::HandsAppExt;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::queued;
    use crate::plugins::net::inventory::test::equipment;
    use crate::plugins::textdata::ClientItemData;

    /// The sword from slot 13 goes to the hand, except while a merchant serves the player.
    #[test]
    fn a_quickslot_puts_a_sword_on() {
        #[derive(Resource)]
        struct Busy;
        for (busy, with, worn, goes) in [
            (false, RemoteEntity::Npc, false, true),
            (true, RemoteEntity::Player, false, true),
            (true, RemoteEntity::Npc, false, false),
            (false, RemoteEntity::Npc, true, false),
        ] {
            let mut fields = vec![String::from("0"); 161];
            for (field, id) in (9..).zip([3, 1, 6, 2]) {
                fields[field] = id.to_string();
            }
            let items = ItemData([(1, test_row(fields))].into());
            let slot = if worn { 6 } else { 13 };
            let mut bag = Inventory {
                slots: vec![None; 45],
                ..default()
            };
            bag.slots[usize::from(slot)] = Some(equipment(slot, 0));
            let mut app = App::new();
            app.insert_resource(Tables {
                item_data: ClientItemData::from_data(items),
                ..default()
            })
            .add_message::<UseItemRequest>()
            .hold_hands_while(resource_exists::<Busy>)
            .add_systems(Update, wear_from_quickslot);
            if busy {
                app.insert_resource(Busy);
            }
            let world = app.world_mut();
            let selected = world.spawn(with).id();
            world.insert_resource(SelectedEntity(Some(selected)));
            world.spawn((Player, bag));
            let (connection, _peer) = SilkroadConnection::loopback();
            world.spawn((connection, AgentConnection));
            world.write_message(UseItemRequest {
                ref_id: 1,
                slot: None,
                target_slot: None,
            });

            app.update();

            let sent = queued::<AgentConnection>(app.world_mut());
            let to_the_hand = goes.then(|| (0x7034, vec![0, 13, 6, 1, 0]));
            assert_eq!(
                sent,
                Vec::from_iter(to_the_hand),
                "{with:?}, {busy}, {worn}"
            );
        }
    }
}
