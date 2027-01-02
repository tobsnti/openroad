//! The client's features, one folder each.
//!
//! Idea: a feature hangs itself into the app in one place only, its own
//! plugin, and the app reaches every feature through this one group, a line
//! each. Bevy's `plugin_group!` rather than a tuple: a tuple of plugins ends at
//! 15 entries and one more fails the whole nested tuple with an error that
//! names no type (AGENTS.md), and a line can carry the `#[cfg(feature = ..)]`
//! of its Cargo feature.

mod arena;
pub mod devil_spirit;
pub mod exchange;
mod flag_war;
pub mod forgotten_world;
mod gates;
mod honor_ranking;
pub mod item_sets;
pub mod missions;
mod photo;
pub mod reverse_return;
mod scene;
pub mod storage_room;

use bevy::app::plugin_group;

plugin_group! {
    /// The plugin of every feature.
    pub struct FeaturePlugins {
        arena:::ArenaEntryPlugin,
        devil_spirit:::DevilSpiritPlugin,
        exchange:::ExchangePlugin,
        flag_war:::FlagWarPlugin,
        forgotten_world:::ForgottenWorldPlugin,
        gates:::GatesPlugin,
        honor_ranking:::HonorRankingPlugin,
        item_sets:::ItemSetsPlugin,
        missions:::MissionsPlugin,
        photo:::PhotoPlugin,
        reverse_return:::ReverseReturnPlugin,
        scene:::ScenePlugin,
        storage_room:::StorageRoomPlugin,
    }
}
