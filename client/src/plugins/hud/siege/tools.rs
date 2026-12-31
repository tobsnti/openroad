//! The items that are used on somebody in a fortress war: the tools that repair a structure, and
//! the bomb that throws the enemies around.
//!
//! Idea: the use of one names whatever the player has chosen, so it goes out from here and not
//! with the items that say nothing more. Whether the item fits what is chosen says the server.

use bevy::prelude::*;
use packets::agent::prelude::ItemUseRequest;

use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::underbar::cast::{pack_type_id, ItemUses, UseItemRequest};
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

/// The type ids of these items.
pub const REPAIR_TOOL: (u32, u32, u32, u32) = (3, 3, 1, 10);
pub const BOMB: (u32, u32, u32, u32) = (3, 3, 6, 2);

/// What the server says to a target that does not fit [F OpenVSRO, e404152d5].
const WRONG_TARGET: Refusal = Refusal::ItemOperation(0x18ED);

pub(super) fn use_on_chosen(
    mut requests: MessageReader<UseItemRequest>,
    bags: Query<&Inventory, With<Player>>,
    selected: Res<SelectedEntity>,
    ids: Query<&NetworkId>,
    tables: Res<Tables>,
    mut refusals: MessageWriter<Refusal>,
    mut uses: ItemUses,
) {
    for used in requests.read() {
        let Some(item) = bags.single().ok().and_then(|bag| used.item(bag)) else {
            continue;
        };
        let row = tables.item_data.get(&(item.ref_id as i32));
        let Some((t1, t2, t3, t4)) = row.and_then(|row| row.type_ids()) else {
            continue;
        };
        if !matches!((t1, t2, t3, t4), REPAIR_TOOL | BOMB) {
            continue;
        }
        let Some(target) = selected.0.and_then(|chosen| ids.get(chosen).ok()) else {
            refusals.write(WRONG_TARGET);
            continue;
        };
        let request = ItemUseRequest::WithTarget {
            slot: item.slot,
            type_id: pack_type_id(t1, t2, t3, t4),
            target: target.0,
        };
        uses.send(item.ref_id, request);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::config::tests::example_config;
    use crate::plugins::hud::store::ui::testing::stack;
    use crate::plugins::hud::system_message::model::SystemMessageLog;
    use crate::plugins::hud::underbar::cast::ItemUseGate;
    use crate::plugins::textdata::ClientItemData;

    /// The player uses the item, and that goes out or is refused.
    fn uses(app: &mut App) -> (Vec<(u16, Vec<u8>)>, Vec<Refusal>) {
        app.world_mut().write_message(UseItemRequest {
            ref_id: 10_594,
            slot: None,
            target_slot: None,
        });
        app.update();
        let world = app.world_mut();
        let refusals = world.resource_mut::<Messages<Refusal>>().drain().collect();
        let mut servers = world.query::<&SilkroadConnection>();
        (servers.single(world).unwrap().queued(), refusals)
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The slot, the type of the
    /// item and what is chosen.
    #[test]
    fn a_repair_tool_and_a_bomb_name_what_is_chosen() {
        for (kind, type_id) in [(["1", "10"], 0x50EC_u16), (["6", "2"], 0x136C)] {
            let mut row = vec![String::from("0"); 161];
            row.splice(9..13, ["3", "3", kind[0], kind[1]].map(String::from));
            let rows = [(10_594, test_row(row))];
            let mut bag = Inventory {
                slots: vec![None; 45],
                ..default()
            };
            bag.slots[13] = Some(stack(10_594, 1));

            let mut app = App::new();
            app.insert_resource(Tables {
                item_data: ClientItemData::from_data(ItemData(rows.into())),
                ..default()
            })
            .insert_resource(example_config())
            .init_resource::<ItemUseGate>()
            .init_resource::<SelectedEntity>()
            .init_resource::<SystemMessageLog>()
            .add_message::<Refusal>()
            .add_message::<UseItemRequest>()
            .add_systems(Update, use_on_chosen);
            let (connection, _peer) = SilkroadConnection::loopback();
            app.world_mut().spawn((connection, AgentConnection));
            app.world_mut().spawn((Player, bag));
            assert_eq!(uses(&mut app), (vec![], vec![WRONG_TARGET]));

            let gate = app.world_mut().spawn(NetworkId(77)).id();
            app.insert_resource(SelectedEntity(Some(gate)));
            let [low, high] = type_id.to_le_bytes();
            let request = (0x704C, vec![13, low, high, 77, 0, 0, 0]);
            assert_eq!(uses(&mut app), (vec![request], vec![]));
        }
    }
}
