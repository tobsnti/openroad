//! The items with which a guild posts guards in its fortress, and with which it brings monsters
//! and sets up flags there in the war.
//!
//! Idea: the use of one names the fortress and the spot in it ([`MeantSpot`]), so it goes out from
//! here and not with the items that say nothing more. Whether anything may stand there, and
//! whether the player may put it there, says the server.

use bevy::prelude::*;
use packets::agent::prelude::ItemUseRequest;

use crate::plugins::error_text::Refusal;
use crate::plugins::hud::underbar::cast::{pack_type_id, ItemUses, UseItemRequest};
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::placing::MeantSpot;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

/// The type ids of these items.
pub const TABLET: (u32, u32, u32, u32) = (3, 3, 3, 6);
pub const GUARD: (u32, u32, u32, u32) = (3, 3, 3, 7);
pub const FLAG: (u32, u32, u32, u32) = (3, 3, 3, 9);

/// What it is refused with outside the fortresses [F OpenVSRO, e404152d5].
const NO_FORTRESS: Refusal = Refusal::ItemOperation(0x18D7);

pub(super) fn post_guards(
    mut requests: MessageReader<UseItemRequest>,
    bags: Query<&Inventory, With<Player>>,
    spot: MeantSpot,
    tables: Res<Tables>,
    mut refusals: MessageWriter<Refusal>,
    mut uses: ItemUses,
) {
    for used in requests.read() {
        let Some(item) = bags.single().ok().and_then(|bag| used.item(bag)) else {
            continue;
        };
        let row = tables.item_data.get(&(item.ref_id as i32));
        let Some(type_ids @ (TABLET | GUARD | FLAG)) = row.and_then(|row| row.type_ids()) else {
            continue;
        };
        let there = spot.get().and_then(|(region, spot)| {
            let fortress = tables.fortress_places.fortress_at(region)?;
            Some((fortress, region, spot))
        });
        let Some((fortress, region, spot)) = there else {
            refusals.write(NO_FORTRESS);
            continue;
        };
        let (t1, t2, t3, t4) = type_ids;
        let request = ItemUseRequest::WithSpot {
            slot: item.slot,
            type_id: pack_type_id(t1, t2, t3, t4),
            fortress,
            region,
            spot,
        };
        uses.send(item.ref_id, request);
    }
}

#[cfg(test)]
mod tests {
    use bevy::picking::hover::HoverMap;
    use packets::agent::character_data::InventoryItem;

    use super::*;
    use crate::assets::bms::BmsAsset;
    use crate::assets::nvm::NvmAsset;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::siegeplaces::FortressPlaces;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::config::tests::example_config;
    use crate::plugins::hud::store::ui::testing::stack;
    use crate::plugins::hud::system_message::model::SystemMessageLog;
    use crate::plugins::hud::underbar::cast::ItemUseGate;
    use crate::plugins::textdata::ClientItemData;
    use crate::plugins::world_origin::WorldOrigin;
    use crate::scenes::game_scene::to_server_position;

    /// A tablet, an item for a guard and a flag of the user's data, by the last of their type ids
    /// and by all four.
    const ITEMS: [(u32, &str, u16); 3] = [
        (10_588, "6", 0x31EC),
        (10_589, "7", 0x39EC),
        (10_592, "9", 0x49EC),
    ];

    /// He uses the item, and that goes out or is refused.
    fn uses(app: &mut App, item: u32) -> (Vec<(u16, Vec<u8>)>, Vec<Refusal>) {
        app.world_mut().write_message(UseItemRequest {
            ref_id: item,
            slot: None,
            target_slot: None,
        });
        app.update();
        let world = app.world_mut();
        let refusals = world.resource_mut::<Messages<Refusal>>().drain().collect();
        let mut servers = world.query::<&SilkroadConnection>();
        (servers.single(world).unwrap().queued(), refusals)
    }

    #[test]
    fn the_item_names_the_fortress_and_the_spot_of_the_player() {
        let rows = ITEMS.map(|(item, kind, _)| {
            let mut row = vec![String::from("0"); 161];
            row.splice(9..13, ["3", "3", "3", kind].map(String::from));
            (item as i32, test_row(row))
        });
        let at = Vec3::new(10.0, 0.0, 20.0);
        let mut bag = Inventory {
            slots: vec![None; 45],
            ..default()
        };
        for (slot, (item, ..)) in (13..).zip(ITEMS) {
            let item = InventoryItem {
                slot,
                ..stack(item, 1)
            };
            bag.slots[usize::from(slot)] = Some(item);
        }

        let mut app = App::new();
        app.insert_resource(Tables {
            item_data: ClientItemData::from_data(ItemData(rows.into())),
            ..default()
        })
        .insert_resource(example_config())
        .init_resource::<Assets<BmsAsset>>()
        .init_resource::<Assets<NvmAsset>>()
        .init_resource::<HoverMap>()
        .init_resource::<ItemUseGate>()
        .init_resource::<SystemMessageLog>()
        .init_resource::<WorldOrigin>()
        .add_message::<Refusal>()
        .add_message::<UseItemRequest>()
        .add_systems(Update, post_guards);
        let (connection, _peer) = SilkroadConnection::loopback();
        app.world_mut().spawn((connection, AgentConnection));
        app.world_mut()
            .spawn((Player, bag, Transform::from_translation(at)));
        for (item, ..) in ITEMS {
            assert_eq!(uses(&mut app, item), (vec![], vec![NO_FORTRESS]));
        }

        let (region, x, y, z) = to_server_position(at, &WorldOrigin::default(), None);
        let places = FortressPlaces::default().with_region(region, 6);
        app.world_mut().resource_mut::<Tables>().fortress_places = places;
        for (slot, (item, _, type_id)) in (13..).zip(ITEMS) {
            let mut body = vec![slot];
            body.extend(type_id.to_le_bytes());
            body.extend([6, 0, 0, 0]);
            body.extend(region.to_le_bytes());
            body.extend([x, y, z].iter().flat_map(|at| at.to_le_bytes()));
            assert_eq!(uses(&mut app, item), (vec![(0x704C, body)], vec![]));
        }
    }
}
