//! The guild storage window as data: the personal storage's window, on the guild's state.
//!
//! Idea: the original registers `GDR_GUILDSTORAGEROOM` with the class and the interior of
//! `GDR_STORAGEROOM` (`guild_storage/ui.rs:1-24`), so what the window writes onto its controls is
//! the personal window's [`bind_storage`], and only the state it reads differs. The title is not the
//! layout's: the register has it (`ginterface.txt:1362-1365`, `UIIT_STT_GUILD_WAREHOUSE`).

use sro_ui::bind::{Bind, LayoutRef, WindowSpec};
use sro_ui::command::WindowId;

use super::model::GuildStorageState;
use crate::plugins::hud::storage::windows::bind_storage;

#[allow(
    dead_code,
    reason = "registered with `add_window` when the window switches over (plan M3.5)"
)]
pub struct GuildStorageWindow;

impl WindowSpec for GuildStorageWindow {
    const ID: WindowId = WindowId("guild_storage");
    const LAYOUT: LayoutRef = LayoutRef::Class("CIFStorageRoom");
    type Zustand = GuildStorageState;

    fn bind(z: &GuildStorageState, b: &mut Bind) {
        bind_storage(&z.cells, z.items.gold, z.synced, b);
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::hud::storage::model::StorageState;
    use crate::plugins::hud::storage::windows::StorageWindow;
    use crate::plugins::net::inventory::Inventory;

    /// The guild's window writes what the personal one does for the same storage.
    #[test]
    fn the_guild_storage_writes_what_the_personal_one_does() {
        let items = Inventory {
            gold: 90,
            ..Inventory::default()
        };
        let guild = GuildStorageState {
            cells: vec![None; 30],
            items: items.clone(),
            synced: true,
            ..GuildStorageState::default()
        };
        let personal = StorageState {
            cells: vec![None; 30],
            items,
            synced: true,
            ..StorageState::default()
        };
        let (mut by_guild, mut by_personal) = (Bind::default(), Bind::default());
        GuildStorageWindow::bind(&guild, &mut by_guild);
        StorageWindow::bind(&personal, &mut by_personal);
        assert_eq!(by_guild, by_personal);
    }
}
