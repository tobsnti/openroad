//! An attack pet that is set to attack goes for whom its owner strikes.
//!
//! Idea: it is the client that sends it, and the owner's own skill is what tells it to
//! [F OpenVSRO, e404152d5]. Whom a pet is after is kept on the pet: so the next blow at
//! somebody else does not call it away, and it is forgotten with the pet.

use std::time::Duration;

use bevy::prelude::*;

use packets::agent::ingame::ObjectActionUpdate;
use packets::agent::pet::{AttackPetSettings, CosKind, PetActionResponse, PET_ACTION_ATTACK};

use super::pet::PetCommand;
use super::CosCommand;
use crate::plugins::combat::TargetLiveness;
use crate::plugins::hud::cos::state::CosState;
use crate::plugins::net::entities::{NetworkEntities, NetworkId, RemoteMovement};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

/// How long after it came to stand a pet that uses no skill is still after its target.
const PATIENCE: Duration = Duration::from_secs(3);

/// Whom a pet was sent at, as long as it is after it.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Quarry {
    target: u32,
    /// When the pet gives up, a time of the app. Its next skill stops this clock.
    gives_up: Option<Duration>,
}

/// Whether `skill` is an attack, as `skilleffect.txt` has it.
fn attacks(tables: &Tables, skill: u32) -> bool {
    let look = tables.skill_data.look(skill);
    let entry = look.and_then(|look| tables.skill_effects.get(look));
    entry.is_some_and(|entry| entry.aniset.attacks)
}

/// The player begins a skill that attacks (0xB070), and each attack pet that is set to attack
/// and is after nobody goes for the same target. A skill of a pet shows that it fights.
#[allow(clippy::too_many_arguments)]
pub fn join_the_fight(
    mut actions: MessageReader<ObjectActionUpdate>,
    player: Query<&NetworkId, With<Player>>,
    pets: Res<CosState>,
    index: Res<NetworkEntities>,
    tables: Res<Tables>,
    liveness: TargetLiveness,
    mut quarries: Query<&mut Quarry>,
    mut orders: MessageWriter<PetCommand>,
) {
    let player = player.single().ok().map(|id| id.0);
    let mut struck = None;
    for action in actions.read() {
        let ObjectActionUpdate::Success {
            skill_id,
            source,
            target,
            ..
        } = action
        else {
            continue;
        };
        if player == Some(*source) {
            struck = struck.or(Some(*target).filter(|_| attacks(&tables, *skill_id)));
        } else if let Some(pet) = index.get(*source) {
            if let Ok(mut quarry) = quarries.get_mut(pet) {
                quarry.gives_up = None;
            }
        }
    }
    let lives = |id: u32| index.get(id).filter(|body| !liveness.is_known_dead(*body));
    let Some(target) = struck.filter(|target| lives(*target).is_some()) else {
        return;
    };
    let fighters = pets.cos.iter().filter(|pet| {
        pet.kind == CosKind::GrowthPet && AttackPetSettings(pet.settings()).is_offensive()
    });
    for pet in fighters {
        if lives(pet.unique_id).is_some_and(|body| !quarries.contains(body)) {
            orders.write(PetCommand::Attack {
                unique_id: pet.unique_id,
                target_unique_id: target,
            });
        }
    }
}

/// A pet that is sent at somebody is after that one, and one that is called back after nobody.
pub fn keep_quarry(
    mut orders: MessageReader<PetCommand>,
    mut calls: MessageReader<CosCommand>,
    index: Res<NetworkEntities>,
    mut commands: Commands,
) {
    for call in calls.read() {
        let CosCommand::Follow(pet) = call else {
            continue;
        };
        if let Some(pet) = index.get(*pet) {
            commands.entity(pet).try_remove::<Quarry>();
        }
    }
    for order in orders.read() {
        let PetCommand::Attack {
            unique_id,
            target_unique_id: target,
        } = *order
        else {
            continue;
        };
        if let Some(pet) = index.get(unique_id) {
            let gives_up = None;
            commands.entity(pet).try_insert(Quarry { target, gives_up });
        }
    }
}

/// A pet gives up a target that is dead or out of sight and one that the server does not let
/// it attack (0xB0C5), and any once it stands without having struck for [`PATIENCE`].
pub fn give_up_quarry(
    mut answers: MessageReader<PetActionResponse>,
    index: Res<NetworkEntities>,
    time: Res<Time>,
    liveness: TargetLiveness,
    mut pets: Query<(Entity, &NetworkId, &mut Quarry, Option<Ref<RemoteMovement>>)>,
    mut commands: Commands,
) {
    let refused = answers.read().filter_map(|answer| {
        let attack = answer.action == PET_ACTION_ATTACK && answer.error_code.is_some();
        attack.then_some(answer.unique_id)
    });
    let refused: Vec<u32> = refused.collect();
    let now = time.elapsed();
    for (pet, id, mut quarry, movement) in &mut pets {
        let came_to_stand =
            movement.is_some_and(|movement| movement.is_changed() && movement.target.is_none());
        if came_to_stand && quarry.gives_up.is_none() {
            quarry.gives_up = Some(now + PATIENCE);
        }
        let target = index.get(quarry.target);
        let lives = target.is_some_and(|target| !liveness.is_known_dead(target));
        let waits = quarry.gives_up.is_none_or(|at| now < at);
        if !lives || !waits || refused.contains(&id.0) {
            commands.entity(pet).try_remove::<Quarry>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use packets::agent::ingame::ActionKind;

    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::assets::textdata::test_row;
    use crate::plugins::cos::pet::test::pet;
    use crate::plugins::net::entities::{EntityVitals, NetworkEntitiesPlugin};
    use crate::plugins::textdata::{ClientSkillData, ClientSkillEffects};

    const ME: u32 = 1;
    const PET: u32 = 11;
    const TIGER: u32 = 21;
    const BEAR: u32 = 22;
    const BLOW: u32 = 70;
    const CURE: u32 = 71;

    /// A skill that attacks and one that does not.
    fn tables() -> Tables {
        let skill = |code: &str| {
            let mut columns = vec![String::from("0"); 118];
            columns[3] = code.into();
            columns[5] = "xxx".into();
            test_row(columns)
        };
        let look = |code: &str, attacks: &str| {
            let mut columns = [""; 27];
            (columns[0], columns[2], columns[25]) = ("1", code, attacks);
            columns.join("\t")
        };
        let rows = [look("BLOW", "1"), look("CURE", "0")].join("\n");
        let sheet = format!("#section\tskillaniset2\n{rows}\n");
        Tables {
            skill_data: ClientSkillData::from_rows([
                (BLOW as i32, skill("BLOW")),
                (CURE as i32, skill("CURE")),
            ]),
            skill_effects: ClientSkillEffects::from_table(parse_skilleffect(&sheet).unwrap()),
            ..default()
        }
    }

    /// The player with one pet, and a tiger and a bear.
    fn world(kind: CosKind, settings: u32) -> App {
        let mut app = App::new();
        app.add_plugins(NetworkEntitiesPlugin)
            .add_message::<ObjectActionUpdate>()
            .add_message::<PetActionResponse>()
            .add_message::<PetCommand>()
            .add_message::<CosCommand>()
            .init_resource::<Time>()
            .insert_resource(tables())
            .insert_resource(CosState {
                cos: vec![pet(kind, settings)],
            })
            .add_systems(
                Update,
                (join_the_fight, keep_quarry, give_up_quarry).chain(),
            );
        app.world_mut().spawn((NetworkId(ME), Player));
        app.world_mut()
            .spawn((NetworkId(PET), RemoteMovement::default()));
        for uid in [TIGER, BEAR] {
            app.world_mut().spawn(NetworkId(uid));
        }
        app.update();
        app
    }

    fn wolf() -> App {
        world(CosKind::GrowthPet, AttackPetSettings::OFFENSIVE)
    }

    fn body(app: &App, uid: u32) -> Entity {
        app.world().resource::<NetworkEntities>().get(uid).unwrap()
    }

    /// `source` uses `skill` at `target`, and `secs` go by.
    fn uses(app: &mut App, source: u32, skill_id: u32, target: u32, secs: f32) {
        app.world_mut().write_message(ObjectActionUpdate::Success {
            unknown: 0x3000,
            skill_id,
            source,
            instance: 0,
            target,
            kind: ActionKind::None,
        });
        goes_by(app, secs);
    }

    fn goes_by(app: &mut App, secs: f32) {
        let mut time = app.world_mut().resource_mut::<Time>();
        time.advance_by(Duration::from_secs_f32(secs));
        app.update();
    }

    /// Whom the pet was sent at since the last call.
    fn sent_at(app: &mut App) -> Vec<u32> {
        let mut orders = app.world_mut().resource_mut::<Messages<PetCommand>>();
        let targets = orders.drain().map(|order| match order {
            PetCommand::Attack {
                unique_id: PET,
                target_unique_id,
            } => target_unique_id,
            other => panic!("{other:?}"),
        });
        targets.collect()
    }

    /// Whether the player's blow at the bear sends the pet there, so it was after nobody.
    fn is_free(app: &mut App) -> bool {
        sent_at(app);
        uses(app, ME, BLOW, BEAR, 0.1);
        sent_at(app) == [BEAR]
    }

    /// Only an attack pet that is set to attack joins in, and only with an attack of its owner.
    #[test]
    fn a_pet_goes_for_whom_its_owner_strikes() {
        let joins = |kind, settings, source, skill| {
            let mut app = world(kind, settings);
            uses(&mut app, source, skill, TIGER, 0.1);
            sent_at(&mut app)
        };
        let (wolf, on) = (CosKind::GrowthPet, AttackPetSettings::OFFENSIVE);
        assert_eq!(joins(wolf, on, ME, BLOW), [TIGER]);
        assert!(joins(wolf, 0, ME, BLOW).is_empty());
        assert!(joins(CosKind::GrabPet, on, ME, BLOW).is_empty());
        assert!(joins(wolf, on, ME, CURE).is_empty());
        assert!(joins(wolf, on, BEAR, BLOW).is_empty());
    }

    /// The owner turns to the bear while the pet is still after the tiger. Dead, out of sight,
    /// not to be attacked or called back from, the tiger holds it no longer.
    #[test]
    fn a_pet_stays_at_its_target_until_that_is_over() {
        let after_the_tiger = || {
            let mut app = wolf();
            uses(&mut app, ME, BLOW, TIGER, 0.1);
            app
        };
        assert!(!is_free(&mut after_the_tiger()));

        let mut app = after_the_tiger();
        let tiger = body(&app, TIGER);
        app.world_mut()
            .entity_mut(tiger)
            .insert(EntityVitals { hp: 0, max_hp: 100 });
        app.update();
        assert!(is_free(&mut app));

        let mut app = after_the_tiger();
        let tiger = body(&app, TIGER);
        app.world_mut().despawn(tiger);
        app.update();
        assert!(is_free(&mut app));

        let mut app = after_the_tiger();
        app.world_mut().write_message(PetActionResponse {
            result: 2,
            action: PET_ACTION_ATTACK,
            error_code: Some(0x3009),
            unique_id: PET,
            item_gid: None,
        });
        app.update();
        assert!(is_free(&mut app));

        let mut app = after_the_tiger();
        app.world_mut().write_message(CosCommand::Follow(PET));
        app.update();
        assert!(is_free(&mut app));
    }

    /// A pet that came to stand strikes within three seconds or is after nobody any longer.
    #[test]
    fn a_pet_that_stands_and_does_nothing_gives_up() {
        for (strikes, gives_up) in [(false, true), (true, false)] {
            let mut app = wolf();
            uses(&mut app, ME, BLOW, TIGER, 0.1);
            let wolf = body(&app, PET);
            let mut movement = app.world_mut().get_mut::<RemoteMovement>(wolf).unwrap();
            movement.target = None;
            // The clock starts when the pet is seen to stand.
            app.update();
            goes_by(&mut app, 2.0);
            if strikes {
                uses(&mut app, PET, BLOW, TIGER, 0.5);
            }
            goes_by(&mut app, 2.0);
            assert_eq!(is_free(&mut app), gives_up);
        }
    }
}
