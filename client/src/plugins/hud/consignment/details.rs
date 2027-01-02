//! What there is to know of a good. The pointer over its picture shows that, and brings up a button
//! that asks the merchant for all of it `[F OpenVSRO, e404152d5:
//! CNIFOpenMarketSearchSlot::IsMouseOverItem, ::OnDetailsClicked]`.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use packets::agent::character_data::InventoryItem;
use packets::agent::consignment::ConsignmentItemResponse;

use super::model::{Consignment, Which};
use super::ui::{shown_if, Picture, Row, Rows};
use crate::net::out::NetOut;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::chat::links::ItemLink;
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

/// The button that asks for all of a good.
#[derive(Component)]
pub struct Details(pub Row);

/// The good whose picture is under the pointer, for the tooltip, or else the item that a line of
/// the chat names there.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub enum PointedGood {
    #[default]
    None,
    /// The merchant or the line has told its kind, but no more.
    Kind(u32),
    Known(InventoryItem),
}

pub fn point_at_good(
    state: Res<Consignment>,
    rows: Res<Rows>,
    carried: Res<InventoryState>,
    bags: Query<&Inventory, With<Player>>,
    pictures: Query<(&Picture, &Hovered)>,
    in_chat: Query<(&ItemLink, &Hovered)>,
    mut buttons: Query<(&Details, &Hovered, &mut Visibility)>,
    mut pointed: ResMut<PointedGood>,
) {
    // An item that is let go over a button does not land on the page.
    let free = carried.drag.is_none();
    let mut over = pictures.iter().filter(|(_, hovered)| free && hovered.get());
    let over = over.find_map(|(Picture(row), _)| Some((row, rows.good(row)?)));
    let item = |which| match which {
        Which::Good(id) => state.known.get(&id),
        Which::Waiting(slot) => bags.iter().next()?.get(slot),
    };
    let now = match over {
        Some((_, (_, line))) => match item(line.which) {
            Some(item) => PointedGood::Known(item.clone()),
            None => PointedGood::Kind(line.ref_id),
        },
        None => in_chat
            .iter()
            .find(|(_, hovered)| hovered.get())
            .map_or(PointedGood::None, |(item, _)| PointedGood::Kind(item.0)),
    };
    pointed.set_if_neq(now);

    for (Details(row), hovered, mut visibility) in &mut buttons {
        let near = hovered.get() || over.is_some_and(|(over, _)| over == row);
        let good = rows.good(row).map(|(_, line)| line.which);
        let at_the_merchant = matches!(good, Some(Which::Good(_)));
        visibility.set_if_neq(shown_if(near && at_the_merchant));
    }
}

/// 0x7506.
pub fn on_details(
    activate: On<Activate>,
    buttons: Query<&Details>,
    rows: Res<Rows>,
    state: Res<Consignment>,
    out: NetOut,
) {
    let button = buttons.get(activate.entity).ok();
    let good = button.and_then(|Details(row)| rows.good(row));
    if let Some(request) = good.and_then(|(_, line)| state.item_request(line)) {
        out.send(request);
    }
}

/// 0xB506.
pub fn on_item(
    mut answers: MessageReader<ConsignmentItemResponse>,
    tables: Res<Tables>,
    mut state: ResMut<Consignment>,
    mut refusals: MessageWriter<Refusal>,
) {
    for answer in answers.read() {
        if let ConsignmentItemResponse::Refused { code } = answer {
            refusals.write(Refusal::Consignment(*code));
        } else if let Some(good) = answer.good(&tables.item_data) {
            state.known.insert(good.id, good.item);
        } else {
            warn!("consignment: 0xB506 does not read");
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::character_data::ItemTypeData;
    use packets::agent::consignment::{consignment_state, ConsignedGood, ConsignmentOffer};

    use super::super::model::Page;
    use super::super::ui::list_goods;
    use super::*;

    fn potion(slot: u8) -> InventoryItem {
        InventoryItem {
            slot,
            rent: default(),
            ref_id: 4,
            data: ItemTypeData::Expendable {
                stack_count: 5,
                assimilation_prob: None,
                mag_params: vec![],
            },
        }
    }

    /// What the pointer over the picture of this row brings up, and whether the button shows.
    fn point_at(world: &mut World, row: usize) -> (PointedGood, Visibility) {
        let page = Page::Register;
        let row = Row { page, row };
        let picture = world.spawn((Picture(row), Hovered(true))).id();
        let button = (Details(row), Hovered(false), Visibility::Hidden);
        let button = world.spawn(button).id();
        world.run_system_once(point_at_good).expect("it runs");
        let visibility = world.get::<Visibility>(button).copied();
        world.despawn(picture);
        world.despawn(button);
        let pointed = world.resource::<PointedGood>().clone();
        (pointed, visibility.expect("the button"))
    }

    #[test]
    fn the_picture_shows_what_is_known_of_a_good() {
        let mut state = Consignment::default();
        state.show(Page::Register);
        state.own.push(ConsignedGood {
            id: 7,
            state: consignment_state::FOR_SALE,
            ref_id: 4,
            pieces: 5,
            price: 300,
            deposit: 0,
            selling_fee: 0,
            ends: 0,
        });
        state.waiting.push(ConsignmentOffer {
            slot: 13,
            pieces: 5,
            ref_id: 4,
            kind: 0,
            price: 300,
        });
        let mut bag = Inventory::default();
        bag.gain_item(potion(13));

        let mut world = World::new();
        world.insert_resource(state);
        world.init_resource::<InventoryState>();
        world.init_resource::<PointedGood>();
        world.init_resource::<Rows>();
        world.init_resource::<Tables>();
        world.spawn((Player, bag));
        world.run_system_once(list_goods).expect("it runs");

        let (shown, hidden) = (Visibility::Inherited, Visibility::Hidden);
        assert_eq!(point_at(&mut world, 0), (PointedGood::Kind(4), shown));
        let mut state = world.resource_mut::<Consignment>();
        state.known.insert(7, potion(0));
        let all = PointedGood::Known(potion(0));
        assert_eq!(point_at(&mut world, 0), (all, shown));
        let in_the_bag = PointedGood::Known(potion(13));
        assert_eq!(point_at(&mut world, 1), (in_the_bag, hidden));

        world.resource_mut::<InventoryState>().drag = Some(14);
        assert_eq!(point_at(&mut world, 0), (PointedGood::None, hidden));
    }
}
