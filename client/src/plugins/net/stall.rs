//! "This player is running a stall" — the entity-level half of the stall
//! system (#782, EP-16.2).
//!
//! Idea: three server pushes describe a stall in the world without any window
//! being open — `EntityStallCreate` (0x30B8), `EntityStallTitleUpdate`
//! (0x30BB) and `EntityStallDestroy` (0x30B9). Each names an entity by its
//! unique id, so this module resolves it through [`NetworkEntities`] and
//! attaches, edits or removes one [`StallOwner`] component. An owner that comes
//! into view later has it from its spawn record (`scenes/game_scene.rs`), and a
//! click on one visits the stall (`cursor/interactions`). Rendering is the
//! nameplate pipeline's job (`plugins::hud::nameplates`): the title becomes a
//! second line over the owner's head, exactly the way the guild tag already
//! does, rather than a second floating-text system.
//!
//! What stands there is the model of the owner's race ([`StallModel`]), as a
//! child of the owner. `decoration_id` names an item whose model stands there
//! instead, 0 for none [F OpenVSRO, 3fd41c714]; it is **carried, not drawn**.

use bevy::prelude::*;

use packets::agent::stall::{EntityStallCreate, EntityStallDestroy, EntityStallTitleUpdate};

use crate::assets::textdata::characterdata::CharacterDataRow;
use crate::plugins::dynamic_resource_loader::{MirroredResource, UnloadedResource};
use crate::plugins::net::entities::NetworkEntities;

/// Present on an entity that is running a player stall.
#[derive(Component, Debug, Clone, PartialEq)]
pub struct StallOwner {
    /// The stall's title, as the server sent it. Shown over the owner.
    pub title: String,
    /// See the module note.
    pub decoration_id: u32,
}

/// The model that stands for a stall of this player, by its race
/// [F OpenVSRO, 3fd41c714]. Every player has one, so that a stall can be shown
/// whenever it opens.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct StallModel(&'static str);

impl StallModel {
    pub fn of(character: &CharacterDataRow) -> StallModel {
        match character.country() {
            Some(1) => StallModel("data://res/item/europe/item/euro_streetstall01.bsr"),
            _ => StallModel("data://res/item/china/item/cj_store.bsr"),
        }
    }
}

/// The model of an open stall, a child of its owner.
#[derive(Component)]
struct StallStand;

/// The model comes and goes with the stall.
fn show_stands(
    opened: Query<(Entity, &StallModel, Has<MirroredResource>), Added<StallOwner>>,
    mut closed: RemovedComponents<StallOwner>,
    stands: Query<(Entity, &ChildOf), With<StallStand>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for owner in closed.read() {
        for (stand, at) in stands.iter() {
            if at.parent() == owner {
                commands.entity(stand).despawn();
            }
        }
    }
    for (owner, model, mirrored) in opened.iter() {
        let mut stand = commands.spawn((
            Name::from("stall"),
            StallStand,
            UnloadedResource(asset_server.load(model.0)),
            Transform::default(),
            Visibility::default(),
            ChildOf(owner),
        ));
        if mirrored {
            stand.insert(MirroredResource);
        }
    }
}

/// 0x30B8 — a stall appeared on an entity.
fn on_stall_created(
    mut created: MessageReader<EntityStallCreate>,
    index: Res<NetworkEntities>,
    mut commands: Commands,
) {
    for stall in created.read() {
        let Some(entity) = index.get(stall.unique_id) else {
            continue;
        };
        commands.entity(entity).insert(StallOwner {
            title: stall.title.clone(),
            decoration_id: stall.decoration_id,
        });
    }
}

/// 0x30BB — the stall was renamed. Title edits arrive here and not on 0xB0BA.
fn on_stall_title_updated(
    mut updates: MessageReader<EntityStallTitleUpdate>,
    index: Res<NetworkEntities>,
    mut owners: Query<&mut StallOwner>,
) {
    for update in updates.read() {
        let Some(entity) = index.get(update.unique_id) else {
            continue;
        };
        // A rename for an entity we never saw open a stall is dropped rather
        // than synthesised: without 0x30B8 we have no decoration id, and
        // inventing one would put a wrong value in the component.
        if let Ok(mut owner) = owners.get_mut(entity) {
            if owner.title != update.title {
                owner.title = update.title.clone();
            }
        }
    }
}

/// 0x30B9 — the stall is gone.
fn on_stall_destroyed(
    mut destroyed: MessageReader<EntityStallDestroy>,
    index: Res<NetworkEntities>,
    mut commands: Commands,
) {
    for stall in destroyed.read() {
        let Some(entity) = index.get(stall.unique_id) else {
            continue;
        };
        commands.entity(entity).remove::<StallOwner>();
    }
}

/// Self-registration. The three opcodes are already Bevy messages (the
/// `packets` opcode table registers every wired opcode), so this only adds the
/// systems.
pub struct StallEntitiesPlugin;

impl Plugin for StallEntitiesPlugin {
    fn build(&self, app: &mut App) {
        // Repeated here so the plugin stands alone in a unit test, exactly as
        // `NetworkEntitiesPlugin` does for its two.
        app.add_message::<EntityStallCreate>()
            .add_message::<EntityStallDestroy>()
            .add_message::<EntityStallTitleUpdate>()
            .add_systems(
                Update,
                (
                    on_stall_created,
                    on_stall_title_updated,
                    on_stall_destroyed,
                    show_stands.run_if(resource_exists::<AssetServer>),
                )
                    .chain(),
            );
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::net::entities::{NetworkEntitiesPlugin, NetworkId};

    fn app_with_entity(unique_id: u32) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((NetworkEntitiesPlugin, StallEntitiesPlugin));
        let entity = app.world_mut().spawn(NetworkId(unique_id)).id();
        (app, entity)
    }

    /// Open, rename, close — the whole life of a stall marker, through the
    /// unique-id index and nothing else.
    #[test]
    fn a_stall_is_attached_renamed_and_removed_by_unique_id() {
        let (mut app, entity) = app_with_entity(4242);

        app.world_mut().write_message(EntityStallCreate {
            unique_id: 4242,
            title: "Cheap elixirs".to_string(),
            decoration_id: 7,
        });
        app.update();
        let owner = app.world().get::<StallOwner>(entity).cloned();
        assert_eq!(
            owner,
            Some(StallOwner {
                title: "Cheap elixirs".to_string(),
                decoration_id: 7,
            })
        );

        app.world_mut().write_message(EntityStallTitleUpdate {
            unique_id: 4242,
            title: "Elixirs SOLD OUT".to_string(),
        });
        app.update();
        let owner = app.world().get::<StallOwner>(entity).unwrap();
        assert_eq!(owner.title, "Elixirs SOLD OUT");
        // the decoration id survives a rename
        assert_eq!(owner.decoration_id, 7);

        app.world_mut().write_message(EntityStallDestroy {
            unique_id: 4242,
            error_code: 0,
        });
        app.update();
        assert!(app.world().get::<StallOwner>(entity).is_none());
    }

    /// A push for an id we do not know must not panic and must not create an
    /// entity out of thin air — the index is the only source of truth.
    #[test]
    fn a_push_for_an_unknown_entity_is_dropped() {
        let (mut app, entity) = app_with_entity(1);

        app.world_mut().write_message(EntityStallCreate {
            unique_id: 9999,
            title: "ghost".to_string(),
            decoration_id: 0,
        });
        app.world_mut().write_message(EntityStallTitleUpdate {
            unique_id: 9999,
            title: "still a ghost".to_string(),
        });
        app.world_mut().write_message(EntityStallDestroy {
            unique_id: 9999,
            error_code: 0,
        });
        app.update();
        assert!(app.world().get::<StallOwner>(entity).is_none());
    }

    /// A rename with no preceding create is dropped rather than synthesised:
    /// 0x30BB carries no decoration id.
    #[test]
    fn a_rename_without_a_create_does_not_invent_a_stall() {
        let (mut app, entity) = app_with_entity(7);

        app.world_mut().write_message(EntityStallTitleUpdate {
            unique_id: 7,
            title: "no stall here".to_string(),
        });
        app.update();
        assert!(app.world().get::<StallOwner>(entity).is_none());
    }

    /// The model stands with its owner while the stall is open, and only then.
    #[test]
    fn the_model_comes_and_goes_with_the_stall() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            NetworkEntitiesPlugin,
            StallEntitiesPlugin,
        ))
        .init_asset::<crate::assets::bsr::resource::SroResource>();
        let model = StallModel("data://res/item/china/item/cj_store.bsr");
        let owner = app.world_mut().spawn((NetworkId(4242), model)).id();
        let stands = |app: &mut App| {
            let mut stands = app
                .world_mut()
                .query_filtered::<&ChildOf, With<StallStand>>();
            let owners = stands.iter(app.world()).map(ChildOf::parent);
            owners.collect::<Vec<_>>()
        };

        app.world_mut().write_message(EntityStallCreate {
            unique_id: 4242,
            title: "Shop".to_string(),
            decoration_id: 0,
        });
        app.update();
        assert_eq!(stands(&mut app), [owner]);

        app.world_mut().write_message(EntityStallDestroy {
            unique_id: 4242,
            error_code: 0,
        });
        app.update();
        assert!(stands(&mut app).is_empty());
    }
}
