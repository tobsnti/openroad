//! Which guild holds which fortress (`0x385F`): of all of them when the character comes into
//! the world, and of one when a guild takes it. The banner of a fortress town and the world map
//! say it.

use std::collections::BTreeMap;

use bevy::prelude::*;
use packets::agent::siege::SiegeUpdate;

/// By the ids of `siegefortress.txt`.
#[derive(Resource, Default, Clone, Debug, PartialEq)]
pub struct FortressHolders(BTreeMap<u32, Holder>);

#[derive(Clone, Debug, PartialEq)]
pub struct Holder {
    pub guild: String,
    pub master: String,
}

impl FortressHolders {
    /// `None` for a fortress that nobody holds.
    pub fn of(&self, fortress_id: u32) -> Option<&Holder> {
        let holder = self.0.get(&fortress_id)?;
        (!holder.guild.is_empty()).then_some(holder)
    }

    #[cfg(test)]
    pub fn with(fortress_id: u32, guild: &str, master: &str) -> Self {
        let [guild, master] = [guild, master].map(str::to_owned);
        Self([(fortress_id, Holder { guild, master })].into())
    }
}

/// Only another holder is a change: the list comes again after every teleport.
fn on_siege_update(mut reader: MessageReader<SiegeUpdate>, mut holders: ResMut<FortressHolders>) {
    for update in reader.read().cloned() {
        let mut now = holders.clone();
        match update {
            SiegeUpdate::Fortresses { fortresses, .. } => {
                let holder = |guild, master| Holder { guild, master };
                let all = fortresses.into_iter();
                now.0 = all
                    .map(|one| (one.fortress_id, holder(one.guild, one.master)))
                    .collect();
            }
            SiegeUpdate::Taken {
                fortress_id,
                guild,
                master,
                ..
            } => {
                now.0.insert(fortress_id, Holder { guild, master });
            }
            _ => continue,
        }
        holders.set_if_neq(now);
    }
}

/// Owns [`FortressHolders`]. The list comes before there is a HUD.
pub struct SiegePlugin;

impl Plugin for SiegePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FortressHolders>()
            .add_systems(Update, on_siege_update);
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::siege::FortressStatus;

    use super::*;

    fn hear(app: &mut App, update: SiegeUpdate) {
        app.world_mut().write_message(update);
        app.update();
    }

    fn list(fortresses: Vec<FortressStatus>) -> SiegeUpdate {
        SiegeUpdate::Fortresses {
            fortresses,
            phases: 0,
            own_fortress: 0,
        }
    }

    /// The Reds hold the fortress 1 and nobody the 6, which the Blues then take.
    #[test]
    fn the_holders_are_those_of_the_list_and_whoever_takes_one_later() {
        let mut app = App::new();
        app.add_message::<SiegeUpdate>().add_plugins(SiegePlugin);
        let reds = FortressStatus {
            fortress_id: 1,
            guild: "Reds".to_owned(),
            master: "Hero".to_owned(),
            ..default()
        };
        let nobodys = FortressStatus {
            fortress_id: 6,
            ..default()
        };
        hear(&mut app, list(vec![reds, nobodys.clone()]));
        let guild = |app: &App, fortress_id| {
            let holder = app.world().resource::<FortressHolders>().of(fortress_id);
            holder.map(|holder| holder.guild.clone())
        };
        assert_eq!(guild(&app, 1).as_deref(), Some("Reds"));
        assert_eq!(guild(&app, 6), None);

        let taken = SiegeUpdate::Taken {
            fortress_id: 6,
            guild: "Blues".to_owned(),
            master: "Kiro".to_owned(),
            greeting: String::new(),
            guild_id: 2,
            crest: 0,
            union_id: 0,
            union_crest: 0,
        };
        hear(&mut app, taken);
        assert_eq!(guild(&app, 6).as_deref(), Some("Blues"));
        assert_eq!(guild(&app, 1).as_deref(), Some("Reds"), "as before");

        hear(&mut app, list(vec![nobodys]));
        assert_eq!(guild(&app, 6), None);
    }
}
