//! Whom of the characters and their pets the player may attack: who wears another cape, or
//! the suit of the other side of the jobs, is of a guild that the player's is at war with, or
//! did something to others itself. In the war for a fortress it is the other side. With Alt held
//! it is everybody else, too, and the player is such a one then; whom it struck last it strikes
//! without Alt for a while ([`LastStruck`]). Nobody attacks who is of its party. That a foe is
//! in a town, the server says. The colour of a name goes by the same.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use packets::agent::cape::Cape;
use packets::agent::job::Job;
use packets::agent::murder::Mark;
use packets::agent::pet::CosKind;
use packets::agent::spawn_reader::GuildTag;

use crate::plugins::capes::WornCape;
use crate::plugins::combat::struck::LastStruck;
use crate::plugins::combat::{AttackOrder, Fallen};
use crate::plugins::cos::CosEntity;
use crate::plugins::error_text::Shown;
use crate::plugins::murder::Marked;
use crate::plugins::net::entities::{DisplayName, NetworkEntities, RemoteEntity};
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::net::news::{News, NewsTeller, Row};
use crate::plugins::net::party::PartyRoster;
use crate::plugins::player::Player;
use crate::plugins::siege_sides::{Side, SiegeSides};
use crate::plugins::teams::Team;

/// What the original says to a blow at who may not be struck [F OpenVSRO, e404152d5].
const CAPTIVE: Row = Row(
    Shown::Line,
    "UIIT_MSG_QUEST_ERR_CAPTUREMONSTER_ATTACK",
    "Cannot attack captured monster.",
);
const COMRADE: Row = Row(
    Shown::Both,
    "UIIT_MSG_SKILL_USE_FAIL_CANT_ATTACK_PARTY_MEMBER",
    "Cannot attack the member of the same party.",
);
const PET_OF_COMRADE: Row = Row(
    Shown::Both,
    "UIIT_MSG_SKILL_USE_FAIL_CANT_ATTACK_PARTYMEMBERS_COS",
    "Cannot attack your party member's transport/pet.",
);

/// How the name of a game master begins [F OpenVSRO, e404152d5].
const GAME_MASTER: &str = "[GM]";

/// The job whose suit a character wears. Who wears none has no such component. That of a
/// pet is what its owner wears (0x30CA).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WornSuit(pub Job);

/// What the colour of a player's name tells the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shade {
    /// Its name begins with [`GAME_MASTER`].
    GameMaster,
    /// It is of the party of the player, as is the player itself.
    Comrade,
    /// It attacks the fortress that the player's guild attacks, but is of no union with it.
    Rival,
    /// The player strikes it without Alt, or it is a murderer.
    Foe,
    /// It struck somebody that did nothing.
    Assaulter,
    Plain,
}

/// What is between the player and another one [F OpenVSRO, e404152d5].
struct Ties {
    /// They wear the suits of a thief and of a trader or a hunter, or fight for two teams. That
    /// goes before all else.
    by_suit: bool,
    /// Its side in the war for a fortress.
    side: Option<Side>,
    /// Whether the capes, the suits or the guilds make them foes. In the same cape or on the
    /// same side of the jobs they are friends.
    at_odds: Option<bool>,
    /// What it did to somebody that did nothing. Among such friends that does not count, nor
    /// in the player's guild while it is at war.
    deed: Option<Mark>,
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
    names: Query<'w, 's, &'static DisplayName>,
    struck: Query<'w, 's, &'static LastStruck, With<Player>>,
    entities: Res<'w, NetworkEntities>,
    roster: Res<'w, GuildRoster>,
    party: Res<'w, PartyRoster>,
    sides: SiegeSides<'w, 's>,
    keys: Res<'w, ButtonInput<KeyCode>>,
}

impl Foes<'_, '_> {
    /// Whether the player attacks `who` by a click or a skill: a monster, a foe, or with Alt
    /// held a stranger, but nobody of its party [F OpenVSRO, e404152d5].
    pub fn contains(&self, who: Entity) -> bool {
        self.may_be_struck(who) && !self.is_comrade(who)
    }

    /// What the player reads instead of striking `who`, which [`Self::contains`] leaves out. To
    /// a click at a player there is nothing to read [F OpenVSRO, e404152d5].
    pub fn refusal(&self, who: Entity, by_skill: bool) -> Option<Row> {
        let kind = self.pets.get(who).ok().map(|pet| pet.kind);
        let is_comrade = self.is_comrade(who);
        match kind {
            Some(CosKind::Captured) if !by_skill => {
                let is_own = self.own.contains(self.answers_for(who));
                (!is_own).then_some(CAPTIVE)
            }
            Some(CosKind::Follower | CosKind::Assaulter) if !by_skill => None,
            Some(_) => (is_comrade && self.forced()).then_some(PET_OF_COMRADE),
            None => (by_skill && is_comrade && self.may_be_struck(who)).then_some(COMRADE),
        }
    }

    /// Whether the player might attack `who` if it were of no party. Of the animals only those
    /// that fight or carry are struck, and a horse with who rides it [F OpenVSRO, e404152d5].
    fn may_be_struck(&self, who: Entity) -> bool {
        let Ok((kind, pet)) = self.alive.get(who) else {
            return false;
        };
        let struck = [CosKind::Transport, CosKind::GrowthPet, CosKind::Fellow];
        if pet.is_some_and(|pet| !struck.contains(&pet.kind)) {
            return false;
        }
        if matches!(kind, Some(RemoteEntity::Monster)) {
            return true;
        }
        // The animal with the goods of the one struck last is not free with it.
        let carries = pet.is_some_and(|pet| pet.kind == CosKind::Transport);
        if !carries && self.was_struck(self.answers_for(who)) {
            return true;
        }
        let is_character = pet.is_some() || matches!(kind, Some(RemoteEntity::Player));
        let is_foe = self.is_foe(who);
        is_foe.unwrap_or_else(|| is_character && self.forced())
    }

    /// Whether the player struck `who` last and may do that again without Alt. In a fight of
    /// two teams that does not count [F OpenVSRO, e404152d5].
    fn was_struck(&self, who: Entity) -> bool {
        let last = self.struck.single().ok();
        let last = last.and_then(|last| self.entities.get(last.uid));
        last == Some(who) && self.is_mate(who).is_none()
    }

    /// Whether `who` is of this guild, or a pet of one who is.
    pub fn is_of(&self, who: Entity, guild: &str) -> bool {
        let tag = self.guilds.get(self.answers_for(who));
        tag.is_ok_and(|tag| tag.name == guild)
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

    /// Whom `who` counts as: a pet as its owner, a dead one too.
    fn answers_for(&self, who: Entity) -> Entity {
        let pet = self.pets.get(who).ok();
        let owner = pet.and_then(|pet| self.entities.get(pet.owner_uid?));
        owner.unwrap_or(who)
    }

    /// Whether `who` is another one of the player's party, and not in the other team.
    fn is_comrade(&self, who: Entity) -> bool {
        let who = self.answers_for(who);
        let name = self.names.get(who);
        let is_other = !self.own.contains(who) && self.is_mate(who) != Some(false);
        is_other && name.is_ok_and(|name| self.party.has(&name.0))
    }

    /// Whether `who` fights for the team of the player, if that has one.
    fn is_mate(&self, who: Entity) -> Option<bool> {
        let team = self.teams.get(self.own.single().ok()?).ok()?;
        Some(self.teams.get(who).is_ok_and(|other| other == team))
    }

    /// Whether `who` is a foe of the player's, or `None` where nothing is between the two.
    fn is_foe(&self, who: Entity) -> Option<bool> {
        let who = self.answers_for(who);
        if self.own.contains(who) {
            return Some(false);
        }
        let ties = self.ties(who);
        if ties.by_suit || ties.deed.is_some() {
            return Some(true);
        }
        let by_side = ties.side.map(|side| side != Side::Friend);
        by_side.or(ties.at_odds)
    }

    /// What the colour of the name of the player `who` tells: its side in the war for a
    /// fortress, or else a foe, then what it did, and then the party [F OpenVSRO, e404152d5].
    pub fn shade(&self, who: Entity) -> Shade {
        let name = self.names.get(who).map_or("", |name| name.0.as_str());
        let is_comrade = self.party.has(name);
        let ties = self.ties(who);
        let is_foe = ties.by_suit || (ties.at_odds == Some(true) && !is_comrade);
        match (ties.side, ties.deed) {
            _ if name.starts_with(GAME_MASTER) => Shade::GameMaster,
            (Some(Side::Enemy), _) if !is_comrade => Shade::Foe,
            (Some(Side::Rival), _) if !is_comrade => Shade::Rival,
            (None, _) if is_foe => Shade::Foe,
            (None, Some(Mark::Murderer)) => Shade::Foe,
            (None, Some(_)) => Shade::Assaulter,
            _ if is_comrade => Shade::Comrade,
            _ => Shade::Plain,
        }
    }

    fn ties(&self, who: Entity) -> Ties {
        // in a fight of two teams nothing else counts [F OpenVSRO, e404152d5]
        if let Some(is_mate) = self.is_mate(who) {
            return Ties {
                by_suit: !is_mate,
                side: None,
                at_odds: Some(!is_mate),
                deed: None,
            };
        }
        let own = self.own.single().ok().filter(|own| *own != who);
        let own = own.and_then(|own| self.worn.get(own).ok());
        let (own_cape, own_suit) = own.unwrap_or_default();
        let (cape, suit) = self.worn.get(who).unwrap_or_default();
        let capes = own_cape.zip(cape).map(|(own, other)| by_cape(own, other));
        let suits = own_suit.zip(suit).map(|(own, other)| by_suit(own, other));
        let worn = capes.or(suits);

        let guild = self.guilds.get(who);
        let guild = guild.map_or("", |guild| guild.name.as_str());
        let own_at_war = !self.roster.wars.is_empty() && self.roster.is_own(guild);
        let counts = worn != Some(false) && !own_at_war;
        let mark = self.marks.get(who).ok();
        Ties {
            by_suit: suits == Some(true),
            side: self.sides.of(who),
            at_odds: worn.or(self.roster.is_enemy(guild).then_some(true)),
            deed: mark.filter(|_| counts).map(|mark| mark.0),
        }
    }
}

/// The player's order to strike somebody, by a click or from the action window, and what it
/// reads where it may not.
#[derive(SystemParam)]
pub struct Strikes<'w, 's> {
    pub foes: Foes<'w, 's>,
    orders: MessageWriter<'w, AttackOrder>,
    news: NewsTeller<'w>,
}

impl Strikes<'_, '_> {
    pub fn strike(&mut self, who: Entity) {
        if self.foes.contains(who) {
            self.orders.write(AttackOrder(who));
        } else if let Some(row) = self.foes.refusal(who, false) {
            self.news.tell(News(row, Vec::new()));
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
    use crate::plugins::hud::community::guild::test::record;
    use crate::plugins::net::entities::{NetworkEntitiesPlugin, NetworkId};
    use crate::plugins::net::guild::war::War;
    use crate::plugins::net::guild::GuildNumber;
    use crate::plugins::net::party::tests::core;
    use crate::plugins::siege_sides::tests::{at_peace, go_to_war, ALLY, OWN};

    fn app() -> App {
        let mut app = App::new();
        at_peace(&mut app);
        app.add_plugins(NetworkEntitiesPlugin)
            .init_resource::<ButtonInput<KeyCode>>();
        app
    }

    fn is_foe(app: &mut App, who: Entity) -> bool {
        let world = app.world_mut();
        world
            .run_system_once(move |foes: Foes| foes.contains(who))
            .unwrap()
    }

    fn shade(app: &mut App, who: Entity) -> Shade {
        let ask = move |foes: Foes| foes.shade(who);
        app.world_mut().run_system_once(ask).unwrap()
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

    /// Whatever cape they wear, and in the party of the player too, and whomever it struck
    /// before. Who is in no team is a foe of both.
    #[test]
    fn in_a_fight_of_teams_the_foe_is_the_other_team() {
        let mut app = app();
        let world = app.world_mut();
        let [red, blue] = [Cape::Red, Cape::Blue].map(WornCape);
        let [ours, theirs] = [ArenaSide::A, ArenaSide::B].map(Team);
        world.spawn((Player, NetworkId(1), red, ours, LastStruck::new(2)));
        let mate = world.spawn((NetworkId(2), blue, ours)).id();
        let name = DisplayName("Ann".into());
        let foe = world.spawn((NetworkId(3), red, theirs, name)).id();
        let guest = world.spawn((NetworkId(4), red)).id();
        world.resource_mut::<PartyRoster>().members = vec![core(3, "Ann", 25_000)];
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

    /// The guild of the player storms the fortress of guild 3. Neither a cape nor Alt turns the
    /// sides, but who is a murderer is an outlaw on its own side, too. Its name does not tell.
    #[test]
    fn in_the_war_for_a_fortress_the_side_says_who_is_a_foe() {
        let mut app = app();
        let world = app.world_mut();
        go_to_war(world, &[3]);
        let red = WornCape(Cape::Red);
        world.spawn((Player, NetworkId(1), GuildNumber(OWN), red.clone()));
        let mut other = |uid, guild| {
            let who = (RemoteEntity::Player, NetworkId(uid), GuildNumber(guild));
            world.spawn(who).id()
        };
        let players = [(2, ALLY), (3, 3), (4, 4), (5, ALLY)].map(|(uid, guild)| other(uid, guild));
        let [ally, defender, attacker, murderer] = players;
        let yellow = WornCape(Cape::Yellow);
        for (who, cape) in [(ally, yellow), (defender, red.clone()), (attacker, red)] {
            world.entity_mut(who).insert(cape);
        }
        world.entity_mut(murderer).insert(Marked(Mark::Murderer));
        let owner_uid = Some(3);
        let kind = CosKind::GrowthPet;
        let wolf = world.spawn(CosEntity { kind, owner_uid }).id();
        let all = [ally, defender, attacker, murderer, wolf];
        for alt in [false, true] {
            if alt {
                let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
                keys.press(KeyCode::AltLeft);
            }
            let foes = all.map(|who| is_foe(&mut app, who));
            assert_eq!(foes, [false, true, true, true, true]);
        }
        let shades = players.map(|who| shade(&mut app, who));
        let expected = [Shade::Plain, Shade::Foe, Shade::Rival, Shade::Plain];
        assert_eq!(shades, expected);
    }

    /// The player is a trader and of a guild that is at war with the wolves, and Ben, Eli and
    /// Flo are of its party [F OpenVSRO, e404152d5].
    #[test]
    fn a_name_tells_a_foe_before_a_deed_and_a_deed_before_the_party() {
        let mut app = app();
        let wolves = War {
            enemy: "Wolves".into(),
            ..default()
        };
        let mut roster = app.world_mut().resource_mut::<GuildRoster>();
        roster.data = Some(record());
        roster.wars.insert(1, wolves);
        let party = ["Ann", "Ben", "Eli", "Flo"].map(|name| core(1, name, 25_000));
        let world = app.world_mut();
        world.resource_mut::<PartyRoster>().members = party.into();

        let named = |name: &str| DisplayName(name.into());
        let of = |guild: &str| GuildTag {
            name: guild.into(),
            granted_nick: String::new(),
        };
        let [assaulter, murderer] = [Mark::Assaulter, Mark::Murderer].map(Marked);
        let [thief, hunter] = [Job::Thief, Job::Hunter].map(WornSuit);
        let own = (Player, named("Ann"), WornSuit(Job::Trader));
        let expected = [
            (world.spawn(own).id(), Shade::Comrade),
            (world.spawn((named("Ben"), thief)).id(), Shade::Foe),
            (
                world.spawn((named("Cid"), hunter, assaulter)).id(),
                Shade::Plain,
            ),
            (
                world.spawn((named("Dan"), of("Wolves"), assaulter)).id(),
                Shade::Foe,
            ),
            (
                world.spawn((named("Eli"), of("Wolves"), assaulter)).id(),
                Shade::Assaulter,
            ),
            (
                world.spawn((named("Flo"), of("Wolves"))).id(),
                Shade::Comrade,
            ),
            (
                world.spawn((named("Gil"), of("Roadmen"), murderer)).id(),
                Shade::Plain,
            ),
            (world.spawn((named("Hal"), murderer)).id(), Shade::Foe),
            (
                world.spawn((named("[GM]Ida"), thief)).id(),
                Shade::GameMaster,
            ),
        ];
        for (who, told) in expected {
            let name = app
                .world()
                .get::<DisplayName>(who)
                .expect("a name")
                .0
                .clone();
            assert_eq!(shade(&mut app, who), told, "{name}");
        }
    }

    /// Nobody strikes who is of its party, whatever cape or suit he wears, nor his animal, nor
    /// a companion of a quest. What the player reads for it, a click and a skill tell apart.
    #[test]
    fn nobody_strikes_who_is_of_its_party() {
        let mut app = app();
        let world = app.world_mut();
        let (blue, red) = (WornCape(Cape::Blue), WornCape(Cape::Red));
        world.spawn((Player, NetworkId(1), DisplayName("Ann".into()), blue));
        let mut other = |uid, name: &str| {
            let who = (
                RemoteEntity::Player,
                NetworkId(uid),
                DisplayName(name.into()),
            );
            world.spawn((who, red.clone())).id()
        };
        let (comrade, foe) = (other(2, "Ben"), other(3, "Cid"));
        let mut pet = |kind, owner| {
            let owner_uid = Some(owner);
            world.spawn(CosEntity { kind, owner_uid }).id()
        };
        let wolf = pet(CosKind::GrowthPet, 2);
        let captives = [1, 2, 3].map(|owner| pet(CosKind::Captured, owner));
        let follower = pet(CosKind::Follower, 2);
        let members = vec![core(1, "Ann", 25_000), core(2, "Ben", 25_000)];
        world.resource_mut::<PartyRoster>().members = members;

        let mut asked = |who: Entity, alt: bool| {
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.reset_all();
            if alt {
                keys.press(KeyCode::AltLeft);
            }
            let ask = move |foes: Foes| {
                let read = [false, true].map(|by_skill| foes.refusal(who, by_skill));
                (foes.contains(who), read)
            };
            app.world_mut().run_system_once(ask).unwrap()
        };
        assert_eq!(asked(foe, false), (true, [None, None]));
        assert_eq!(asked(comrade, false), (false, [None, Some(COMRADE)]));
        assert_eq!(asked(wolf, false), (false, [None, None]));
        assert_eq!(asked(wolf, true), (false, [Some(PET_OF_COMRADE); 2]));
        assert_eq!(asked(follower, true), (false, [None, Some(PET_OF_COMRADE)]));
        let read = captives.map(|captive| asked(captive, false));
        let [own, others @ ..] = read;
        assert_eq!(own, (false, [None, None]));
        assert_eq!(others, [(false, [Some(CAPTIVE), None]); 2]);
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
