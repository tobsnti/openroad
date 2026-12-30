//! What a character's berserk is beyond its body state: its level, and whether it is united with
//! that of a member of its party.
//!
//! Idea: who comes into view has its level in its record, the own character has it in
//! CHARACTER_DATA, and `scenes/game_scene.rs` puts both on. After that 0x30DF tells of each
//! change. That it is united comes along with the body state in 0x30BF, whose reader in
//! `plugins/gm` puts on both at once [F OpenVSRO, e404152d5].

use bevy::prelude::*;

use packets::agent::prelude::HwanLevelUpdate;

use crate::plugins::net::entities::NetworkEntities;

pub struct BerserkPlugin;

impl Plugin for BerserkPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, on_level);
    }
}

/// 0 for who has none, else 1 to 6. It goes with a title before the name.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct BerserkLevel(pub u8);

/// Another member of its party is in berserk beside it, and both have a level.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct United(pub bool);

/// 0x30DF.
fn on_level(
    mut updates: MessageReader<HwanLevelUpdate>,
    index: Res<NetworkEntities>,
    mut commands: Commands,
) {
    for update in updates.read() {
        if let Some(who) = index.get(update.unique_id) {
            commands.entity(who).try_insert(BerserkLevel(update.level));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::net::entities::{NetworkEntitiesPlugin, NetworkId};

    #[test]
    fn a_character_in_view_gets_its_new_level() {
        let mut app = App::new();
        app.add_plugins((NetworkEntitiesPlugin, BerserkPlugin))
            .add_message::<HwanLevelUpdate>();
        let (unique_id, level) = (7, 1);
        let who = (NetworkId(unique_id), BerserkLevel(0));
        let who = app.world_mut().spawn(who).id();
        app.world_mut()
            .write_message(HwanLevelUpdate { unique_id, level });
        app.update();
        assert_eq!(app.world().get(who), Some(&BerserkLevel(level)));
    }
}
