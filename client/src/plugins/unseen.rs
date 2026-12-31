//! Whom the player does not see: who is hidden from it, a trap too, and whom it does not want to
//! see. Those are by an option the grab pets of the others, and in the war for a fortress the
//! friends or the foes, by a key each. They go on as they did, but nothing of them is drawn, and
//! the pointer goes through them [F OpenVSRO, e404152d5].

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use packets::agent::pet::CosKind;

use crate::core::keys::{KeyAction, KeyActionPressed, KeyAppExt};
use crate::plugins::cos::{CosEntity, RiderOf};
use crate::plugins::map::view_range::SightCulled;
use crate::plugins::net::entities::{BodyState, NetworkEntities};
use crate::plugins::net::guild::GuildNumber;
use crate::plugins::options_game::toggle_on;
use crate::plugins::player::Player;
use crate::plugins::settings::keymap::{KEY_HIDE_ENEMIES, KEY_HIDE_FRIENDS};
use crate::plugins::settings::options::GameOptions;
use crate::plugins::siege_sides::{Side, SiegeSides};
use crate::plugins::skills::ground::SkillObject;
use crate::plugins::stealth::{Look, Stealth};
use crate::scenes::SceneState;

/// The option that hides the grab pets, `HideAbilityPetsCheckbox`.
const HIDE_GRAB_PETS: u16 = 2018;

/// On a body of which nothing is drawn.
#[derive(Component)]
pub struct Unseen;

/// Which sides the player hides. Each time in the world begins with everybody there.
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq)]
struct HiddenSides {
    friends: bool,
    foes: bool,
}

/// What [`hide_unwanted`] goes by and the options do not say.
pub struct UnseenPlugin;

impl Plugin for UnseenPlugin {
    fn build(&self, app: &mut App) {
        for option in [KEY_HIDE_FRIENDS, KEY_HIDE_ENEMIES] {
            app.add_key_action(KeyAction { option });
        }
        app.init_resource::<HiddenSides>()
            .add_systems(OnExit(SceneState::GameWorld), |mut commands: Commands| {
                commands.insert_resource(HiddenSides::default());
            })
            .add_systems(Update, turn_sides.before(hide_unwanted));
    }
}

/// Each key turns its side off, and on again.
fn turn_sides(mut presses: MessageReader<KeyActionPressed>, mut hidden: ResMut<HiddenSides>) {
    for press in presses.read() {
        match press.option {
            KEY_HIDE_FRIENDS => hidden.friends = !hidden.friends,
            KEY_HIDE_ENEMIES => hidden.foes = !hidden.foes,
            _ => {}
        }
    }
}

/// What tells whom the player does not see.
#[derive(SystemParam)]
pub struct Unwanted<'w, 's> {
    stealth: Stealth<'w, 's>,
    options: Res<'w, GameOptions>,
    hidden: Res<'w, HiddenSides>,
    sides: SiegeSides<'w, 's>,
    entities: Res<'w, NetworkEntities>,
    own: Query<'w, 's, (), With<Player>>,
    riders: Query<'w, 's, (Entity, &'static RiderOf)>,
}

impl Unwanted<'_, '_> {
    /// An animal goes by its owner and a mount by who sits on it. While he is out of sight it
    /// stays: nobody knows then whose it is. An animal whose owner is hidden is not
    /// [F OpenVSRO, e404152d5].
    fn contains(&self, body: Entity, pet: Option<&CosEntity>) -> bool {
        let whose = match pet {
            None => Some(body),
            Some(pet) if pet.kind == CosKind::Vehicle => {
                let mut riders = self.riders.iter();
                riders.find(|(_, ride)| ride.0 == body).map(|(who, _)| who)
            }
            Some(pet) => pet.owner_uid.and_then(|uid| self.entities.get(uid)),
        };
        let Some(whose) = whose.filter(|whose| !self.own.contains(*whose)) else {
            return false;
        };
        let is = |kind| pet.is_some_and(|pet| pet.kind == kind);
        let hides_with_him = pet.is_none() || is(CosKind::Vehicle);
        (hides_with_him && self.stealth.look(whose) == Look::Nothing)
            || (is(CosKind::GrabPet) && toggle_on(&self.options, HIDE_GRAB_PETS))
            || self.is_of_a_hidden_side(whose)
    }

    fn is_of_a_hidden_side(&self, who: Entity) -> bool {
        if *self.hidden == HiddenSides::default() {
            return false;
        }
        match self.sides.of(who) {
            Some(Side::Friend) => self.hidden.friends,
            Some(Side::Rival | Side::Enemy) => self.hidden.foes,
            None => false,
        }
    }
}

/// Who can be hidden, or is, and what lies on the ground.
type Hideable = Or<(
    With<CosEntity>,
    With<GuildNumber>,
    With<BodyState>,
    With<SkillObject>,
    With<Unseen>,
)>;

type Hidden = (Has<Unseen>, Has<SightCulled>);

/// Everybody is there or not by one word, whatever hides him.
pub fn hide_unwanted(
    unwanted: Unwanted,
    mut bodies: Query<(Entity, Option<&CosEntity>, &mut Visibility, Hidden), Hideable>,
    mut commands: Commands,
) {
    for (body, pet, mut visibility, (is_unseen, is_far)) in &mut bodies {
        let hide = unwanted.contains(body, pet);
        if hide == is_unseen {
            continue;
        }
        if hide {
            *visibility = Visibility::Hidden;
            commands.entity(body).insert(Unseen);
        } else {
            if !is_far {
                *visibility = Visibility::Inherited;
            }
            commands.entity(body).remove::<Unseen>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::config::tests::example_config;
    use crate::plugins::gm::GmState;
    use crate::plugins::map::view_range::cull_distant_characters;
    use crate::plugins::net::entities::{NetworkEntitiesPlugin, NetworkId, RemoteEntity};
    use crate::plugins::net::party::PartyRoster;
    use crate::plugins::net::siege::FortressWar;
    use crate::plugins::siege_sides::tests::{at_peace, go_to_war, ALLY, OWN};
    use bevy::camera::RenderTarget;
    use bevy::window::WindowRef;
    use packets::agent::prelude::{BODY_STATE_GM_INVISIBLE, BODY_STATE_NONE};

    fn app() -> App {
        let mut app = App::new();
        at_peace(&mut app);
        app.add_plugins((NetworkEntitiesPlugin, UnseenPlugin))
            .init_resource::<GameOptions>()
            .init_resource::<GmState>()
            .init_resource::<PartyRoster>()
            .add_systems(Update, hide_unwanted);
        app
    }

    fn pet(app: &mut App, kind: CosKind, owner: u32) -> Entity {
        let owner_uid = Some(owner);
        let body = (CosEntity { kind, owner_uid }, Visibility::default());
        app.world_mut().spawn(body).id()
    }

    /// Who of them is hidden, after a frame.
    fn hidden<const N: usize>(app: &mut App, bodies: [Entity; N]) -> [bool; N] {
        app.update();
        bodies.map(|body| {
            let is_unseen = app.world().get::<Unseen>(body).is_some();
            let expected = [Visibility::Inherited, Visibility::Hidden][usize::from(is_unseen)];
            assert_eq!(*app.world().get::<Visibility>(body).unwrap(), expected);
            is_unseen
        })
    }

    #[test]
    fn the_option_hides_the_grab_pets_of_the_others() {
        let mut app = app();
        app.world_mut().spawn((Player, NetworkId(1)));
        app.world_mut().spawn(NetworkId(2));
        let pets = [
            pet(&mut app, CosKind::GrabPet, 2),
            pet(&mut app, CosKind::GrabPet, 1),
            pet(&mut app, CosKind::GrowthPet, 2),
            pet(&mut app, CosKind::GrabPet, 3),
        ];
        for hides in [false, true, false] {
            let mut options = app.world_mut().resource_mut::<GameOptions>();
            options.gameplay.toggles.insert(HIDE_GRAB_PETS, hides);
            assert_eq!(hidden(&mut app, pets), [hides, false, false, false]);
        }
    }

    /// The guild of the player storms the fortress of guild 3. An animal goes with its owner,
    /// a horse with who sits on it, and who has no guild has no side.
    #[test]
    fn a_key_hides_the_friends_in_the_war_for_a_fortress_and_another_the_foes() {
        let mut app = app();
        let world = app.world_mut();
        go_to_war(world, &[3]);
        world.spawn((
            Player,
            NetworkId(1),
            GuildNumber(OWN),
            Visibility::default(),
        ));
        let mut other = |uid, guild| {
            let who = (NetworkId(uid), GuildNumber(guild), Visibility::default());
            world.spawn(who).id()
        };
        let (friend, foe) = (other(2, ALLY), other(3, 3));
        world.spawn(NetworkId(4));
        let [ridden, riderless] = [(); 2].map(|()| pet(&mut app, CosKind::Vehicle, 3));
        app.world_mut().entity_mut(foe).insert(RiderOf(ridden));
        let bodies = [
            friend,
            pet(&mut app, CosKind::GrowthPet, 2),
            foe,
            ridden,
            pet(&mut app, CosKind::GrowthPet, 1),
            pet(&mut app, CosKind::GrowthPet, 4),
            riderless,
        ];
        for (key, [friends, foes]) in [
            (None, [false, false]),
            (Some(KEY_HIDE_FRIENDS), [true, false]),
            (Some(KEY_HIDE_ENEMIES), [true, true]),
            (Some(KEY_HIDE_FRIENDS), [false, true]),
        ] {
            let presses = key.map(|option| KeyActionPressed { option });
            app.world_mut().write_message_batch(presses);
            let expected = [friends, friends, foes, foes, false, false, false];
            assert_eq!(hidden(&mut app, bodies), expected);
        }
        app.world_mut().resource_mut::<FortressWar>().on = false;
        assert_eq!(hidden(&mut app, bodies), [false; 7]);
    }

    /// One whom the player cannot see is hidden, and the horse under him, but not his other
    /// animals.
    #[test]
    fn who_is_invisible_takes_his_horse_along() {
        let mut app = app();
        let horse = pet(&mut app, CosKind::Vehicle, 2);
        let invisible = (NetworkId(2), RiderOf(horse), Visibility::default());
        let bodies = [
            app.world_mut().spawn(invisible).id(),
            horse,
            pet(&mut app, CosKind::GrowthPet, 2),
        ];
        for (state, expected) in [
            (BODY_STATE_GM_INVISIBLE, [true, true, false]),
            (BODY_STATE_NONE, [false; 3]),
        ] {
            let body = (BodyState(state), GlobalTransform::default());
            app.world_mut().entity_mut(bodies[0]).insert(body);
            assert_eq!(hidden(&mut app, bodies), expected);
        }
    }

    /// Who comes back into the sight range is drawn at once, and at no time who is invisible.
    #[test]
    fn the_sight_range_shows_only_whom_nothing_else_hides() {
        let mut config = example_config();
        config.graphics.view.character_distance = 1000.0;
        let mut app = app();
        app.insert_resource(config)
            .add_systems(Update, cull_distant_characters.before(hide_unwanted));
        let window = RenderTarget::Window(WindowRef::Primary);
        let camera = (Camera3d::default(), window, GlobalTransform::default());
        app.world_mut().spawn(camera);
        let bodies = [(); 2].map(|()| {
            let body = (RemoteEntity::Player, Visibility::default());
            app.world_mut().spawn(body).id()
        });
        let (none, invisible) = (BODY_STATE_NONE, BODY_STATE_GM_INVISIBLE);
        for (distance, states, drawn) in [
            (2000.0, [none, invisible], [false, false]),
            (2000.0, [none, invisible], [false, false]),
            (500.0, [none, invisible], [true, false]),
            (2000.0, [invisible, none], [false, false]),
            (500.0, [invisible, none], [false, true]),
        ] {
            for (who, state) in bodies.into_iter().zip(states) {
                let at = GlobalTransform::from_xyz(0.0, 0.0, distance);
                app.world_mut()
                    .entity_mut(who)
                    .insert((BodyState(state), at));
            }
            app.update();
            let is_drawn = |who| app.world().get::<Visibility>(who) == Some(&Visibility::Inherited);
            assert_eq!(bodies.map(is_drawn), drawn, "at {distance}, {states:?}");
        }
    }
}
