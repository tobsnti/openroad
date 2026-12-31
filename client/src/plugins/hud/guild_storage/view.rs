//! The cells of the guild's storage, ready to show.
//!
//! Idea: `GuildStorageState` keeps a copy of what the cells of the page in view show, as
//! `StorageState` does for the account's storage (`storage/view.rs`), and made by the same
//! function. [`refresh_shown`] keeps it in step; nothing else writes it.

use bevy::prelude::*;

use super::model::GuildStorageState;
use crate::plugins::hud::storage::view::shown_cells;
use crate::plugins::textdata::Tables;

/// Keeps `GuildStorageState::cells` in step with the state, and writes only when the cells come
/// out different.
pub fn refresh_shown(mut state: ResMut<GuildStorageState>, tables: Res<Tables>) {
    if state.is_changed() || tables.is_changed() {
        let cells = shown_cells(&state.items, state.active_page, &tables.item_data);
        if state.cells != cells {
            state.cells = cells;
        }
    }
}

#[cfg(test)]
mod test {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;

    /// The copy is made of the guild's storage, and written only when it comes out different.
    #[test]
    fn the_cells_follow_the_guild_storage_and_are_written_only_when_they_differ() {
        let mut world = World::new();
        world.init_resource::<Tables>();
        world.init_resource::<GuildStorageState>();

        world.run_system_once(refresh_shown).unwrap();
        assert_eq!(world.resource::<GuildStorageState>().cells.len(), 30);

        world.clear_trackers();
        world.run_system_once(refresh_shown).unwrap();
        assert!(!world.resource_ref::<GuildStorageState>().is_changed());
    }
}
