//! A pet sits down with its owner who keeps a stall, and gets up when the stall closes
//! [F OpenVSRO, e404152d5: `CICCos::OnTimer`, `CICUser::SetStallOpen`].
//!
//! Idea: how a pet sits is the posture of its body (`player::sit`), so this only says whose pet is
//! at a stall: the one whose owner has a [`StallOwner`]. The original has it sit only if its model
//! has the clip of a stall; one that has none stands, as it does here. Which of the pets of the
//! user's data have the clip, the client finds out when it spawns them.

use bevy::prelude::*;

use super::CosEntity;
use crate::commands::AnimationLibrary;
use crate::plugins::net::entities::NetworkEntities;
use crate::plugins::net::stall::StallOwner;
use crate::plugins::player::sit::{has_stall_clip, Posture};

pub(super) fn sit_with_owner(
    pets: Query<(Entity, &CosEntity, &Children, Option<&Posture>)>,
    owners: Query<(), With<StallOwner>>,
    bodies: Query<&AnimationLibrary>,
    entities: Res<NetworkEntities>,
    mut commands: Commands,
) {
    for (pet, cos, children, posture) in &pets {
        let owner = cos.owner_uid.and_then(|uid| entities.get(uid));
        let at_stall = owner.is_some_and(|owner| owners.contains(owner));
        let can_sit = children
            .iter()
            .any(|child| bodies.get(child).is_ok_and(has_stall_clip));
        match (at_stall && can_sit, posture) {
            (true, None) => {
                commands.entity(pet).try_insert(Posture::AtStall);
            }
            (false, Some(Posture::AtStall)) => {
                commands.entity(pet).try_remove::<Posture>();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::animation::graph::AnimationNodeIndex;
    use packets::agent::pet::CosKind;

    use super::*;
    use crate::commands::AnimationLibraryEntry;
    use crate::plugins::net::entities::{NetworkEntitiesPlugin, NetworkId};

    /// The body of a pet with a clip of each of the `types`.
    fn body_with(types: &[u32]) -> AnimationLibrary {
        let entries = types.iter().map(|&anim_type| AnimationLibraryEntry {
            group: "default".to_owned(),
            anim_type,
            label: String::new(),
            node: AnimationNodeIndex::new(anim_type as usize),
            events: Vec::new(),
        });
        AnimationLibrary {
            entries: entries.collect(),
        }
    }

    /// A pet of the character with the unique id `owner`.
    fn pet_of(app: &mut App, owner: u32, clips: &[u32]) -> Entity {
        let world = app.world_mut();
        let body = world.spawn(body_with(clips)).id();
        let pet = CosEntity {
            kind: CosKind::GrowthPet,
            owner_uid: Some(owner),
        };
        world.spawn(pet).add_child(body).id()
    }

    /// A pet sits down with its owner who opens a stall if its body has the clip, and gets up when
    /// the stall closes. The pet of another does not.
    #[test]
    fn a_pet_sits_down_with_its_owner_at_a_stall_and_gets_up_with_it() {
        let mut app = App::new();
        app.add_plugins(NetworkEntitiesPlugin)
            .add_systems(Update, sit_with_owner);
        let owner = app.world_mut().spawn(NetworkId(7)).id();
        let pets = [(7, &[80][..]), (7, &[0][..]), (8, &[80][..])];
        let [sits, stands, strangers] = pets.map(|(of, clips)| pet_of(&mut app, of, clips));
        let at_stall = |app: &App| {
            [sits, stands, strangers].map(|pet| app.world().get::<Posture>(pet).copied())
        };
        app.update();
        assert_eq!(at_stall(&app), [None, None, None]);

        let stall = StallOwner {
            title: "Shop".to_owned(),
            decoration_id: 0,
        };
        app.world_mut().entity_mut(owner).insert(stall);
        app.update();
        assert_eq!(at_stall(&app), [Some(Posture::AtStall), None, None]);

        app.world_mut().entity_mut(owner).remove::<StallOwner>();
        app.update();
        assert_eq!(at_stall(&app), [None, None, None]);
    }
}
