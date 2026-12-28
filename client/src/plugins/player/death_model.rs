//! What is left of a creature that falls to pieces, such as a tomb stone: its body gives way
//! to a model of its own that has nothing but the fall [F OpenVSRO, e404152d5]. The body of
//! most of them has no fall.

use bevy::app::AnimationSystems;
use bevy::prelude::*;

use super::{clip_duration, play_death_animations, DeadWrapper, KnockedDown};
use crate::assets::bsr::resource::{SroResource, ANIM_TYPE_DEAD, ANIM_TYPE_DIE};
use crate::commands::{AnimationLibrary, SpawnedFromResource};
use crate::plugins::combat::{Dying, EntityDied};
use crate::plugins::dynamic_resource_loader::UnloadedResource;
use crate::plugins::net::entities::{CharacterRef, RemoteEntity};
use crate::plugins::textdata::Tables;
use crate::scenes::in_playable_world;

/// The model that a creature dies into, loaded from when the creature comes into view, so
/// that it is there when the creature dies.
#[derive(Component)]
struct DeathModel(Handle<SroResource>);

/// The clip that follows the fall. For most it is the last picture of the fall, for Isis and
/// Sekhmet most of what there is to see.
///
/// **Stated deviation (ADR 0009):** it runs once, in the original over and over. The corpse
/// is gone before one of these two is through with it.
#[derive(Component)]
struct ThenLies(AnimationNodeIndex);

pub(super) fn plugin(app: &mut App) {
    // `play_death_animations` passes over a body that is dead already.
    let give_way = give_way.before(play_death_animations);
    let systems = (load_death_models, give_way, lie_after_the_fall);
    app.add_systems(Update, systems.run_if(in_playable_world))
        // The loader hangs a body on in `Update`: it falls before the first picture of it.
        .add_systems(
            PostUpdate,
            fall.before(AnimationSystems).run_if(in_playable_world),
        );
}

fn load_death_models(
    came: Query<(Entity, &RemoteEntity, &CharacterRef), Added<CharacterRef>>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (creature, _, character) in came
        .iter()
        .filter(|(_, kind, _)| **kind == RemoteEntity::Monster)
    {
        let row = tables.character_data.get(&(character.0 as i32));
        let effects = tables.skill_effects.character(row);
        if let Some(model) = effects.and_then(|effects| effects.death_model.clone()) {
            let model = DeathModel(asset_server.load(model));
            commands.entity(creature).try_insert(model);
        }
    }
}

/// Who dies on its feet is to have its death model. Who lies on the ground dies as it is.
fn give_way(
    mut deaths: MessageReader<EntityDied>,
    creatures: Query<(&DeathModel, &Children)>,
    bodies: Query<Has<KnockedDown>, With<AnimationLibrary>>,
    mut commands: Commands,
) {
    for EntityDied(creature) in deaths.read() {
        let Ok((model, children)) = creatures.get(*creature) else {
            continue;
        };
        let lies = |child| bodies.get(child).is_ok_and(|lies| lies);
        if children.iter().any(lies) {
            continue;
        }
        for body in children.iter().filter(|child| bodies.contains(*child)) {
            commands.entity(body).try_insert(DeadWrapper);
        }
        let model = UnloadedResource(model.0.clone());
        commands.entity(*creature).try_insert(model);
    }
}

/// The death model is there: the body it stands for goes, and it falls. The corpse stays
/// until the fall is over.
fn fall(
    mut came: Query<
        (
            Entity,
            &ChildOf,
            &SpawnedFromResource,
            &AnimationLibrary,
            &AnimationGraphHandle,
            &mut AnimationPlayer,
        ),
        (Added<AnimationLibrary>, Without<DeadWrapper>),
    >,
    creatures: Query<(&DeathModel, &Children)>,
    bodies: Query<(), With<AnimationLibrary>>,
    graphs: Res<Assets<AnimationGraph>>,
    clips: Res<Assets<AnimationClip>>,
    mut commands: Commands,
) {
    for (body, child_of, made_from, library, graph, mut player) in &mut came {
        let creature = child_of.parent();
        let Ok((model, children)) = creatures.get(creature) else {
            continue;
        };
        if made_from.0 != model.0 {
            continue;
        }
        for other in children
            .iter()
            .filter(|child| *child != body && bodies.contains(*child))
        {
            commands.entity(other).try_despawn();
        }
        commands.entity(body).try_insert(DeadWrapper);
        let clip = |typ| library.entries.iter().find(|clip| clip.anim_type == typ);
        let Some(die) = clip(ANIM_TYPE_DIE) else {
            continue;
        };
        player.stop_all();
        player.play(die.node);
        if let Some(dead) = clip(ANIM_TYPE_DEAD) {
            commands.entity(body).try_insert(ThenLies(dead.node));
        }
        if let Some(secs) = clip_duration(die.node, graph, &graphs, &clips) {
            commands
                .entity(creature)
                .try_insert(Dying::for_at_least(secs));
        }
    }
}

fn lie_after_the_fall(
    mut bodies: Query<(Entity, &ThenLies, &mut AnimationPlayer)>,
    mut commands: Commands,
) {
    for (body, then, mut player) in &mut bodies {
        if player.all_finished() {
            player.stop_all();
            player.play(then.0);
            commands.entity(body).try_remove::<ThenLies>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::AnimationLibraryEntry;
    use crate::plugins::player::DownPhase;

    const DIE: usize = 1;
    const DEAD: usize = 2;

    /// A model with a clip each of the types in `clips`, on `creature`.
    fn hang_on(
        app: &mut App,
        creature: Entity,
        model: &Handle<SroResource>,
        clips: &[(u32, usize)],
    ) -> Entity {
        let clips = clips
            .iter()
            .map(|&(anim_type, node)| AnimationLibraryEntry {
                group: "default".to_string(),
                anim_type,
                label: String::new(),
                node: AnimationNodeIndex::new(node),
                events: Vec::new(),
            });
        let library = AnimationLibrary {
            entries: clips.collect(),
        };
        let body = (
            SpawnedFromResource(model.clone()),
            library,
            AnimationPlayer::default(),
            AnimationGraphHandle(Handle::default()),
            ChildOf(creature),
        );
        app.world_mut().spawn(body).id()
    }

    /// A tomb stone with its body, and the model of its shards.
    fn tomb_stone() -> (App, Entity, Entity, Handle<SroResource>) {
        let mut app = App::new();
        app.init_resource::<Assets<AnimationGraph>>()
            .init_resource::<Assets<AnimationClip>>()
            .init_resource::<Assets<SroResource>>()
            .add_message::<EntityDied>()
            .add_systems(Update, (give_way, fall, lie_after_the_fall).chain());
        let models = app.world().resource::<Assets<SroResource>>();
        let [whole, shards] = [0, 1].map(|_| models.reserve_handle());
        let stone = app.world_mut().spawn(DeathModel(shards.clone())).id();
        let body = hang_on(&mut app, stone, &whole, &[]);
        app.update();
        (app, stone, body, shards)
    }

    fn plays(app: &App, body: Entity, node: usize) -> bool {
        let player = app.world().get::<AnimationPlayer>(body).unwrap();
        player.is_playing_animation(AnimationNodeIndex::new(node))
    }

    /// Its body is there until the shards are, and the shards fall and lie there.
    #[test]
    fn who_dies_on_its_feet_falls_to_pieces() {
        let (mut app, stone, body, shards) = tomb_stone();
        app.world_mut().write_message(EntityDied(stone));
        app.update();
        let loads = app.world().get::<UnloadedResource>(stone).unwrap();
        assert_eq!(loads.0, shards);
        assert!(app.world().get::<DeadWrapper>(body).is_some());

        let clips = [(ANIM_TYPE_DIE, DIE), (ANIM_TYPE_DEAD, DEAD)];
        let remains = hang_on(&mut app, stone, &shards, &clips);
        app.update();
        assert!(app.world().get_entity(body).is_err());
        assert!(app.world().get::<DeadWrapper>(remains).is_some());
        assert!(plays(&app, remains, DIE) && !plays(&app, remains, DEAD));

        let mut remains_player = app.world_mut().get_mut::<AnimationPlayer>(remains).unwrap();
        remains_player.stop_all();
        app.update();
        assert!(plays(&app, remains, DEAD));
    }

    #[test]
    fn who_dies_on_the_ground_keeps_its_body() {
        let (mut app, stone, body, _) = tomb_stone();
        let down = KnockedDown {
            phase: DownPhase::Falling,
            hold: 0.0,
            prone: None,
            damage: None,
            get_up: None,
            die: None,
        };
        app.world_mut().entity_mut(body).insert(down);
        app.world_mut().write_message(EntityDied(stone));
        app.update();
        assert!(app.world().get::<UnloadedResource>(stone).is_none());
        assert!(app.world().get::<DeadWrapper>(body).is_none());
    }
}
