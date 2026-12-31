//! The storage window as data (KONZEPT/06 §6.4.5): what each control of its layout shows.
//!
//! Idea: `ifstorageroom.txt` (class `CIFStorageRoom`) says where every control stands, how large it
//! is and what it is cut from. This file says only what the storage writes onto them: the pieces
//! on the 6 x 5 cells of the page in view, whether the grid has its list, and the gold. It reads
//! them from the storage's own state, whose `cells` are ready to show (`view.rs`). The guild
//! storage is the same class and the same layout (`guild_storage/ui.rs`) and writes the same
//! through [`bind_storage`].
//!
//! Not opened yet: the window of `ui.rs` stays until the renderer has the slot, the page spinner
//! and the carry (plan M3.5, slice 3).

// on the struct alone it would leave the names that only `bind` reads unused
#![allow(
    dead_code,
    reason = "registered with `add_window` in slice 3 of plan M3.5"
)]

use sro_ui::bind::{Bind, LayoutRef, WindowSpec};
use sro_ui::command::WindowId;

use super::model::StorageState;
use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::hud::slot::ShownItem;

/// The grid of the page in view (`ifstorageroom.txt:740`).
const GRID: &str = "GDR_STORAGE_LAT";
/// The amount of gold in the row under the grid `[F TheOpenSRO, e34d6276a: hud_panels.gd]`.
const GOLD: &str = "GDR_STORAGE_STA_MONEY";

pub struct StorageWindow;

impl WindowSpec for StorageWindow {
    const ID: WindowId = WindowId("storage");
    const LAYOUT: LayoutRef = LayoutRef::Class("CIFStorageRoom");
    type Zustand = StorageState;

    fn bind(z: &StorageState, b: &mut Bind) {
        bind_storage(&z.cells, z.items.gold, z.synced, b);
    }
}

/// What the grid, its waiting state and the gold show. The guild's storage writes the same for its
/// own state.
pub fn bind_storage(cells: &[Option<ShownItem>], gold: u64, synced: bool, b: &mut Bind) {
    for (cell, shown) in cells.iter().enumerate() {
        let icon = shown.as_ref().map(|item| item.icon.as_str());
        let count = shown.as_ref().and_then(|item| item.count);
        b.cell(GRID, cell as u16).icon(icon, count);
    }
    b.enabled(GRID, synced);
    b.text(GOLD, format_thousands(gold));
}

#[cfg(test)]
mod test {
    use std::path::PathBuf;

    use sro_layout::preprocess::Defines;
    use sro_layout::resinfo::DEFINE_FILE;
    use sro_layout::tree::{read_resinfo, CtlKey};
    use sro_textdata::decode_textdata;
    use sro_ui::bind::{missing_keys, Op, Target};

    use super::*;
    use crate::plugins::net::inventory::Inventory;

    fn bound(state: &StorageState) -> Bind {
        let mut b = Bind::default();
        StorageWindow::bind(state, &mut b);
        b
    }

    fn ctl(key: &str, op: Op) -> (Target, Op) {
        (Target::Ctl(CtlKey(key.to_string())), op)
    }

    /// The `(cell, picture, number)` of each icon that `bind` wrote to the grid.
    fn icons(b: &Bind) -> Vec<(u16, Option<String>, Option<u32>)> {
        let icon = |op: &(Target, Op)| match op {
            (Target::Cell(CtlKey(grid), i), Op::Icon { path, count, .. }) if grid == GRID => {
                Some((*i, path.clone(), *count))
            }
            _ => None,
        };
        b.ops().iter().filter_map(icon).collect()
    }

    /// A page with nothing on it, before its list has arrived: 30 empty cells, a grid that
    /// waits, no gold.
    #[test]
    fn an_empty_page_binds_empty_cells_and_a_waiting_grid() {
        let state = StorageState {
            cells: vec![None; 30],
            ..StorageState::default()
        };
        let b = bound(&state);
        assert_eq!(
            icons(&b),
            (0..30).map(|i| (i, None, None)).collect::<Vec<_>>()
        );
        assert_eq!(
            b.ops()[30..],
            [
                ctl(GRID, Op::Enabled(false)),
                ctl(GOLD, Op::Text("0".into()))
            ]
        );
    }

    /// Every cell of a full page writes its picture and its number; the gold has its groups.
    #[test]
    fn a_full_page_binds_the_picture_and_pieces_of_every_cell() {
        let item = |n: u32| {
            Some(ShownItem {
                icon: format!("media://icon/item/{n}.ddj"),
                count: (n > 1).then_some(n),
            })
        };
        let state = StorageState {
            cells: (1..=30).map(item).collect(),
            items: Inventory {
                gold: 1_234_567,
                ..Inventory::default()
            },
            synced: true,
            ..StorageState::default()
        };
        let b = bound(&state);
        let cells = icons(&b);
        assert_eq!(cells.len(), 30);
        assert_eq!(cells[0], (0, Some("media://icon/item/1.ddj".into()), None));
        assert_eq!(
            cells[29],
            (29, Some("media://icon/item/30.ddj".into()), Some(30))
        );
        assert_eq!(
            b.ops()[30..],
            [
                ctl(GRID, Op::Enabled(true)),
                ctl(GOLD, Op::Text("1,234,567".into()))
            ]
        );
    }

    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p client --bins -- storage::windows --ignored`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn keys_are_in_the_originals_layout() {
        let media = PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
        let defines = Defines::parse(&decode_textdata(
            &std::fs::read(media.join(DEFINE_FILE)).unwrap(),
        ));
        let bytes = std::fs::read(media.join("resinfo/ifstorageroom.txt")).unwrap();
        let doc = read_resinfo("ifstorageroom.txt", &bytes, &defines).unwrap();
        let window = doc.windows.iter().find(|w| w.section == "Create").unwrap();
        let state = StorageState {
            cells: vec![None; 30],
            ..StorageState::default()
        };
        let b = bound(&state);
        assert_eq!(missing_keys(&b, window), Vec::<&Target>::new());
    }
}
