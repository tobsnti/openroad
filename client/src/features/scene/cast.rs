//! The figures of a scene: who comes and goes, where they stand and walk, and what they do
//! [F OpenVSRO, e404152d5: CGScript, CICScriptObjManager].
//!
//! Idea: a double plays the player, and the character itself is not to be seen until the scene
//! is over. So nothing that a scene does with it needs to be undone. The players that a scene
//! makes up ([`Step::Somebody`], only the one with the roc has some) are not shown.

use std::collections::HashMap;

use bevy::camera::visibility::VisibilitySystems;
use bevy::prelude::*;
use sro_formats::scene_script::{Motion, Step, PLAYER};

use super::{file_path, here, Cue, OfScene, Over, Playing, Tell};
use crate::commands::MaterialSet;
use crate::plugins::cos::{ActiveCosList, CosEntity};
use crate::plugins::dynamic_resource_loader::{load_creature, MirroredResource};
use crate::plugins::hud::inventory::paperdoll::{equipment_refs, spawn_double, Looks};
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::entities::{NetworkId, RemoteEntity, RemoteMovement, REMOTE_TURN_SPEED};
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::act::{Acts, Still};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;
use crate::plugins::world_origin::WorldOrigin;
use crate::scenes::game_scene::facing;
use crate::util::mesh::{mirrored, needs_winding_reversal};

pub(super) fn plugin(app: &mut App) {
    let systems = (enter, perform, turn).chain().in_set(Performs);
    app.init_resource::<Figures>()
        .add_observer(put_back)
        .add_systems(
            Update,
            systems.after(Tell).run_if(resource_exists::<Playing>),
        )
        .add_systems(
            PostUpdate,
            hide.before(VisibilitySystems::VisibilityPropagate)
                .run_if(resource_exists::<Playing>),
        );
}

/// The figures have done what they were told.
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Performs;

/// Who is there, by the names that the scene gives them.
#[derive(Resource, Default)]
pub(super) struct Figures {
    pub named: HashMap<String, Entity>,
    /// The other players are not to be seen, nor anybody's pets.
    alone: bool,
}

/// It turns until it looks there.
#[derive(Component)]
struct Turns(Quat);

/// Somebody of the world, whom one does not see while the scene plays.
#[derive(Component)]
struct Unseen;

fn enter(
    mut cues: MessageReader<Cue>,
    player: Query<(&CharacterInfo, &Inventory, &Transform), With<Player>>,
    origin: Res<WorldOrigin>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut figures: ResMut<Figures>,
    mut commands: Commands,
) {
    for Cue(step) in cues.read() {
        let (name, figure) = match step {
            Step::Start { alone } => {
                figures.alone = *alone;
                let double = player.single().ok().and_then(|(info, inventory, place)| {
                    spawn_double(
                        Looks::of(info.stats.as_ref()?),
                        &equipment_refs(inventory),
                        place.with_scale(Vec3::ONE),
                        &tables,
                        &asset_server,
                        &mut commands,
                    )
                });
                (PLAYER, double)
            }
            Step::Figure {
                name,
                code,
                at,
                heading,
                size,
            } => {
                let place = Transform {
                    translation: here(*at, &origin),
                    rotation: facing(*heading),
                    scale: Vec3::splat(*size),
                };
                let creature = spawn_creature(code, place, &tables, &asset_server, &mut commands);
                (name.as_str(), creature)
            }
            Step::FigureGone(name) => {
                if let Some(figure) = figures.named.remove(name) {
                    commands.entity(figure).despawn();
                }
                continue;
            }
            _ => continue,
        };
        let Some(figure) = figure else {
            warn!("scene: {name} cannot come: {step:?}");
            continue;
        };
        commands.entity(figure).insert((
            OfScene,
            Name::from(format!("scene: {name}")),
            RemoteEntity::Npc,
            RemoteMovement::default(),
        ));
        figures.named.insert(name.to_owned(), figure);
    }
}

/// Somebody of `characterdata`, by its code name.
fn spawn_creature(
    code: &str,
    place: Transform,
    tables: &Tables,
    asset_server: &AssetServer,
    commands: &mut Commands,
) -> Option<Entity> {
    let characters = &tables.character_data;
    let mut rows = characters.data()?.values();
    let row = rows.find(|row| row.code_name() == code)?;
    let path = characters.model_path(row)?;
    let place = mirrored(place);
    let clothes = MaterialSet(row.material_set());
    let mut creature = commands.spawn((place, Visibility::default(), clothes));
    if needs_winding_reversal(&place.to_matrix()) {
        creature.insert(MirroredResource);
    }
    load_creature(&mut creature, asset_server, path);
    Some(creature.id())
}

fn perform(
    mut cues: MessageReader<Cue>,
    figures: Res<Figures>,
    origin: Res<WorldOrigin>,
    asset_server: Res<AssetServer>,
    mut places: Query<(&mut Transform, &mut RemoteMovement)>,
    mut commands: Commands,
) {
    for Cue(step) in cues.read() {
        let (Step::Stand { name, .. }
        | Step::Turn { name, .. }
        | Step::Walk { name, .. }
        | Step::Pace { name, .. }
        | Step::Speed { name, .. }
        | Step::Still(name)
        | Step::Move { name, .. }
        | Step::Rest(name)) = step
        else {
            continue;
        };
        let Some(&figure) = figures.named.get(name) else {
            continue;
        };
        let Ok((mut place, mut movement)) = places.get_mut(figure) else {
            continue;
        };
        let mut figure = commands.entity(figure);
        match step {
            Step::Stand { at, heading, .. } => {
                place.translation = here(*at, &origin);
                place.rotation = facing(*heading);
                movement.target = None;
                figure.remove::<Turns>();
            }
            Step::Turn { heading, .. } => {
                figure.insert(Turns(facing(*heading)));
            }
            Step::Walk { to, .. } => {
                movement.target = Some(here(*to, &origin));
                figure.remove::<Turns>();
            }
            Step::Pace { runs, .. } => movement.walking = !runs,
            Step::Speed { runs, speed, .. } if movement.walking != *runs => {
                movement.speed = *speed;
            }
            Step::Still(_) => {
                figure.insert(Still);
            }
            Step::Move { motion, .. } => {
                figure.insert(match motion {
                    Motion::Kind(kind) => Acts::Kind(*kind),
                    Motion::File(file) => {
                        let file = format!("data://{}", file_path(file));
                        Acts::File(asset_server.load(file))
                    }
                });
            }
            Step::Rest(_) => {
                figure.insert(Acts::No);
            }
            _ => {}
        }
    }
}

fn turn(time: Res<Time>, mut figures: Query<(&mut Transform, &Turns)>) {
    let share = (REMOTE_TURN_SPEED * time.delta_secs()).min(1.0);
    for (mut place, Turns(there)) in &mut figures {
        place.rotation = place.rotation.slerp(*there, share);
    }
}

/// Again and again, since others come into view meanwhile, and after all of `Update`, where the
/// players are shown and hidden for the sake of the game masters.
#[allow(clippy::type_complexity)]
fn hide(
    figures: Res<Figures>,
    own_pets: Res<ActiveCosList>,
    mut others: Query<
        (
            Entity,
            Has<Player>,
            Option<&RemoteEntity>,
            Has<CosEntity>,
            Option<&NetworkId>,
            &mut Visibility,
        ),
        (Or<(With<Player>, With<RemoteEntity>)>, Without<OfScene>),
    >,
    mut commands: Commands,
) {
    let doubled = figures.named.contains_key(PLAYER);
    for (other, player, kind, pet, id, mut visibility) in &mut others {
        let own = player || id.is_some_and(|id| own_pets.get(id.0).is_some());
        let another = pet || kind == Some(&RemoteEntity::Player);
        if (own && doubled) || (another && figures.alone) {
            visibility.set_if_neq(Visibility::Hidden);
            commands.entity(other).try_insert(Unseen);
        }
    }
}

fn put_back(
    _: On<Over>,
    mut unseen: Query<(Entity, &mut Visibility), With<Unseen>>,
    mut figures: ResMut<Figures>,
    mut commands: Commands,
) {
    *figures = Figures::default();
    for (other, mut visibility) in &mut unseen {
        *visibility = Visibility::Inherited;
        commands.entity(other).remove::<Unseen>();
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::pet::CosKind;

    use super::*;
    use crate::plugins::cos::CosStatus;

    #[test]
    fn whom_one_does_not_see_in_a_scene_is_there_again_after_it() {
        let kind = CosKind::GrabPet;
        let own_pet = CosStatus {
            unique_id: 7,
            ref_id: 0,
            kind,
            name: None,
            hp: 1,
            hp_max: 1,
            local_only: false,
        };
        let mut app = App::new();
        app.init_resource::<Figures>()
            .insert_resource(ActiveCosList(vec![own_pet]))
            .add_observer(put_back)
            // Others say in every frame that all of them are to be seen.
            .add_systems(Update, |mut all: Query<&mut Visibility>| {
                for mut visibility in &mut all {
                    *visibility = Visibility::Inherited;
                }
            })
            .add_systems(PostUpdate, hide);
        let world = app.world_mut();
        let seen = Visibility::Inherited;
        let pet = CosEntity {
            kind,
            owner_uid: None,
        };
        let who = [
            world.spawn((Player, seen)).id(),
            world
                .spawn((RemoteEntity::Npc, NetworkId(7), pet, seen))
                .id(),
            world.spawn((RemoteEntity::Player, seen)).id(),
            world
                .spawn((RemoteEntity::Npc, NetworkId(8), pet, seen))
                .id(),
            world.spawn((RemoteEntity::Npc, seen)).id(),
        ];
        let away = |app: &App| {
            let hidden = Some(&Visibility::Hidden);
            who.map(|who| app.world().get::<Visibility>(who) == hidden)
        };
        let mut figures = app.world_mut().resource_mut::<Figures>();
        figures.named.insert(PLAYER.to_owned(), Entity::PLACEHOLDER);
        app.update();
        assert_eq!(away(&app), [true, true, false, false, false]);

        app.world_mut().resource_mut::<Figures>().alone = true;
        app.update();
        app.update();
        assert_eq!(away(&app), [true, true, true, true, false]);

        app.world_mut().trigger(Over { stays: false });
        assert_eq!(away(&app), [false; 5]);
    }
}
