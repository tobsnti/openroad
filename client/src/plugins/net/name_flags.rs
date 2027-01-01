//! The marks of a player that everyone sees: the sprout of a beginner by its name, and the mark of
//! a helper over its head, which hangs there like that of a guild at war (`net/guild/war_mark.rs`).
//!
//! Idea: who comes into view has its marks in its record, the own character has them in
//! CHARACTER_DATA, and `scenes/game_scene.rs` puts both on. After that 0xB402 tells of each
//! change [F OpenVSRO, e404152d5].

use bevy::prelude::*;

use packets::agent::prelude::{NameFlagsUpdate, NAME_FLAG_BEGINNER, NAME_FLAG_HELPER};

use crate::plugins::net::entities::NetworkEntities;

pub struct NameFlagsPlugin;

impl Plugin for NameFlagsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, on_update);
    }
}

/// Which marks a player has.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct NameFlags(pub u8);

impl NameFlags {
    pub fn beginner(self) -> bool {
        self.0 & NAME_FLAG_BEGINNER != 0
    }

    pub fn helper(self) -> bool {
        self.0 & NAME_FLAG_HELPER != 0
    }
}

/// 0xB402.
fn on_update(
    mut updates: MessageReader<NameFlagsUpdate>,
    index: Res<NetworkEntities>,
    mut commands: Commands,
) {
    for update in updates.read() {
        if let Some(who) = index.get(update.unique_id) {
            let flags = NameFlags(update.name_flags);
            commands.entity(who).try_insert(flags);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::net::entities::{NetworkEntitiesPlugin, NetworkId};

    #[test]
    fn a_player_in_view_takes_its_sprout_off() {
        let mut app = App::new();
        app.add_plugins((NetworkEntitiesPlugin, NameFlagsPlugin))
            .add_message::<NameFlagsUpdate>();
        let (unique_id, name_flags) = (7, 0);
        let who = (NetworkId(unique_id), NameFlags(NAME_FLAG_BEGINNER));
        let who = app.world_mut().spawn(who).id();
        app.world_mut().write_message(NameFlagsUpdate {
            unique_id,
            name_flags,
        });
        app.update();
        assert_eq!(app.world().get(who), Some(&NameFlags(name_flags)));
    }
}
