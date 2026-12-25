//! Items on their way between the bag and our side of a trade: dragged, or sent at once by a
//! click with Alt [F OpenVSRO, e404152d5: CIFExchange, CIFInventory, CIFSlotWithHelp].

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::Button;

use super::model::ExchangeState;
use super::offer;
use super::ui::{ExchangeSlotCell, ExchangeWindowRoot};
use crate::net::out::NetOut;
use crate::plugins::hud::inventory::drop_item::let_go;
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::inventory::ui::{
    drag_ghost_bundle, end_carry, DragGhost, InventoryRoot, DRAG_GHOST_SIZE,
};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

/// The item lifted from our offer, by its number there, while it is on the cursor.
#[derive(Resource, Default)]
pub struct TakeBack(Option<u8>);

/// The open trade, and what a gesture sends for it.
#[derive(SystemParam)]
pub struct Offer<'w, 's> {
    state: Res<'w, ExchangeState>,
    inventories: Query<'w, 's, &'static Inventory, With<Player>>,
    keys: Res<'w, ButtonInput<KeyCode>>,
    out: NetOut<'w, 's>,
}

impl Offer<'_, '_> {
    /// Whether the item in the bag's `slot` lies in our offer.
    pub fn holds(&self, slot: u8) -> bool {
        let session = self.state.session.as_ref();
        session.is_some_and(|session| session.offers(slot))
    }

    /// Puts the item in the bag's `slot` into our offer, if it may go there.
    fn put(&self, slot: u8) -> bool {
        let session = self
            .state
            .session
            .as_ref()
            .zip(self.inventories.single().ok());
        let request = session.and_then(|(session, bag)| offer::put(session, bag, slot));
        request.is_some_and(|request| {
            self.out.send(request);
            true
        })
    }

    /// Whether a click on the bag's `slot` offered the item instead of lifting it.
    pub fn put_by_alt(&self, slot: u8) -> bool {
        self.alt() && self.put(slot)
    }

    fn alt(&self) -> bool {
        self.keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight])
    }
}

/// A bag item let go over the trade window goes into our offer. One that may not is put back,
/// as over every window (`inventory::drop_item::put_back_over_windows`).
pub fn put_drop_on_exchange(
    mouse: Res<ButtonInput<MouseButton>>,
    windows: Query<&Hovered, With<ExchangeWindowRoot>>,
    buttons: Query<&Hovered, With<Button>>,
    offer: Offer,
    ghosts: Query<Entity, With<DragGhost>>,
    mut carried: ResMut<InventoryState>,
    mut commands: Commands,
) {
    // a button is pressed instead
    let over =
        windows.iter().any(|hovered| hovered.get()) && !buttons.iter().any(|hovered| hovered.get());
    if !let_go(&mouse) || !over {
        return;
    }
    if carried.drag.is_some_and(|slot| offer.put(slot)) {
        end_carry(&mut carried, &ghosts, &mut commands);
    }
}

/// A press on an item of our offer lifts it; with Alt it goes straight back into the bag.
#[allow(clippy::too_many_arguments)]
pub fn on_offered_press(
    mut press: On<PointerPress>,
    cells: Query<&ExchangeSlotCell>,
    offer: Offer,
    ghosts: Query<(), With<DragGhost>>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    cameras: Query<Entity, With<Camera2d>>,
    mut lifted: ResMut<TakeBack>,
    mut commands: Commands,
) {
    press.propagate(false);
    // what is already on the cursor is put down
    if press.button != PointerButton::Primary || !ghosts.is_empty() {
        return;
    }
    let (Some(session), Ok(cell)) = (&offer.state.session, cells.get(press.entity)) else {
        return;
    };
    let mut items = session.own_items.iter().map(|own| &own.item);
    let Some(item) = items.find(|item| usize::from(item.slot) == cell.index) else {
        return;
    };
    let Some(request) = offer::take_back(session, item.slot) else {
        return;
    };
    if offer.alt() {
        offer.out.send(request);
        return;
    }
    let row = tables.item_data.get(&(item.ref_id as i32));
    let (Some(icon), Ok(camera)) = (row.and_then(|row| row.icon_path()), cameras.single()) else {
        return;
    };
    lifted.0 = Some(item.slot);
    commands.spawn(drag_ghost_bundle(
        "Exchange Drag Ghost",
        asset_server.load(icon),
        press.pointer.position,
        DRAG_GHOST_SIZE * hud_scale(),
        camera,
    ));
}

/// Puts down the item lifted from our offer. Over the bag it leaves the offer, elsewhere it
/// stays offered. Released over the trade window it stays on the cursor: a click carries, too.
///
/// Runs in every scene: leaving the world ends the trade, and with it the carry.
pub fn finish_take_back(
    mouse: Res<ButtonInput<MouseButton>>,
    windows: Query<&Hovered, With<ExchangeWindowRoot>>,
    bags: Query<&Hovered, With<InventoryRoot>>,
    offer: Offer,
    ghosts: Query<Entity, With<DragGhost>>,
    mut lifted: ResMut<TakeBack>,
    mut commands: Commands,
) {
    let Some(number) = lifted.0 else {
        return;
    };
    let session = offer.state.session.as_ref();
    let request = session.and_then(|session| offer::take_back(session, number));

    // the press that lifted it does not put it down
    let pressed = mouse.just_pressed(MouseButton::Left) && !lifted.is_changed();
    let released =
        mouse.just_released(MouseButton::Left) && !windows.iter().any(|hovered| hovered.get());
    let dropped = pressed || released;
    let cancelled = mouse.just_pressed(MouseButton::Right) || request.is_none();
    if !dropped && !cancelled {
        return;
    }
    if let Some(request) = request.filter(|_| dropped && bags.iter().any(|bag| bag.get())) {
        offer.out.send(request);
    }
    lifted.0 = None;
    for ghost in ghosts.iter() {
        commands.entity(ghost).despawn();
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpStream;

    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::exchange::StagedItem;

    use super::super::model::test::item;
    use super::super::model::ExchangeSession;
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};

    /// An open trade: slots 20 and 21 of the bag are filled, and slot 20 is in our offer, as
    /// number 0.
    fn trade() -> (World, TcpStream) {
        let (connection, peer) = SilkroadConnection::loopback();
        let mut world = World::new();
        world.spawn((connection, AgentConnection));
        let mut slots = vec![None; 45];
        for slot in [20, 21] {
            slots[usize::from(slot)] = Some(item(slot, 42));
        }
        world.spawn((Player, Inventory { slots, ..default() }));
        world.insert_resource(ExchangeState {
            session: Some(ExchangeSession {
                own_items: vec![StagedItem {
                    bag_slot: 20,
                    item: item(0, 42),
                }],
                ..default()
            }),
        });
        world.init_resource::<ButtonInput<KeyCode>>();
        (world, peer)
    }

    fn sent(world: &mut World) -> Vec<(u16, Vec<u8>)> {
        let mut connections = world.query::<&SilkroadConnection>();
        connections.single(world).expect("the connection").queued()
    }

    #[test]
    fn a_click_with_alt_offers_the_item() {
        let (mut world, _peer) = trade();
        let mut click = |world: &mut World| {
            world
                .run_system_once(|offer: Offer| offer.put_by_alt(21))
                .expect("the system runs")
        };
        assert!(!click(&mut world), "without Alt it is lifted");
        world
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::AltLeft);
        assert!(click(&mut world));
        assert_eq!(sent(&mut world), [(0x7034, vec![4, 21])]);
    }

    #[test]
    fn an_offered_item_comes_back_over_the_bag_only() {
        for (over_bag, over_trade, frames, still_lifted) in [
            (true, false, vec![(0x7034, vec![5, 0])], false),
            (false, true, vec![], true),
            (false, false, vec![], false),
        ] {
            let (mut world, _peer) = trade();
            world.spawn((InventoryRoot, Hovered(over_bag)));
            world.spawn((ExchangeWindowRoot, Hovered(over_trade)));
            world.insert_resource(TakeBack(Some(0)));
            let ghost = world.spawn(DragGhost).id();
            let mut mouse = ButtonInput::default();
            mouse.press(MouseButton::Left);
            mouse.release(MouseButton::Left);
            mouse.clear_just_pressed(MouseButton::Left);
            world.insert_resource(mouse);

            world
                .run_system_once(finish_take_back)
                .expect("the system runs");
            let over = format!("over the bag: {over_bag}, over the trade: {over_trade}");
            assert_eq!(sent(&mut world), frames, "{over}");
            let lifted = world.resource::<TakeBack>().0.is_some();
            assert_eq!(lifted, still_lifted, "{over}");
            assert_eq!(world.get_entity(ghost).is_ok(), still_lifted, "{over}");
        }
    }
}
