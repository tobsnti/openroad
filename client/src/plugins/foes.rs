//! Whom of the characters and their pets the player may attack: who wears another cape, or
//! the suit of the other side of the jobs. That a foe is of its party or in a town, the
//! server says.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use packets::agent::cape::Cape;
use packets::agent::job::Job;
use packets::agent::pet::CosKind;

use crate::plugins::capes::WornCape;
use crate::plugins::combat::Fallen;
use crate::plugins::cos::CosEntity;
use crate::plugins::net::entities::NetworkEntities;
use crate::plugins::player::Player;

/// The job whose suit a character wears. Who wears none has no such component. That of a
/// pet is what its owner wore when it came into view.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WornSuit(pub Job);

type Worn = (Option<&'static WornCape>, Option<&'static WornSuit>);

#[derive(SystemParam)]
pub struct Foes<'w, 's> {
    own: Query<'w, 's, Entity, With<Player>>,
    alive: Query<'w, 's, Option<&'static CosEntity>, Without<Fallen>>,
    worn: Query<'w, 's, Worn>,
    entities: Res<'w, NetworkEntities>,
}

impl Foes<'_, '_> {
    /// Whether the player may attack `who`. A pet counts as its owner, a dead one too, but
    /// nobody attacks a grab pet [F OpenVSRO, e404152d5].
    pub fn contains(&self, who: Entity) -> bool {
        let (Ok(own), Ok(pet)) = (self.own.single(), self.alive.get(who)) else {
            return false;
        };
        if pet.is_some_and(|pet| pet.kind == CosKind::GrabPet) {
            return false;
        }
        let owner = pet.and_then(|pet| self.entities.get(pet.owner_uid?));
        let who = owner.unwrap_or(who);
        match (self.worn.get(own), self.worn.get(who)) {
            (Ok(worn), Ok(other)) => {
                who != own && (by_cape(worn.0, other.0) || by_suit(worn.1, other.1))
            }
            _ => false,
        }
    }
}

/// Who wears another cape is a foe, and so is who wears a yellow one too
/// [F OpenVSRO, e404152d5].
fn by_cape(own: Option<&WornCape>, other: Option<&WornCape>) -> bool {
    let both = own.zip(other);
    both.is_some_and(|(own, other)| own != other || own.0 == Cape::Yellow)
}

/// A thief is a foe of the traders and of the hunters, and nobody else of anybody
/// [F OpenVSRO, e404152d5].
fn by_suit(own: Option<&WornSuit>, other: Option<&WornSuit>) -> bool {
    let both = own.zip(other);
    both.is_some_and(|(own, other)| (own.0 == Job::Thief) != (other.0 == Job::Thief))
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::plugins::net::entities::{NetworkEntitiesPlugin, NetworkId};

    fn is_foe(app: &mut App, who: Entity) -> bool {
        let world = app.world_mut();
        world
            .run_system_once(move |foes: Foes| foes.contains(who))
            .unwrap()
    }

    /// The player is a trader. A thief and its wolf are its foes, and the wolf is when the
    /// thief is dead or out of sight too, but its grab pet is not. No friend is one, nor
    /// the player's own wolf.
    #[test]
    fn a_thief_and_its_wolf_are_foes_of_a_trader() {
        let mut app = App::new();
        app.add_plugins(NetworkEntitiesPlugin);
        let world = app.world_mut();
        world.spawn((Player, NetworkId(1), WornSuit(Job::Trader)));
        let thief = world.spawn((NetworkId(2), WornSuit(Job::Thief))).id();
        let hunter = world.spawn((NetworkId(3), WornSuit(Job::Hunter))).id();
        let mut pet = |kind, owner, suit: Option<Job>| {
            let owner_uid = Some(owner);
            let pet = world.spawn(CosEntity { kind, owner_uid }).id();
            if let Some(job) = suit {
                world.entity_mut(pet).insert(WornSuit(job));
            }
            pet
        };
        let wolf = pet(CosKind::GrowthPet, 2, None);
        let grabs = pet(CosKind::GrabPet, 2, Some(Job::Thief));
        let own = pet(CosKind::GrowthPet, 1, None);
        let far = pet(CosKind::Transport, 9, Some(Job::Thief));
        let friend = pet(CosKind::Transport, 8, Some(Job::Trader));
        let expected = [
            (thief, true),
            (wolf, true),
            (far, true),
            (hunter, false),
            (grabs, false),
            (own, false),
            (friend, false),
        ];
        for (who, foe) in expected {
            assert_eq!(is_foe(&mut app, who), foe);
        }
        app.world_mut().entity_mut(thief).insert(Fallen);
        assert!(!is_foe(&mut app, thief));
        assert!(is_foe(&mut app, wolf));
    }
}
