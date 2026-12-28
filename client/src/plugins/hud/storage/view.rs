//! What the storage grid shows, ready to show.
//!
//! Idea: `StorageState` keeps what the server said, as packets: slots with item ids. A window
//! description (`windows.rs`) is pure and has no tables, so the state also keeps a copy of what
//! the cells of the page in view show, their picture and number of pieces. [`shown_cells`] works
//! it out in ONE place and [`refresh_shown`] keeps the copy in step with the state; nothing else
//! writes it. The guild's storage keeps the same parts and uses the same function.

use bevy::prelude::*;

use super::model::{StorageState, STORAGE_SLOTS_PER_PAGE};
use crate::plugins::hud::slot::StackCount;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::textdata::{ClientItemData, Tables};

/// What lies on one cell: the picture as `ItemDataRow::icon_path` spells it, and, where more than
/// one piece may lie, how many.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownItem {
    pub icon: String,
    pub count: Option<u32>,
}

/// The cells of `page` of the storage `mirror` holds, row by row. An item without a picture shows
/// as an empty cell.
pub fn shown_cells(mirror: &Inventory, page: u8, items: &ClientItemData) -> Vec<Option<ShownItem>> {
    let per_page = u16::from(STORAGE_SLOTS_PER_PAGE);
    let first = u16::from(page) * per_page;
    (0..per_page)
        .map(|cell| {
            // the last page of a large storage ends inside the grid: no slot past the wire's 255
            let slot = u8::try_from(first + cell).ok()?;
            let item = mirror.get(slot)?;
            let icon = items.get(&(item.ref_id as i32))?.icon_path()?;
            let count = StackCount::of(Some(item), items).0.map(u32::from);
            Some(ShownItem { icon, count })
        })
        .collect()
}

/// Keeps `StorageState::cells` in step with the state. Many packets change the storage and most
/// leave the page as it is, so it writes only when the cells come out different.
pub fn refresh_shown(mut state: ResMut<StorageState>, tables: Res<Tables>) {
    if state.is_changed() || tables.is_changed() {
        let cells = shown_cells(&state.items, state.active_page, &tables.item_data);
        if state.cells != cells {
            state.cells = cells;
        }
    }
}

#[cfg(test)]
mod test {
    use std::collections::HashMap;

    use packets::agent::character_data::{InventoryItem, ItemTypeData, RentInfo};

    use super::*;
    use crate::assets::textdata::{itemdata::ItemData, test_row};

    /// Item 7 lies in stacks of up to 50, item 8 alone, item 9 has no picture.
    fn items() -> ClientItemData {
        let row = |icon: &str, most: &str| {
            let mut fields = vec![String::from("0"); 161];
            fields[54] = String::from(icon);
            fields[57] = String::from(most);
            test_row(fields)
        };
        ClientItemData::from_data(ItemData(HashMap::from([
            (7, row("item\\etc\\coin.ddj", "50")),
            (8, row("item\\etc\\key.ddj", "1")),
            (9, row("0", "1")),
        ])))
    }

    fn stack(slot: u8, ref_id: u32, pieces: u16) -> InventoryItem {
        InventoryItem {
            slot,
            rent: RentInfo::default(),
            ref_id,
            data: ItemTypeData::Expendable {
                stack_count: pieces,
                assimilation_prob: None,
                mag_params: vec![],
            },
        }
    }

    fn shown(state: &StorageState) -> Vec<Option<ShownItem>> {
        shown_cells(&state.items, state.active_page, &items())
    }

    /// A cell has the picture of its item, and the number only where pieces may lie together.
    #[test]
    fn a_cell_shows_the_picture_and_the_pieces_of_its_item() {
        let mut state = StorageState::default();
        state.items.slots = vec![None; 30];
        state.items.slots[0] = Some(stack(0, 7, 12));
        state.items.slots[1] = Some(stack(1, 8, 1));
        state.items.slots[2] = Some(stack(2, 9, 1));
        state.items.slots[3] = Some(stack(3, 99, 1));
        let cells = shown(&state);
        assert_eq!(cells.len(), 30);
        assert_eq!(
            cells[0],
            Some(ShownItem {
                icon: "media://icon/item/etc/coin.ddj".into(),
                count: Some(12)
            })
        );
        assert_eq!(
            cells[1],
            Some(ShownItem {
                icon: "media://icon/item/etc/key.ddj".into(),
                count: None
            })
        );
        // no picture in the table, or no row at all: an empty cell
        assert_eq!(cells[2], None);
        assert_eq!(cells[3], None);
        assert!(cells[4..].iter().all(Option::is_none));
    }

    /// The cells are the slots of the page in view.
    #[test]
    fn the_page_in_view_decides_which_slots_show() {
        let mut state = StorageState::default();
        state.items.slots = vec![None; 60];
        state.items.slots[30] = Some(stack(30, 7, 3));
        assert!(shown(&state).iter().all(Option::is_none));
        state.active_page = 1;
        let cells = shown(&state);
        assert_eq!(cells[0].as_ref().map(|item| item.count), Some(Some(3)));
        assert!(cells[1..].iter().all(Option::is_none));
    }

    /// The last page of the largest storage (255 slots) is cut short and does not run over `u8`.
    #[test]
    fn the_last_page_of_a_large_storage_ends_inside_the_grid() {
        let mut state = StorageState::default();
        state.items.slots = vec![None; 255];
        state.items.slots[254] = Some(stack(254, 7, 2));
        state.active_page = 8;
        let cells = shown(&state);
        assert_eq!(cells.len(), 30);
        assert_eq!(cells[14].as_ref().map(|item| item.count), Some(Some(2)));
        assert!(cells[15..].iter().all(Option::is_none));
    }

    /// The system keeps the copy, and leaves the state alone when the cells come out the same.
    #[test]
    fn the_cells_follow_the_state_and_are_written_only_when_they_differ() {
        use bevy::ecs::system::RunSystemOnce;

        let mut world = World::new();
        world.insert_resource(Tables {
            item_data: items(),
            ..Tables::default()
        });
        let mut state = StorageState::default();
        state.items.slots = vec![None; 30];
        state.items.slots[0] = Some(stack(0, 7, 12));
        world.insert_resource(state);

        world.run_system_once(refresh_shown).unwrap();
        let cells = &world.resource::<StorageState>().cells;
        assert_eq!(cells.len(), 30);
        assert_eq!(cells[0].as_ref().map(|item| item.count), Some(Some(12)));

        world.clear_trackers();
        world.run_system_once(refresh_shown).unwrap();
        assert!(!world.resource_ref::<StorageState>().is_changed());
    }
}
