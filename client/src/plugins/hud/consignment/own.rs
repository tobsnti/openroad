//! The pages with the goods of the account, the original's `CNIFOpenMarketRegistrationWnd` and
//! `CNIFOpenMarketBalanceWnd` `[F OpenVSRO, e404152d5: ::OnRegisterClicked, ::OnCancelClicked,
//! ::OnBalanceClicked]`.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};
use packets::agent::character_data::InventoryItem;
use packets::agent::consignment::{ConsignmentOffer, ConsignmentSettleRequest};

use super::boxes::Question;
use super::model::{Consignment, Page};
use super::ui::{button, ConsignmentWindow, Rest, Row};
use crate::net::out::NetOut;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::alchemy::model::AlchemyState;
use crate::plugins::hud::inventory::drop_item::let_go;
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::inventory::ui::{end_carry, DragGhost};
use crate::plugins::hud::page_strip::{PageStrip, TurnTo};
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::net::inventory::{Inventory, BAG_FIRST_SLOT};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

/// The original asks again only after so long.
const SETTLE_REST: u64 = 1;

#[derive(Component)]
pub struct OwnPages;

/// Tell the control at `path`, which counts from the window inward, what it does.
pub fn bind(commands: &mut Commands, path: &[i32], control: Entity) {
    let mut entity = commands.entity(control);
    match *path {
        [192, 53] => {
            entity.insert(button()).observe(on_leave);
        }
        [192, 54] => {
            entity.insert(button()).observe(on_take_back);
        }
        [193, 7, 55] => {
            entity.insert(button()).observe(on_settle);
        }
        [192, 61] | [193, 62] => {
            entity
                .insert((OwnPages, PageStrip::default()))
                .observe(on_turn);
        }
        _ => {}
    }
}

/// The merchant takes goods page by page.
fn on_turn(
    turn: On<TurnTo>,
    tables: Res<Tables>,
    mut state: ResMut<Consignment>,
    mut log: ResMut<SystemMessageLog>,
) {
    if !state.turn_to(turn.page) {
        log.tell(tables.ui_strings.get_or(
            "UIIT_STT_OPEN_MARKET_ENTER_PAGE_ERROR",
            "Item registration is done by page.  Please register your items from a previous page \
             first.",
        ));
    }
}

/// Only the goods of a ticket need more than one page, and a single one has no number
/// `[F OpenVSRO, e404152d5: CNIFOpenMarketRegistrationWnd::OnBindControls]`.
pub fn show_pages(
    state: Res<Consignment>,
    windows: Query<(), Added<ConsignmentWindow>>,
    mut strips: Query<&mut PageStrip, With<OwnPages>>,
) {
    if !state.is_changed() && windows.is_empty() {
        return;
    }
    let (pages, page) = state.pages();
    let pages = if pages > 1 { pages } else { 0 };
    for mut strip in &mut strips {
        strip.set_if_neq(PageStrip { pages, page });
    }
}

/// Why the merchant is not asked to take an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum No {
    /// The page has as many goods as it can, or the account.
    Full,
    /// Players cannot trade it with each other.
    Untradable,
    /// It is one of the item mall.
    FromTheMall,
}

/// An item of the bag for the merchant, without a price.
fn offer_of(
    item: &InventoryItem,
    state: &Consignment,
    tables: &Tables,
) -> Result<ConsignmentOffer, No> {
    let row = tables.item_data.get(&(item.ref_id as i32));
    if state.is_full() {
        Err(No::Full)
    } else if !row.is_some_and(|row| row.can_trade()) {
        Err(No::Untradable)
    } else if row.is_some_and(|row| row.is_cash()) {
        Err(No::FromTheMall)
    } else {
        Ok(ConsignmentOffer {
            slot: item.slot,
            pieces: item.data.stack_count().map_or(1, u32::from),
            ref_id: item.ref_id,
            kind: 0,
            price: 0,
        })
    }
}

/// An item of the bag that is let go over the page gets a price, the whole stack one. What is worn
/// is put back, as over every window (`inventory::drop_item::put_back_over_windows`).
#[allow(clippy::too_many_arguments)]
pub fn put_drop_on_page(
    mouse: Res<ButtonInput<MouseButton>>,
    windows: Query<&Hovered, With<ConsignmentWindow>>,
    buttons: Query<&Hovered, (With<Button>, Without<Row>)>,
    bags: Query<&Inventory, With<Player>>,
    ghosts: Query<Entity, With<DragGhost>>,
    state: Res<Consignment>,
    tables: Res<Tables>,
    mut carried: ResMut<InventoryState>,
    mut question: ResMut<Question>,
    mut log: ResMut<SystemMessageLog>,
    mut refusals: MessageWriter<Refusal>,
    mut commands: Commands,
) {
    // a button is pressed instead
    let over =
        windows.iter().any(|hovered| hovered.get()) && !buttons.iter().any(|hovered| hovered.get());
    if !let_go(&mouse) || !over || state.page != Page::Register {
        return;
    }
    let slot = carried.drag.filter(|slot| *slot >= BAG_FIRST_SLOT);
    let item = slot.zip(bags.single().ok());
    let Some(item) = item.and_then(|(slot, bag)| bag.get(slot)) else {
        return;
    };
    end_carry(&mut carried, &ghosts, &mut commands);
    match offer_of(item, &state, &tables) {
        Ok(offer) => *question = Question::Price(offer),
        Err(No::Full) => log.tell(tables.ui_strings.get_or(
            "UIIT_STT_OPEN_MARKET_ADD_ENTERD_ERROR",
            "The number of registered items allowed on this page has been exceeded.",
        )),
        Err(No::Untradable) => {
            refusals.write(Refusal::ItemOperation(0x183A));
        }
        Err(No::FromTheMall) => {
            refusals.write(Refusal::Consignment(0x700A));
        }
    }
}

fn on_leave(
    _: On<Activate>,
    state: Res<Consignment>,
    alchemy: Res<AlchemyState>,
    mut question: ResMut<Question>,
    mut refusals: MessageWriter<Refusal>,
) {
    if alchemy.open {
        refusals.write(Refusal::Consignment(0x700A));
    } else if state.can_leave() {
        *question = Question::Leave;
    }
}

fn on_take_back(_: On<Activate>, state: Res<Consignment>, mut question: ResMut<Question>) {
    if let Some(back) = state.to_take_back() {
        *question = Question::TakeBack(back);
    }
}

/// The merchant hands over the gold of all sold goods at once.
fn on_settle(activate: On<Activate>, state: Res<Consignment>, out: NetOut, mut commands: Commands) {
    let ids = state.sold();
    if !ids.is_empty() && out.send(ConsignmentSettleRequest { ids }) {
        let rest = Rest::seconds(SETTLE_REST);
        commands.entity(activate.entity).insert(rest);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use packets::agent::character_data::{ItemTypeData, RentInfo};

    use super::super::model::ROWS;
    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::plugins::textdata::ClientItemData;

    /// `[F OpenVSRO, e404152d5: CNIFOpenMarketRegistrationWnd::OpenRegistrationDialog]`
    #[test]
    fn the_merchant_takes_what_players_trade() {
        let row = |cash: &str, trade: &str| {
            let mut columns = vec![String::from("0"); 161];
            (columns[7], columns[16]) = (cash.to_owned(), trade.to_owned());
            test_row(columns)
        };
        let rows = [(1, row("0", "1")), (2, row("0", "0")), (3, row("1", "1"))];
        let tables = Tables {
            item_data: ClientItemData::from_data(ItemData(HashMap::from(rows))),
            ..default()
        };
        let of = |ref_id: u32, state: &Consignment| {
            let item = InventoryItem {
                slot: 13,
                rent: RentInfo::default(),
                ref_id,
                data: ItemTypeData::Unknown,
            };
            offer_of(&item, state, &tables)
        };
        let mut state = Consignment::default();
        state.show(Page::Register);
        let sword = of(1, &state).expect("players trade it");
        assert_eq!((sword.slot, sword.pieces, sword.ref_id), (13, 1, 1));
        assert_eq!(of(2, &state), Err(No::Untradable));
        assert_eq!(of(3, &state), Err(No::FromTheMall));

        state.waiting.extend(std::iter::repeat_n(sword, ROWS));
        assert_eq!(of(1, &state), Err(No::Full));
    }

    /// `[F OpenVSRO, e404152d5: CNIFOpenMarketRegistrationWnd::OnRegisterClicked]`
    #[test]
    fn goods_stay_while_the_alchemy_window_is_open() {
        for open in [true, false] {
            let mut world = World::new();
            let mut state = Consignment::default();
            state.waiting.push(ConsignmentOffer {
                slot: 13,
                pieces: 1,
                ref_id: 1,
                kind: 0,
                price: 300,
            });
            world.insert_resource(state);
            world.init_resource::<Question>();
            world.init_resource::<AlchemyState>();
            world.resource_mut::<AlchemyState>().open = open;
            world.init_resource::<Messages<Refusal>>();
            let entity = world.spawn_empty().observe(on_leave).id();
            world.trigger(Activate { entity });

            assert_eq!(*world.resource::<Question>() == Question::Leave, !open);
            assert_eq!(world.resource::<Messages<Refusal>>().is_empty(), !open);
        }
    }
}
