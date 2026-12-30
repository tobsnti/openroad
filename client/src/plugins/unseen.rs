//! Whom the player does not want to see: by an option the grab pets of the others. They go on as
//! they did, but nothing of them is drawn, and the pointer goes through them
//! `[F OpenVSRO, e404152d5: CICCos::ShouldDisplay]`.

use bevy::prelude::*;
use packets::agent::pet::CosKind;

use crate::plugins::cos::CosEntity;
use crate::plugins::net::entities::NetworkEntities;
use crate::plugins::options_game::toggle_on;
use crate::plugins::player::Player;
use crate::plugins::settings::options::GameOptions;

/// The option that hides the grab pets, `HideAbilityPetsCheckbox`.
const HIDE_GRAB_PETS: u16 = 2018;

/// On a body of which nothing is drawn.
#[derive(Component)]
pub struct Unseen;

/// Hides the grab pet of another one. While its owner is out of sight it stays: nobody knows then
/// whose it is `[F OpenVSRO, e404152d5: CICCos::ShouldDisplay]`.
pub fn hide_grab_pets(
    options: Res<GameOptions>,
    entities: Res<NetworkEntities>,
    others: Query<(), Without<Player>>,
    mut pets: Query<(Entity, &CosEntity, &mut Visibility, Has<Unseen>)>,
    mut commands: Commands,
) {
    let hides = toggle_on(&options, HIDE_GRAB_PETS);
    for (body, pet, mut visibility, is_unseen) in &mut pets {
        let owner = pet.owner_uid.and_then(|uid| entities.get(uid));
        let is_foreign = owner.is_some_and(|owner| others.contains(owner));
        let hide = hides && pet.kind == CosKind::GrabPet && is_foreign;
        if hide == is_unseen {
            continue;
        }
        if hide {
            *visibility = Visibility::Hidden;
            commands.entity(body).insert(Unseen);
        } else {
            *visibility = Visibility::Inherited;
            commands.entity(body).remove::<Unseen>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::net::entities::{NetworkEntitiesPlugin, NetworkId};

    #[test]
    fn the_option_hides_the_grab_pets_of_the_others() {
        let mut app = App::new();
        app.add_plugins(NetworkEntitiesPlugin)
            .init_resource::<GameOptions>()
            .add_systems(Update, hide_grab_pets);
        let world = app.world_mut();
        world.spawn((Player, NetworkId(1)));
        world.spawn(NetworkId(2));
        let mut pet = |kind, owner| {
            let owner_uid = Some(owner);
            let body = (CosEntity { kind, owner_uid }, Visibility::default());
            world.spawn(body).id()
        };
        let foreign = pet(CosKind::GrabPet, 2);
        let shown = [
            pet(CosKind::GrabPet, 1),
            pet(CosKind::GrowthPet, 2),
            pet(CosKind::GrabPet, 3),
        ];
        for hides in [false, true, false] {
            let mut options = app.world_mut().resource_mut::<GameOptions>();
            options.gameplay.toggles.insert(HIDE_GRAB_PETS, hides);
            app.update();
            let of = |body| {
                let is_unseen = app.world().get::<Unseen>(body).is_some();
                (is_unseen, *app.world().get::<Visibility>(body).unwrap())
            };
            let expected = [Visibility::Inherited, Visibility::Hidden][usize::from(hides)];
            assert_eq!(of(foreign), (hides, expected));
            assert!(shown.map(of) == [(false, Visibility::Inherited); 3]);
        }
    }
}
