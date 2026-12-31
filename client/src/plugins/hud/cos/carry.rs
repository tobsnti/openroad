//! Items on their way in the bag of a COS, out of it and into it: dragged, or sent at once by
//! a click with Alt [F OpenVSRO, e404152d5: CIFCOSInventory, CIFInventory, CIFSlotWithHelp].
//! Between the bag of a transport and the player's nothing goes, and the server says so. It
//! also says what may not lie on the ground, and that is every good of a transport.

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::Button;

use packets::agent::character_data::InventoryItem;
use packets::agent::inventory::{
    InventoryOperationRequest, PetBagDropRequest, PetBagMoveRequest, PetBagPutRequest,
    PetBagTakeRequest,
};
use packets::agent::pet::COS_INVENTORY_PAGE_SLOTS;

use super::inventory::{CosBagPage, CosGridCell, ShownBag, CELL};
use super::model::{CosPage, CosWindowState};
use super::state::{Cos, CosState};
use crate::core::keys::{FixedKey, FixedKeys};
use crate::net::out::NetOut;
use crate::plugins::cursor::Carried;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::inventory::drop_item::let_go;
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::inventory::ui::{drag_ghost_bundle, end_carry, DragGhost, InventoryRoot};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::storage::model::HoverTeller;
use crate::plugins::hud::store::quick::{QuickHand, QuickTrade};
use crate::plugins::net::inventory::{stack_count, Inventory, BAG_FIRST_SLOT};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

/// Why an item is not even asked for: it may not be stored.
const NOT_STORED: Refusal = Refusal::ItemOperation(0x1843);

/// What is on the cursor out of the bag of a COS: whose bag, and which slot.
///
/// A window that takes it does so in `Update` and calls [`CosCarry::end`]. What nobody took,
/// [`finish_cos_carry`] puts down.
#[derive(Resource, Default)]
pub struct CosCarry(pub Option<(u32, u8)>);

impl CosCarry {
    /// The item and whose it is, as long as both are there.
    pub fn item<'a>(&self, state: &'a CosState) -> Option<(&'a Cos, &'a InventoryItem)> {
        let (cos, slot) = self.0?;
        let cos = state.get(cos)?;
        Some((cos, cos.bag_get(slot)?))
    }

    pub fn end(&mut self, ghosts: &Query<Entity, With<DragGhost>>, commands: &mut Commands) {
        self.0 = None;
        for ghost in ghosts.iter() {
            commands.entity(ghost).despawn();
        }
    }
}

/// The page with the bag of a COS, and what a gesture there asks the server for.
#[derive(SystemParam)]
pub struct CosBag<'w, 's> {
    window: Res<'w, CosWindowState>,
    shown: ShownBag<'w>,
    page: Res<'w, CosBagPage>,
    cells: Query<'w, 's, (&'static CosGridCell, &'static Hovered)>,
    inventories: Query<'w, 's, &'static Inventory, With<Player>>,
    tables: Res<'w, Tables>,
    keys: FixedKeys<'w, 's>,
    refusals: MessageWriter<'w, Refusal>,
    out: NetOut<'w, 's>,
}

impl CosBag<'_, '_> {
    /// The slot under the pointer.
    fn slot_below(&self) -> Option<u8> {
        let mut cells = self.cells.iter();
        let (cell, _) = cells.find(|(_, hovered)| hovered.get())?;
        Some(self.page.slot_of(cell.index))
    }

    fn alt(&self) -> bool {
        self.keys.held(FixedKey::Alt)
    }

    /// Asks for `item` of the bag of `cos` in the player's: in `slot`, or in the first free one.
    /// With none free the server says so.
    fn take(&self, cos: &Cos, item: &InventoryItem, slot: Option<u8>) {
        let inventory = self.inventories.single().ok();
        let slot = slot
            .or_else(|| inventory?.first_free_bag_slot())
            .unwrap_or(BAG_FIRST_SLOT);
        let to = (BagSide::Inventory, slot);
        self.send(cos.unique_id, (BagSide::Pet, item.slot), to, item);
    }

    /// Asks for the item in the player's slot `own` in `slot` of the shown bag.
    fn put(&mut self, own: u8, slot: u8) {
        let inventory = self.inventories.single().ok();
        let item = inventory.and_then(|inventory| inventory.get(own));
        let (Some(cos), Some(item)) = (self.shown.owner(), item) else {
            return;
        };
        let row = self.tables.item_data.get(&(item.ref_id as i32));
        if row.is_some_and(|row| !row.can_be_stored()) {
            self.refusals.write(NOT_STORED);
            return;
        }
        let from = (BagSide::Inventory, own);
        self.send(cos.unique_id, from, (BagSide::Pet, slot), item);
    }

    /// Whether a click on the player's slot `own` sent the item here instead of lifting it.
    pub fn put_by_alt(&mut self, own: u8) -> bool {
        let is_shown = self.window.open && self.window.page == CosPage::Inventory;
        let Some(cos) = self.shown.owner().filter(|_| is_shown && self.alt()) else {
            return false;
        };
        let mut on_page = (0..COS_INVENTORY_PAGE_SLOTS).map(|index| self.page.slot_of(index));
        let free = on_page
            .find(|slot| *slot < cos.body.inventory_size && cos.bag_get(*slot).is_none())
            .unwrap_or(0);
        self.put(own, free);
        true
    }

    fn send(&self, cos: u32, from: (BagSide, u8), to: (BagSide, u8), item: &InventoryItem) {
        let pieces = stack_count(item).unwrap_or(1);
        if let Some(request) = pet_bag_transfer(cos, from, to, pieces) {
            self.out.send(request);
        }
    }
}

/// A press on an item lifts it. With Alt it goes straight into the player's bag, if that is
/// open.
#[allow(clippy::too_many_arguments)]
pub fn on_cos_slot_press(
    press: On<PointerPress>,
    bag: CosBag,
    own: Res<InventoryState>,
    on_cursor: Query<(), With<Carried>>,
    mut quick: QuickHand,
    asset_server: Res<AssetServer>,
    cameras: Query<Entity, With<Camera2d>>,
    mut carry: ResMut<CosCarry>,
    mut commands: Commands,
) {
    // what is already on the cursor is put down
    if press.button != PointerButton::Primary || !on_cursor.is_empty() {
        return;
    }
    let (Ok((cell, _)), Some(cos)) = (bag.cells.get(press.entity), bag.shown.owner()) else {
        return;
    };
    let Some(item) = cos.bag_get(bag.page.slot_of(cell.index)) else {
        return;
    };
    let sale = QuickTrade::SellFrom {
        cos: cos.unique_id,
        slot: item.slot,
    };
    if quick.takes(sale) {
        return;
    }
    if bag.alt() {
        if own.open {
            bag.take(cos, item, None);
        }
        return;
    }
    let row = bag.tables.item_data.get(&(item.ref_id as i32));
    let (Some(icon), Ok(camera)) = (row.and_then(|row| row.icon_path()), cameras.single()) else {
        return;
    };
    carry.0 = Some((cos.unique_id, item.slot));
    commands.spawn(drag_ghost_bundle(
        "COS Drag Ghost",
        asset_server.load(icon),
        press.pointer.position,
        CELL * hud_scale(),
        camera,
    ));
}

/// Puts down what was lifted: in another slot of the bag, or in the player's. Anywhere else it
/// stays where it was. A button is pressed instead, so the pages can be turned on the way.
///
/// Runs in every scene: the COS is gone with the world, and the carry with it.
#[allow(clippy::too_many_arguments)]
pub fn finish_cos_carry(
    mouse: Res<ButtonInput<MouseButton>>,
    state: Res<CosState>,
    bag: CosBag,
    own: Res<InventoryState>,
    windows: Query<&Hovered, With<InventoryRoot>>,
    buttons: Query<&Hovered, With<Button>>,
    ghosts: Query<Entity, With<DragGhost>>,
    mut carry: ResMut<CosCarry>,
    mut commands: Commands,
) {
    if carry.0.is_none() {
        return;
    }
    let lifted = carry.item(&state);
    let Some((cos, item)) = lifted.filter(|_| !mouse.just_pressed(MouseButton::Right)) else {
        carry.end(&ghosts, &mut commands);
        return;
    };
    let target = bag.slot_below();
    // neither the press that lifted it puts it down, nor letting go where it lay
    let pressed = mouse.just_pressed(MouseButton::Left) && !carry.is_changed();
    let released = mouse.just_released(MouseButton::Left) && target != Some(item.slot);
    if !(pressed || released) || buttons.iter().any(|hovered| hovered.get()) {
        return;
    }
    let own_slot = own.hovered_slot.filter(|slot| *slot >= BAG_FIRST_SLOT);
    if let Some(target) = target {
        let (from, to) = ((BagSide::Pet, item.slot), (BagSide::Pet, target));
        bag.send(cos.unique_id, from, to, item);
    } else if own_slot.is_some() || windows.iter().any(|hovered| hovered.get()) {
        bag.take(cos, item, own_slot);
    }
    carry.end(&ghosts, &mut commands);
}

/// What is let go over the world is to lie on the ground.
pub fn throw_away(
    mouse: Res<ButtonInput<MouseButton>>,
    state: Res<CosState>,
    ghosts: Query<Entity, With<DragGhost>>,
    out: NetOut,
    mut carry: ResMut<CosCarry>,
    mut commands: Commands,
) {
    let Some((cos, item)) = carry.item(&state).filter(|_| let_go(&mouse)) else {
        return;
    };
    let request = PetBagDropRequest {
        cos_unique_id: cos.unique_id,
        slot: item.slot,
    };
    out.send(InventoryOperationRequest::PetToGround(request));
    carry.end(&ghosts, &mut commands);
}

/// The tooltip is about the item of the bag under the pointer, unless one is on the cursor.
pub fn tell_tooltip(bag: CosBag, mut tooltip: HoverTeller) {
    let slot = bag.slot_below();
    tooltip.tell(slot.and_then(|slot| bag.shown.owner()?.bag_get(slot)));
}

/// An item of the player's that is let go over the bag goes in there.
pub fn put_drop_on_cos(
    mouse: Res<ButtonInput<MouseButton>>,
    mut bag: CosBag,
    ghosts: Query<Entity, With<DragGhost>>,
    mut carried: ResMut<InventoryState>,
    mut commands: Commands,
) {
    let (Some(own), Some(slot)) = (carried.drag, bag.slot_below()) else {
        return;
    };
    if let_go(&mouse) {
        bag.put(own, slot);
        end_carry(&mut carried, &ghosts, &mut commands);
    }
}

/// Where a pet-bag transfer starts and ends. The three ops the pick pet
/// supports are exactly the three combinations of these two containers, minus
/// inventory→inventory (which is the ordinary 0x7034 move).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BagSide {
    Pet,
    Inventory,
}

/// Request a pet-bag transfer.
///
/// **Whole slots only**: ops 26/27 carry no quantity, so there is no split to
/// offer and none is sent. The move inside the bag names the whole stack, see
/// [`PetBagMoveRequest`].
pub fn pet_bag_transfer(
    cos_unique_id: u32,
    from: (BagSide, u8),
    to: (BagSide, u8),
    amount: u16,
) -> Option<InventoryOperationRequest> {
    match (from, to) {
        ((BagSide::Pet, source), (BagSide::Pet, target)) => {
            (source != target).then_some(InventoryOperationRequest::PetToPet(PetBagMoveRequest {
                cos_unique_id,
                source,
                target,
                amount,
            }))
        }
        ((BagSide::Pet, pet_slot), (BagSide::Inventory, inventory_slot)) => Some(
            InventoryOperationRequest::PetToInventory(PetBagTakeRequest {
                cos_unique_id,
                pet_slot,
                inventory_slot,
            }),
        ),
        ((BagSide::Inventory, inventory_slot), (BagSide::Pet, pet_slot)) => Some(
            InventoryOperationRequest::InventoryToPet(PetBagPutRequest {
                cos_unique_id,
                inventory_slot,
                pet_slot,
            }),
        ),
        // Inventory to inventory is not a pet op at all.
        ((BagSide::Inventory, _), (BagSide::Inventory, _)) => None,
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpStream;

    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::pet::CosKind;

    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::cos::ActiveCosList;
    use crate::plugins::hud::cos::info::test::wolf;
    use crate::plugins::hud::cos_command::CosBarSubject;
    use crate::plugins::hud::storage::model::StorageHoveredItem;
    use crate::plugins::hud::store::ui::testing::stack;
    use crate::plugins::textdata::ClientItemData;

    /// The bag of a grab pet is shown, with 5 pieces in slot 2. The player has one item that may
    /// be stored in slot 13 and one that may not in slot 14.
    fn open_bag() -> (World, TcpStream) {
        let (connection, peer) = SilkroadConnection::loopback();
        let mut world = World::new();
        world.spawn((connection, AgentConnection));

        let row = |can_borrow: &str| {
            let mut fields = vec![String::from("0"); 161];
            fields[19] = can_borrow.into();
            test_row(fields)
        };
        let rows = ItemData([(7, row("255")), (8, row("0"))].into());
        world.insert_resource(Tables {
            item_data: ClientItemData::from_data(rows),
            ..default()
        });

        let mut pet = wolf(0, None, None);
        pet.unique_id = 11;
        pet.kind = CosKind::GrabPet;
        pet.body.inventory_size = 28;
        pet.body.items = vec![InventoryItem {
            slot: 2,
            ..stack(7, 5)
        }];
        world.insert_resource(CosState { cos: vec![pet] });
        world.insert_resource(CosWindowState {
            open: true,
            page: CosPage::Inventory,
        });

        let mut slots = vec![None; 45];
        slots[13] = Some(stack(7, 1));
        slots[14] = Some(InventoryItem {
            slot: 14,
            ..stack(8, 1)
        });
        world.spawn((Player, Inventory { slots, ..default() }));

        world.init_resource::<CosBagPage>();
        world.init_resource::<CosBarSubject>();
        world.init_resource::<ActiveCosList>();
        world.init_resource::<InventoryState>();
        world.init_resource::<ButtonInput<KeyCode>>();
        world.init_resource::<Messages<Refusal>>();
        (world, peer)
    }

    /// The left button is let go.
    fn let_go_now(world: &mut World) {
        let mut mouse = ButtonInput::default();
        mouse.press(MouseButton::Left);
        mouse.release(MouseButton::Left);
        mouse.clear_just_pressed(MouseButton::Left);
        world.insert_resource(mouse);
    }

    fn sent(world: &mut World) -> Vec<(u16, Vec<u8>)> {
        let mut connections = world.query::<&SilkroadConnection>();
        connections.single(world).expect("the connection").queued()
    }

    #[test]
    fn what_is_let_go_goes_where_the_pointer_is() {
        let frame = |body: &[u8]| vec![(0x7034, body.to_vec())];
        for (cell, own_slot, over_window, frames, still_lifted) in [
            (
                Some(5),
                None,
                false,
                frame(&[16, 11, 0, 0, 0, 2, 5, 5, 0]),
                false,
            ),
            (Some(2), None, false, vec![], true),
            (
                None,
                Some(20),
                true,
                frame(&[26, 11, 0, 0, 0, 2, 20]),
                false,
            ),
            (None, None, true, frame(&[26, 11, 0, 0, 0, 2, 15]), false),
            (None, None, false, vec![], false),
        ] {
            let (mut world, _peer) = open_bag();
            if let Some(index) = cell {
                world.spawn((CosGridCell { index }, Hovered(true)));
            }
            world.resource_mut::<InventoryState>().hovered_slot = own_slot;
            world.spawn((InventoryRoot, Hovered(over_window)));
            world.insert_resource(CosCarry(Some((11, 2))));
            let ghost = world.spawn(DragGhost).id();
            let_go_now(&mut world);

            world
                .run_system_once(finish_cos_carry)
                .expect("the system runs");
            let over = format!("cell {cell:?}, slot {own_slot:?}, window: {over_window}");
            assert_eq!(sent(&mut world), frames, "{over}");
            assert_eq!(world.get_entity(ghost).is_ok(), still_lifted, "{over}");
        }
    }

    #[test]
    fn what_is_let_go_over_the_world_is_to_lie_there() {
        let (mut world, _peer) = open_bag();
        world.insert_resource(CosCarry(Some((11, 2))));
        let ghost = world.spawn(DragGhost).id();
        let_go_now(&mut world);

        world.run_system_once(throw_away).expect("the system runs");
        assert_eq!(sent(&mut world), [(0x7034, vec![18, 11, 0, 0, 0, 2])]);
        assert_eq!(world.resource::<CosCarry>().0, None);
        assert!(world.get_entity(ghost).is_err());
    }

    #[test]
    fn an_item_that_may_not_be_stored_stays_with_the_player() {
        let put = vec![(0x7034, vec![27, 11, 0, 0, 0, 13, 5])];
        for (own, frames, refused) in [(13, put, 0), (14, vec![], 1)] {
            let (mut world, _peer) = open_bag();
            world.spawn((CosGridCell { index: 5 }, Hovered(true)));
            world.resource_mut::<InventoryState>().drag = Some(own);
            let_go_now(&mut world);

            world
                .run_system_once(put_drop_on_cos)
                .expect("the system runs");
            assert_eq!(sent(&mut world), frames, "slot {own}");
            assert_eq!(world.resource::<Messages<Refusal>>().len(), refused);
            assert_eq!(world.resource::<InventoryState>().drag, None);
        }
    }

    #[test]
    fn a_click_with_alt_puts_the_item_in_the_first_free_slot() {
        let (mut world, _peer) = open_bag();
        let click = |world: &mut World| {
            world
                .run_system_once(|mut bag: CosBag| bag.put_by_alt(13))
                .expect("the system runs")
        };
        assert!(!click(&mut world), "without Alt it is lifted");
        world
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::AltLeft);
        assert!(click(&mut world));
        let first = vec![27, 11, 0, 0, 0, 13, 0];
        assert_eq!(sent(&mut world), [(0x7034, first)]);
    }

    #[test]
    fn the_tooltip_is_about_the_item_under_the_pointer() {
        for (index, lifted, told) in [(2, false, Some(5)), (2, true, None), (5, false, None)] {
            let (mut world, _peer) = open_bag();
            world.spawn((CosGridCell { index }, Hovered(true)));
            if lifted {
                world.spawn(DragGhost);
            }
            world.init_resource::<StorageHoveredItem>();

            world
                .run_system_once(tell_tooltip)
                .expect("the system runs");
            let item = world.resource::<StorageHoveredItem>().0.as_ref();
            let over = format!("cell {index}, lifted: {lifted}");
            assert_eq!(item.and_then(stack_count), told, "{over}");
        }
    }

    /// Each container pair maps to exactly one op, and the two that cross the
    /// boundary carry no quantity — ops 26/27 have no such field.
    #[test]
    fn each_container_pair_maps_to_its_own_op() {
        use BagSide::{Inventory, Pet};

        assert_eq!(
            pet_bag_transfer(11, (Pet, 1), (Pet, 2), 5),
            Some(InventoryOperationRequest::PetToPet(PetBagMoveRequest {
                cos_unique_id: 11,
                source: 1,
                target: 2,
                amount: 5,
            }))
        );
        assert_eq!(
            pet_bag_transfer(11, (Pet, 1), (Inventory, 13), 5),
            Some(InventoryOperationRequest::PetToInventory(
                PetBagTakeRequest {
                    cos_unique_id: 11,
                    pet_slot: 1,
                    inventory_slot: 13,
                }
            ))
        );
        assert_eq!(
            pet_bag_transfer(11, (Inventory, 13), (Pet, 1), 5),
            Some(InventoryOperationRequest::InventoryToPet(
                PetBagPutRequest {
                    cos_unique_id: 11,
                    inventory_slot: 13,
                    pet_slot: 1,
                }
            ))
        );
        // Not pet ops: a plain inventory move, and a no-op onto itself.
        assert_eq!(
            pet_bag_transfer(11, (Inventory, 1), (Inventory, 2), 1),
            None
        );
        assert_eq!(pet_bag_transfer(11, (Pet, 1), (Pet, 1), 1), None);
    }
}
