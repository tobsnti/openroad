//! The NPC store window as data (KONZEPT/06 §6.4.5): what each control of its layout shows.
//!
//! Idea: `ifstore.txt` (class `CIFStoreForPackage`) says where every control stands, how large it
//! is and what it is cut from. This file says only what the store writes onto them: the goods on
//! the 6 x 5 cells of the page in view, and the two buttons of an NPC that repairs. It reads all of
//! it from the store's own state, which has it ready to show (`view.rs`).
//!
//! Not opened yet: the window of `ui.rs` stays until the renderer has what the store still needs
//! of it: the page spinner, the plus level, the slots outside a lattice (the buy-back strip) and
//! the tab strip, which the original's program builds and its layout does not have; and until the
//! presses and the carry of `ui.rs` are commands.

// on the struct alone it would leave the names that only `bind` reads unused
#![allow(
    dead_code,
    reason = "registered with `add_window` when `ui.rs` is replaced"
)]

use sro_ui::bind::{Bind, LayoutRef, WindowSpec};
use sro_ui::command::WindowId;

use super::model::StoreState;

/// The goods grid of the page in view (`ifstore.txt:1479`).
const GRID: &str = "GDR_STORE_LAT";
/// Repair one item and repair all (`ifstore.txt:1462`, `:1443`): there when the NPC repairs, free
/// while an item can be repaired. Their captions are the layout's.
const REPAIR_BUTTONS: [&str; 2] = ["GDR_STORE_BTN_REPAIR", "GDR_STORE_BTN_REPAIRALL"];

pub struct StoreWindow;

impl WindowSpec for StoreWindow {
    const ID: WindowId = WindowId("store");
    const LAYOUT: LayoutRef = LayoutRef::Class("CIFStoreForPackage");
    type Zustand = StoreState;

    fn bind(z: &StoreState, b: &mut Bind) {
        for (cell, shown) in z.cells.iter().enumerate() {
            let icon = shown.as_ref().map(|item| item.icon.as_str());
            b.cell(GRID, cell as u16).icon(icon, None);
        }
        for button in REPAIR_BUTTONS {
            b.visible(button, z.repair_offered);
            b.enabled(button, z.something_damaged);
        }
    }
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
    use crate::plugins::hud::slot::ShownItem;

    fn bound(state: &StoreState) -> Bind {
        let mut b = Bind::default();
        StoreWindow::bind(state, &mut b);
        b
    }

    /// The `(cell, picture)` of each icon that `bind` wrote to the grid.
    fn icons(b: &Bind) -> Vec<(u16, Option<String>)> {
        let icon = |op: &(Target, Op)| match op {
            (Target::Cell(CtlKey(grid), i), Op::Icon { path, count, .. }) if grid == GRID => {
                assert_eq!(*count, None);
                Some((*i, path.clone()))
            }
            _ => None,
        };
        b.ops().iter().filter_map(icon).collect()
    }

    /// Every cell of the page writes its picture, a cell without a good an empty one.
    #[test]
    fn every_cell_of_the_page_binds_its_picture() {
        let good = ShownItem {
            icon: "media://icon/item/a.ddj".into(),
            count: None,
        };
        let mut cells = vec![None; 30];
        cells[4] = Some(good);
        let b = bound(&StoreState {
            cells,
            ..StoreState::default()
        });
        let shown = icons(&b);
        assert_eq!(shown.len(), 30);
        assert_eq!(shown[3], (3, None));
        assert_eq!(shown[4], (4, Some("media://icon/item/a.ddj".into())));
    }

    /// Each of the two buttons is there as the NPC repairs and free as an item can be repaired.
    #[test]
    fn the_repair_buttons_follow_the_two_facts_of_the_state() {
        for (offered, damaged) in [(false, false), (false, true), (true, false), (true, true)] {
            let b = bound(&StoreState {
                repair_offered: offered,
                something_damaged: damaged,
                ..StoreState::default()
            });
            for button in REPAIR_BUTTONS {
                let at = Target::Ctl(CtlKey(button.to_string()));
                assert!(b.ops().contains(&(at.clone(), Op::Visible(offered))));
                assert!(b.ops().contains(&(at, Op::Enabled(damaged))));
            }
        }
    }

    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p client --bins -- store::windows --ignored`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn keys_are_in_the_originals_layout() {
        let media = PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
        let defines = Defines::parse(&decode_textdata(
            &std::fs::read(media.join(DEFINE_FILE)).unwrap(),
        ));
        let bytes = std::fs::read(media.join("resinfo/ifstore.txt")).unwrap();
        let doc = read_resinfo("ifstore.txt", &bytes, &defines).unwrap();
        let window = doc.windows.iter().find(|w| w.section == "Create").unwrap();
        let state = StoreState {
            cells: vec![None; 30],
            ..StoreState::default()
        };
        let b = bound(&state);
        assert_eq!(missing_keys(&b, window), Vec::<&Target>::new());
    }
}
