//! Haroeris and Seth have a model for each of their shapes. A skill says which shape they are to
//! have (`'msch'`), and they turn with the next one that says when, on its first picture or
//! after its last ([`Turn`]) [F OpenVSRO, e404152d5].

use bevy::app::AnimationSystems;
use bevy::prelude::*;
use packets::agent::entity_spawn::Interaction;
use packets::agent::prelude::ObjectActionUpdate;

use super::MovementAnims;
use crate::assets::bsr::resource::SroResource;
use crate::assets::textdata::characterdata::CharacterDataRow;
use crate::assets::textdata::skilldata::shape;
use crate::assets::textdata::skilleffect::Turn;
use crate::commands::AnimationLibrary;
use crate::plugins::combat::Dying;
use crate::plugins::dynamic_resource_loader::UnloadedResource;
use crate::plugins::net::entities::{CharacterRef, NetworkEntities, RemoteEntity};
use crate::plugins::skills::cast::{advance_pending_swings, SkillSwingStarted};
use crate::plugins::textdata::Tables;
use crate::scenes::in_playable_world;

/// The models of who has several shapes, loaded from when it comes into view, so that the next
/// is there when it turns.
#[derive(Component)]
struct Shapes(Vec<Handle<SroResource>>);

/// Who has this gets the model with the next skill that says when.
#[derive(Component)]
struct TurnsInto(Handle<SroResource>);

/// The skill runs after which this one turns.
#[derive(Component)]
struct TurnsAfter(Timer);

/// The new body of this one is on its way. What it casts waits for it.
#[derive(Component)]
pub(crate) struct Turning;

pub(super) fn plugin(app: &mut App) {
    let turn = (load_shapes, turn_first, turn_last).before(advance_pending_swings);
    app.add_systems(Update, turn.run_if(in_playable_world))
        .add_systems(
            PostUpdate,
            change_bodies
                .before(AnimationSystems)
                .run_if(in_playable_world),
        );
}

/// The model of a monster that turned before it came into view.
pub(crate) fn model_path(shown: Option<&Interaction>, row: &CharacterDataRow) -> Option<String> {
    let (kind, number) = shown?.typed_value?;
    let shape = shape(number.into()).filter(|_| kind == 2)?;
    row.resource_paths().nth(shape.into())
}

fn load_shapes(
    came: Query<(Entity, &RemoteEntity, &CharacterRef), Added<CharacterRef>>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (monster, _, character) in came
        .iter()
        .filter(|(_, kind, _)| **kind == RemoteEntity::Monster)
    {
        let row = tables.character_data.get(&(character.0 as i32));
        let paths = row.into_iter().flat_map(CharacterDataRow::resource_paths);
        let paths: Vec<_> = paths.collect();
        if paths.len() > 1 {
            let models = paths.into_iter().map(|path| asset_server.load(path));
            let shapes = Shapes(models.collect());
            commands.entity(monster).try_insert(shapes);
        }
    }
}

/// A new body is to come for `monster`, if a skill said which.
fn turn(mut monster: EntityWorldMut) {
    if let Some(TurnsInto(model)) = monster.take() {
        monster.insert((UnloadedResource(model), Turning));
    }
}

fn turn_first(
    mut updates: MessageReader<ObjectActionUpdate>,
    net: Res<NetworkEntities>,
    tables: Res<Tables>,
    monsters: Query<&Shapes>,
    mut commands: Commands,
) {
    for update in updates.read() {
        let ObjectActionUpdate::Success {
            skill_id, source, ..
        } = update
        else {
            continue;
        };
        let Some(caster) = net.get(*source) else {
            continue;
        };
        let Ok(shapes) = monsters.get(caster) else {
            continue;
        };
        let Some(skill) = tables.skill_data.get(&(*skill_id as i32)) else {
            continue;
        };
        let next = skill.turns_into();
        if let Some(model) = next.and_then(|shape| shapes.0.get(usize::from(shape))) {
            let next = TurnsInto(model.clone());
            commands.entity(caster).try_insert(next);
        }
        let look = tables.skill_data.look(*skill_id);
        let effects = look.and_then(|it| tables.skill_effects.get(it));
        if effects.is_some_and(|it| it.aniset.turn == Some(Turn::First)) {
            commands.entity(caster).queue_silenced(turn);
        }
    }
}

fn turn_last(
    time: Res<Time>,
    mut swings: MessageReader<SkillSwingStarted>,
    tables: Res<Tables>,
    mut waiting: Query<(Entity, &mut TurnsAfter), Without<Dying>>,
    mut commands: Commands,
) {
    for (monster, mut after) in &mut waiting {
        if after.0.tick(time.delta()).just_finished() {
            let mut monster = commands.entity(monster);
            monster.try_remove::<TurnsAfter>().queue_silenced(turn);
        }
    }
    for swing in swings.read() {
        let effects = tables.skill_effects.get(&swing.codename);
        if effects.is_some_and(|it| it.aniset.turn == Some(Turn::Last)) {
            let secs = swing.charge_secs + swing.duration_secs;
            let after = TurnsAfter(Timer::from_seconds(secs, TimerMode::Once));
            commands.entity(swing.owner).try_insert(after);
        }
    }
}

/// The new body is out of sight until it can move. Then it is there instead of the old one.
fn change_bodies(
    came: Query<(Entity, &ChildOf), Added<AnimationLibrary>>,
    can_move: Query<(Entity, &ChildOf), Added<MovementAnims>>,
    turning: Query<&Children, With<Turning>>,
    bodies: Query<(), With<AnimationLibrary>>,
    mut commands: Commands,
) {
    for (body, child_of) in &came {
        if turning.contains(child_of.parent()) {
            commands.entity(body).try_insert(Visibility::Hidden);
        }
    }
    for (body, child_of) in &can_move {
        let monster = child_of.parent();
        let Ok(children) = turning.get(monster) else {
            continue;
        };
        for old in children
            .iter()
            .filter(|child| *child != body && bodies.contains(*child))
        {
            commands.entity(old).try_despawn();
        }
        commands.entity(body).try_insert(Visibility::Inherited);
        commands.entity(monster).try_remove::<Turning>();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use packets::agent::ingame::ActionKind;

    use super::*;
    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::assets::textdata::test_row;
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::textdata::{ClientSkillData, ClientSkillEffects};

    const TELLS: u32 = 1;
    const FIRST: u32 = 2;
    const LAST: u32 = 3;

    /// One skill says that the second shape is next. One of the others turns who casts it at its
    /// start, one when it is over.
    fn tables() -> Tables {
        let msch = i64::from(u32::from_be_bytes(*b"msch")).to_string();
        let skills = [(TELLS, "TELLS"), (FIRST, "FIRST"), (LAST, "LAST")];
        let skills = skills.map(|(id, name)| {
            let mut row = vec!["0".to_string(); 119];
            (row[1], row[3]) = (id.to_string(), name.to_string());
            if id == TELLS {
                (row[69], row[70]) = (msch.clone(), "5".to_string());
            }
            (id as i32, test_row(row))
        });
        let sets = [("FIRST", "after"), ("LAST", "before")].map(|(name, turn)| {
            let mut row = [""; 27];
            (row[0], row[2], row[10]) = ("1", name, turn);
            row.join("\t")
        });
        let sets = sets.join("\n");
        let sheet = format!("#section\tskillaniset2\n{sets}\n#section\tskilleffectset\n");
        let effects = parse_skilleffect(&sheet).expect("two sections of a sheet");
        Tables {
            skill_data: ClientSkillData::from_rows(skills),
            skill_effects: ClientSkillEffects::from_table(effects),
            ..default()
        }
    }

    /// Seth in his first shape, and the model of his second.
    fn seth() -> (App, Entity, Handle<SroResource>) {
        let mut app = App::new();
        app.init_resource::<Assets<SroResource>>()
            .init_resource::<Time>()
            .init_resource::<NetworkEntities>()
            .insert_resource(tables())
            .add_message::<ObjectActionUpdate>()
            .add_message::<SkillSwingStarted>()
            .add_systems(Update, (turn_first, turn_last, change_bodies).chain());
        let models = app.world().resource::<Assets<SroResource>>();
        let models = [models.reserve_handle(), models.reserve_handle()];
        let second = models[1].clone();
        let seth = (NetworkId(7), Shapes(models.into()));
        let seth = app.world_mut().spawn(seth).id();
        (app, seth, second)
    }

    fn casts(app: &mut App, skill_id: u32) {
        app.world_mut().write_message(ObjectActionUpdate::Success {
            unknown: 0x3002,
            skill_id,
            source: 7,
            instance: 1,
            target: 0,
            kind: ActionKind::None,
        });
        app.update();
    }

    /// The model that is to be the new body.
    fn loads(app: &App, monster: Entity) -> Option<&Handle<SroResource>> {
        let monster = app.world().entity(monster);
        let model = monster.get::<UnloadedResource>()?;
        monster.contains::<Turning>().then_some(&model.0)
    }

    #[test]
    fn a_monster_turns_with_the_next_skill_that_says_when() {
        let (mut app, seth, second) = seth();
        casts(&mut app, FIRST);
        casts(&mut app, TELLS);
        assert_eq!(loads(&app, seth), None);
        casts(&mut app, FIRST);
        assert_eq!(loads(&app, seth), Some(&second));

        // Its old body stays until the new one can move.
        let body = || (AnimationLibrary { entries: vec![] }, ChildOf(seth));
        let [old, new] = [body(), body()].map(|body| app.world_mut().spawn(body).id());
        app.update();
        let sight = |app: &App, body| app.world().get::<Visibility>(body).copied();
        assert_eq!(sight(&app, new), Some(Visibility::Hidden));
        assert!(app.world().get_entity(old).is_ok());
        let still = AnimationNodeIndex::new(1);
        let anims = MovementAnims::standing(still, still);
        app.world_mut().entity_mut(new).insert(anims);
        app.update();
        assert_eq!(sight(&app, new), Some(Visibility::Inherited));
        assert!(app.world().get_entity(old).is_err());
        assert!(!app.world().entity(seth).contains::<Turning>());
    }

    #[test]
    fn a_monster_can_turn_when_the_skill_is_over() {
        let (mut app, seth, second) = seth();
        casts(&mut app, TELLS);
        app.world_mut().write_message(SkillSwingStarted {
            owner: seth,
            wrapper: seth,
            skill_id: Some(LAST),
            codename: "LAST".to_string(),
            anim_type: None,
            charge_secs: 0.5,
            hit_times: vec![],
            duration_secs: 1.0,
            waits: false,
            target: None,
            flying_speed: None,
            instance: None,
            flight_secs: 0.0,
        });
        app.update();
        for turned in [None, Some(&second)] {
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_secs(1));
            app.update();
            assert_eq!(loads(&app, seth), turned);
        }
    }

    #[test]
    fn who_turned_out_of_sight_comes_in_its_shape() {
        let mut row = vec!["0".to_string(); 105];
        row[52] = "seth.bsr,seth_t2.bsr,seth_t3.bsr".to_string();
        let seth = test_row(row);
        let comes_as = |typed_value| {
            let shown = Interaction {
                typed_value,
                ..default()
            };
            model_path(Some(&shown), &seth)
        };
        let third = "data://res/seth_t3.bsr".to_string();
        assert_eq!(comes_as(Some((2, 6))), Some(third));
        // What a box of Pandora has left of its HP.
        assert_eq!(comes_as(Some((1, 6))), None);
        assert_eq!(comes_as(None), None);
    }
}
