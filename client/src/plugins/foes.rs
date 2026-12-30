//! Whom of the characters and their pets the player may attack: who wears another cape, or
//! the suit of the other side of the jobs, is of a guild that the player's is at war with, or
//! did something to others itself. With Alt held it is everybody else, too, and the player is
//! such a one then. That a foe is of its party or in a town, the server says.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use packets::agent::cape::Cape;
use packets::agent::job::Job;
use packets::agent::murder::Mark;
use packets::agent::pet::CosKind;
use packets::agent::spawn_reader::GuildTag;

use crate::plugins::capes::WornCape;
use crate::plugins::combat::Fallen;
use crate::plugins::cos::CosEntity;
use crate::plugins::murder::Marked;
use crate::plugins::net::entities::{NetworkEntities, RemoteEntity};
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::player::Player;
use crate::plugins::teams::Team;

/// The job whose suit a character wears. Who wears none has no such component. That of a
/// pet is what its owner wears (0x30CA).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WornSuit(pub Job);

/// What a character is to the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// The player itself, or one in the same cape or of the same side of the jobs.
    Friend,
    /// Nothing is between the two.
    Stranger,
    /// A foe by its cape, its job or its guild.
    Foe,
    /// Anybody may attack it for what it did.
    Outlaw(Mark),
}

type Worn = (Option<&'static WornCape>, Option<&'static WornSuit>);
type Kind = (Option<&'static RemoteEntity>, Option<&'static CosEntity>);

#[derive(SystemParam)]
pub struct Foes<'w, 's> {
    own: Query<'w, 's, Entity, With<Player>>,
    alive: Query<'w, 's, Kind, Without<Fallen>>,
    pets: Query<'w, 's, &'static CosEntity>,
    worn: Query<'w, 's, Worn>,
    teams: Query<'w, 's, &'static Team>,
    guilds: Query<'w, 's, &'static GuildTag>,
    marks: Query<'w, 's, &'static Marked>,
    entities: Res<'w, NetworkEntities>,
    roster: Res<'w, GuildRoster>,
    keys: Res<'w, ButtonInput<KeyCode>>,
}

impl Foes<'_, '_> {
    /// Whether the player attacks `who` by a click or a skill: a monster, a foe, or with Alt
    /// held a stranger. Nobody attacks a grab pet [F OpenVSRO, e404152d5].
    pub fn contains(&self, who: Entity) -> bool {
        let Ok((kind, pet)) = self.alive.get(who) else {
            return false;
        };
        if pet.is_some_and(|pet| pet.kind == CosKind::GrabPet) {
            return false;
        }
        match (kind, self.standing(who)) {
            (Some(RemoteEntity::Monster), _) => true,
            (_, Standing::Foe | Standing::Outlaw(_)) => true,
            (Some(RemoteEntity::Player), Standing::Stranger) => self.forced(),
            (_, Standing::Stranger) => pet.is_some() && self.forced(),
            (_, Standing::Friend) => false,
        }
    }

    /// Whether Alt is held, by which the player attacks who did nothing
    /// [F OpenVSRO, e404152d5].
    pub fn forced(&self) -> bool {
        self.keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight])
    }

    /// Whether the first click on `who`, which only selects it as a rule, attacks it too:
    /// with Ctrl held on a monster, with Alt on anybody else [F OpenVSRO, e404152d5].
    pub fn at_once(&self, who: Entity) -> bool {
        let monster = matches!(self.alive.get(who), Ok((Some(RemoteEntity::Monster), _)));
        let ctrl = [KeyCode::ControlLeft, KeyCode::ControlRight];
        if monster {
            self.keys.any_pressed(ctrl)
        } else {
            self.forced()
        }
    }

    /// What `who` is to the player. A pet counts as its owner, a dead one too.
    pub fn standing(&self, who: Entity) -> Standing {
        let pet = self.pets.get(who).ok();
        let owner = pet.and_then(|pet| self.entities.get(pet.owner_uid?));
        let who = owner.unwrap_or(who);
        let own = self.own.single().ok();
        if own == Some(who) {
            return Standing::Friend;
        }
        // in a fight of two teams nothing else counts [F OpenVSRO, e404152d5]
        if let Some(team) = own.and_then(|own| self.teams.get(own).ok()) {
            let is_mate = self.teams.get(who).is_ok_and(|other| other == team);
            return if is_mate {
                Standing::Friend
            } else {
                Standing::Foe
            };
        }
        let worn = own.and_then(|own| self.worn.get(own).ok());
        let (Some(worn), Ok(other)) = (worn, self.worn.get(who)) else {
            return Standing::Stranger;
        };
        let at_war = || {
            let guild = self.guilds.get(who);
            guild.is_ok_and(|guild| self.roster.is_enemy(&guild.name))
        };
        // two capes or two suits decide before the war of the guilds and what it did
        match (worn.0.zip(other.0), worn.1.zip(other.1)) {
            (_, Some((own, other))) if by_suit(own, other) => Standing::Foe,
            (Some((own, other)), _) if by_cape(own, other) => Standing::Foe,
            (None, None) if at_war() => Standing::Foe,
            (None, None) => {
                let mark = self.marks.get(who);
                mark.map_or(Standing::Stranger, |mark| Standing::Outlaw(mark.0))
            }
            _ => Standing::Friend,
        }
    }
}

/// Who wears another cape is a foe, and so is who wears a yellow one too
/// [F OpenVSRO, e404152d5].
fn by_cape(own: &WornCape, other: &WornCape) -> bool {
    own != other || own.0 == Cape::Yellow
}

/// A thief is a foe of the traders and of the hunters, and nobody else of anybody
/// [F OpenVSRO, e404152d5].
fn by_suit(own: &WornSuit, other: &WornSuit) -> bool {
    (own.0 == Job::Thief) != (other.0 == Job::Thief)
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::barena::ArenaSide;

    use super::*;
    use crate::plugins::net::entities::{NetworkEntitiesPlugin, NetworkId};
    use crate::plugins::net::guild::war::War;

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins(NetworkEntitiesPlugin)
            .init_resource::<GuildRoster>()
            .init_resource::<ButtonInput<KeyCode>>();
        app
    }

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
        let mut app = app();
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

    /// Whatever cape they wear. Who is in no team is a foe of both.
    #[test]
    fn in_a_fight_of_teams_the_foe_is_the_other_team() {
        let mut app = app();
        let world = app.world_mut();
        let [red, blue] = [Cape::Red, Cape::Blue].map(WornCape);
        let [ours, theirs] = [ArenaSide::A, ArenaSide::B].map(Team);
        world.spawn((Player, NetworkId(1), red, ours));
        let mate = world.spawn((NetworkId(2), blue, ours)).id();
        let foe = world.spawn((NetworkId(3), red, theirs)).id();
        let guest = world.spawn((NetworkId(4), red)).id();
        let foes = [mate, foe, guest].map(|who| is_foe(&mut app, who));
        assert_eq!(foes, [false, true, true]);
    }

    /// The guild of the player is at war with the wolves. A cape that both wear goes before.
    #[test]
    fn a_member_of_an_enemy_guild_is_a_foe() {
        let mut app = app();
        let wolves = War {
            enemy: "Wolves".into(),
            ..default()
        };
        let mut roster = app.world_mut().resource_mut::<GuildRoster>();
        roster.wars.insert(1, wolves);
        let world = app.world_mut();
        let own = world.spawn((Player, NetworkId(1))).id();
        let mut other = |uid, guild: &str| {
            let tag = GuildTag {
                name: guild.into(),
                granted_nick: String::new(),
            };
            world.spawn((NetworkId(uid), tag)).id()
        };
        let (wolf, bear) = (other(2, "Wolves"), other(3, "Bears"));
        assert!(is_foe(&mut app, wolf));
        assert!(!is_foe(&mut app, bear));
        for who in [own, wolf] {
            app.world_mut().entity_mut(who).insert(WornCape(Cape::Red));
        }
        assert!(!is_foe(&mut app, wolf));
    }

    /// With Alt held the player attacks who did nothing, too, and its pets, but neither its
    /// own pet nor who wears its cape.
    #[test]
    fn who_did_something_is_an_outlaw_and_alt_strikes_the_others() {
        let mut app = app();
        let world = app.world_mut();
        let own = world.spawn((Player, NetworkId(1))).id();
        let other = |uid| (RemoteEntity::Player, NetworkId(uid));
        let outlaw = world.spawn((other(2), Marked(Mark::Assaulter))).id();
        let stranger = world.spawn(other(3)).id();
        let mut pet = |owner| {
            let owner_uid = Some(owner);
            let kind = CosKind::GrowthPet;
            world.spawn(CosEntity { kind, owner_uid }).id()
        };
        let [mine, theirs] = [1, 3].map(&mut pet);
        let shopkeeper = world.spawn(RemoteEntity::Npc).id();
        let all = [outlaw, stranger, mine, theirs, shopkeeper];
        let foes = |app: &mut App| all.map(|who| is_foe(app, who));

        assert_eq!(foes(&mut app), [true, false, false, false, false]);
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.press(KeyCode::AltLeft);
        assert_eq!(foes(&mut app), [true, true, false, true, false]);
        for who in [own, outlaw, stranger] {
            app.world_mut().entity_mut(who).insert(WornCape(Cape::Red));
        }
        assert_eq!(foes(&mut app), [false; 5]);
    }
}
