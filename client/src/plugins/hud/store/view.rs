//! What the store's goods grid shows and what its repair buttons go by, ready to show.
//!
//! Idea: the store keeps its goods as the tables hold them: tab groups, tabs, goods by slot, each
//! good by the code name of its item. A window description (`windows.rs`) is pure and has no
//! tables, no dialog and no bag, so the state also keeps a copy of what the 30 cells of the page in
//! view show, and whether the NPC repairs and an item can be repaired. [`shown_cells`] works the
//! cells out in ONE place and [`refresh_shown`] keeps all of it in step; nothing else writes it.

use bevy::prelude::*;

use super::model::{StoreSession, StoreState};
use super::ui::{page_entries, SLOTS_PER_PAGE};
use crate::plugins::hud::npc_dialog::model::{NpcDialogState, REPAIR};
use crate::plugins::hud::slot::ShownItem;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::textdata::{ClientItemData, ClientItemIndex, Tables};

/// The cells of the page in view, row by row: the good in the slot of each. A good whose item has
/// no picture leaves its cell empty. A good has no number of pieces; that is asked when it is
/// bought.
pub fn shown_cells(
    session: &StoreSession,
    index: &ClientItemIndex,
    items: &ClientItemData,
) -> Vec<Option<ShownItem>> {
    // the spinner's page is a tab group and the chunk of 30 slots of it
    let entry = page_entries(&session.layout).get(session.page).copied();
    let (group, chunk) = entry.unwrap_or((0, 0));
    let page = session.layout.pages.get(group);
    let tab = page.and_then(|page| page.tabs.get(session.tab));
    (0..SLOTS_PER_PAGE)
        .map(|cell| {
            let slot = u8::try_from(chunk * SLOTS_PER_PAGE + cell).ok()?;
            let good = tab?.goods.iter().find(|good| good.slot == slot)?;
            let icon = items.get(&index.id(&good.item_codename)?)?.icon_path()?;
            Some(ShownItem { icon, count: None })
        })
        .collect()
}

/// Keeps what the state copies in step with the world: the cells from the session and the tables,
/// whether the NPC repairs from its dialog, whether an item can be repaired from the bag of the
/// player. A tab, a page and every answer of the server change the state and most leave all of it
/// as it is, so it writes only when something comes out different. A closed store works out
/// nothing.
pub fn refresh_shown(
    mut state: ResMut<StoreState>,
    tables: Res<Tables>,
    dialog: Res<NpcDialogState>,
    bags: Query<Ref<Inventory>, With<Player>>,
) {
    let bag_changed = bags.iter().any(|bag| bag.is_changed());
    if state.is_changed() || tables.is_changed() || dialog.is_changed() || bag_changed {
        let (cells, offered, damaged) = match &state.session {
            Some(session) => (
                shown_cells(session, &tables.item_index, &tables.item_data),
                dialog.listed_offers().contains(&REPAIR),
                bags.iter().any(|bag| {
                    let to_repair = bag.damaged_slots(&tables.item_data, &tables.magic_options);
                    !to_repair.is_empty()
                }),
            ),
            None => (Vec::new(), false, false),
        };
        let shown = (&state.cells, state.repair_offered, state.something_damaged);
        if shown != (&cells, offered, damaged) {
            state.cells = cells;
            state.repair_offered = offered;
            state.something_damaged = damaged;
        }
    }
}

#[cfg(test)]
mod test {
    use std::collections::HashMap;

    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::character_data::{InventoryItem, ItemClass, ItemTypeData, RentInfo};

    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::shops::{ShopCurrency, ShopGood, ShopLayout, ShopPage, ShopTab};
    use crate::assets::textdata::test_row;
    use crate::plugins::hud::npc_dialog::model::DialogPage;

    const BLADE: u32 = 107;

    /// `ITEM_A` has a picture, `ITEM_B` has none, the `BLADE` has 42 points of durability. The
    /// columns are those of `ItemDataRow`: 54 the picture, 63 and 64 the durability, 161 in all.
    fn tables() -> Tables {
        let row = |icon: &str| {
            let mut fields = vec![String::from("0"); 161];
            fields[54] = String::from(icon);
            test_row(fields)
        };
        let mut blade = vec![String::from("0"); 161];
        blade[63..=64].fill("42".into());
        let items = HashMap::from([
            (1, row("item\\a.ddj")),
            (2, row("0")),
            (BLADE as i32, test_row(blade)),
        ]);
        let codes = [("ITEM_A".to_string(), 1), ("ITEM_B".to_string(), 2)];
        Tables {
            item_data: ClientItemData::from_data(ItemData(items)),
            item_index: ClientItemIndex::from_pairs(codes),
            ..Tables::default()
        }
    }

    /// A tab group of tabs, each with its goods as `(slot, code name)`.
    fn group(tabs: &[&[(u8, &str)]]) -> ShopPage {
        let good = |&(slot, code): &(u8, &str)| ShopGood {
            slot,
            package: String::new(),
            item_codename: code.to_string(),
            opt_level: 0,
            price: 100,
            currency: ShopCurrency::Gold,
            besides: Vec::new(),
            data: 0,
        };
        let tab = |goods: &&[(u8, &str)]| ShopTab {
            name_key: String::new(),
            goods: goods.iter().map(good).collect(),
        };
        ShopPage {
            tabs: tabs.iter().map(tab).collect(),
        }
    }

    fn session(groups: Vec<ShopPage>, tab: usize, page: usize) -> StoreSession {
        StoreSession {
            npc: Entity::PLACEHOLDER,
            npc_id: 1,
            title: String::new(),
            layout: ShopLayout { pages: groups },
            tab,
            page,
        }
    }

    fn cells_of(session: &StoreSession) -> Vec<Option<ShownItem>> {
        let tables = tables();
        let cells = shown_cells(session, &tables.item_index, &tables.item_data);
        assert_eq!(cells.len(), 30);
        cells
    }

    /// The cells that show a good.
    fn lit(session: &StoreSession) -> Vec<usize> {
        let shown = |(cell, item): (usize, &Option<ShownItem>)| item.as_ref().map(|_| cell);
        cells_of(session)
            .iter()
            .enumerate()
            .filter_map(shown)
            .collect()
    }

    /// A cell is the good in its slot: its picture and no number of pieces. A good whose item has
    /// no picture leaves it empty.
    #[test]
    fn a_cell_shows_the_good_in_its_slot() {
        let tab: &[(u8, &str)] = &[(0, "ITEM_A"), (2, "ITEM_B"), (29, "ITEM_A")];
        let session = session(vec![group(&[tab])], 0, 0);
        let coin = ShownItem {
            icon: "media://icon/item/a.ddj".into(),
            count: None,
        };
        let cells = cells_of(&session);
        assert_eq!(cells[0], Some(coin.clone()));
        assert_eq!(cells[29], Some(coin));
        assert_eq!(lit(&session), [0, 29]);
    }

    /// The tab in view decides which goods show.
    #[test]
    fn the_tab_in_view_decides_which_goods_show() {
        let first: &[(u8, &str)] = &[(0, "ITEM_A")];
        let second: &[(u8, &str)] = &[(5, "ITEM_A")];
        let groups = vec![group(&[first, second])];
        assert_eq!(lit(&session(groups.clone(), 0, 0)), [0]);
        assert_eq!(lit(&session(groups, 1, 0)), [5]);
    }

    /// The spinner's page is a tab group; a tab with goods past the 30th slot goes on in a page of
    /// its own, whose first cell is the 31st slot.
    #[test]
    fn the_spinner_page_decides_the_tab_group_and_the_chunk_of_slots() {
        let long: &[(u8, &str)] = &[(0, "ITEM_A"), (31, "ITEM_A")];
        let other: &[(u8, &str)] = &[(3, "ITEM_A")];
        let groups = vec![group(&[long]), group(&[other])];
        assert_eq!(lit(&session(groups.clone(), 0, 0)), [0]);
        assert_eq!(lit(&session(groups.clone(), 0, 1)), [1]);
        assert_eq!(lit(&session(groups, 0, 2)), [3]);
    }

    /// The system keeps the copy, empties it with the session and leaves the state alone when the
    /// cells come out the same.
    #[test]
    fn the_cells_follow_the_state_and_are_written_only_when_they_differ() {
        let tab: &[(u8, &str)] = &[(0, "ITEM_A")];
        let mut world = World::new();
        world.insert_resource(tables());
        world.init_resource::<NpcDialogState>();
        world.insert_resource(StoreState {
            session: Some(session(vec![group(&[tab])], 0, 0)),
            ..default()
        });

        world.run_system_once(refresh_shown).unwrap();
        let cells = &world.resource::<StoreState>().cells;
        assert_eq!(cells.len(), 30);
        let first = cells[0].as_ref().map(|item| item.icon.as_str());
        assert_eq!(first, Some("media://icon/item/a.ddj"));

        world.clear_trackers();
        world.run_system_once(refresh_shown).unwrap();
        assert!(!world.resource_ref::<StoreState>().is_changed());

        world.resource_mut::<StoreState>().session = None;
        world.run_system_once(refresh_shown).unwrap();
        assert!(world.resource::<StoreState>().cells.is_empty());
    }

    /// The blade in the bag, with `durability` of its 42 points left.
    fn bag_with_blade(durability: u32) -> Inventory {
        let blade = InventoryItem {
            slot: 0,
            rent: RentInfo::default(),
            ref_id: BLADE,
            data: ItemTypeData::new_item(ItemClass::Equipment, 1, durability).unwrap(),
        };
        Inventory {
            slots: vec![Some(blade)],
            ..default()
        }
    }

    /// The buttons go by what the NPC offers and by the durability of what the player carries, each
    /// apart from the other, and each of the three things the system watches sets it going. A store
    /// that is closed has neither.
    #[test]
    fn the_repair_buttons_follow_the_dialog_and_the_bag() {
        let dialog = |offers: Vec<u8>| NpcDialogState::Open {
            npc: Entity::PLACEHOLDER,
            page: DialogPage::Options,
            offers,
        };
        let mut world = World::new();
        world.insert_resource(tables());
        world.insert_resource(StoreState {
            session: Some(session(Vec::new(), 0, 0)),
            ..default()
        });
        world.insert_resource(dialog(vec![1, REPAIR]));
        let player = world.spawn((Player, bag_with_blade(32))).id();
        // one system that stays, as in the app: a system run once sees everything as changed
        let refresh = world.register_system(refresh_shown);
        let facts = |world: &mut World| {
            world.run_system(refresh).unwrap();
            let state = world.resource::<StoreState>();
            (state.repair_offered, state.something_damaged)
        };

        assert_eq!(facts(&mut world), (true, true));
        *world.get_mut::<Inventory>(player).unwrap() = bag_with_blade(42);
        assert_eq!(facts(&mut world), (true, false));
        *world.get_mut::<Inventory>(player).unwrap() = bag_with_blade(32);
        assert_eq!(facts(&mut world), (true, true));
        world.insert_resource(dialog(vec![1]));
        assert_eq!(facts(&mut world), (false, true));
        world.insert_resource(dialog(vec![1, REPAIR]));
        assert_eq!(facts(&mut world), (true, true));
        world.resource_mut::<StoreState>().session = None;
        assert_eq!(facts(&mut world), (false, false));
    }
}
