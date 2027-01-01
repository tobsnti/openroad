//! Whom the player struck last. Only the first blow at somebody that did nothing needs Alt: for
//! a while the player strikes that one again without, and each blow starts the time anew. Who
//! may be struck says [`Foes`], which asks for it [F OpenVSRO, e404152d5].

use bevy::prelude::*;

use packets::agent::guild::GuildUpdate;
use packets::agent::ingame::STATE_KIND_MURDER;
use packets::agent::prelude::{EntityStateUpdate, ObjectActionRequest, ObjectActionUpdate};

use super::action_slot::{drive_action_slot, ActionSlot};
use super::ActiveAttack;
use crate::net::out::NetOut;
use crate::plugins::foes::Foes;
use crate::plugins::net::entities::{NetworkEntities, NetworkId, RemoteEntity};
use crate::plugins::net::guild::{on_guild_update, GuildRoster};
use crate::plugins::player::Player;
use crate::plugins::skills::cast::AutoAttackResume;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// How long the player strikes somebody again without Alt [F OpenVSRO, e404152d5].
const REMEMBERED_SECS: f32 = 20.0;

/// The character that the player struck last. The player bears it, until it is over.
#[derive(Component)]
pub struct LastStruck {
    pub uid: u32,
    left: Timer,
}

impl LastStruck {
    pub fn new(uid: u32) -> Self {
        let left = Timer::from_seconds(REMEMBERED_SECS, TimerMode::Once);
        Self { uid, left }
    }
}

pub(super) fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        (
            // the blow that kills comes before the death
            (remember, forget).chain(),
            // the update takes the war out of the record
            stop_at_peace
                .before(on_guild_update)
                .before(drive_action_slot),
        )
            .run_if(in_state(SceneState::GameWorld)),
    );
}

/// 0xB070: the player strikes a character, or begins a skill that harms one. Who strikes a pet
/// has not struck its owner.
fn remember(
    mut begun: MessageReader<ObjectActionUpdate>,
    player: Query<(Entity, &NetworkId), With<Player>>,
    others: Query<&RemoteEntity>,
    entities: Res<NetworkEntities>,
    tables: Res<Tables>,
    mut commands: Commands,
) {
    let Ok((player, own)) = player.single() else {
        return;
    };
    for action in begun.read() {
        let ObjectActionUpdate::Success {
            skill_id,
            source,
            target,
            ..
        } = action
        else {
            continue;
        };
        let victim = entities.get(*target).and_then(|who| others.get(who).ok());
        let is_character = matches!(victim, Some(RemoteEntity::Player));
        let skill = tables.skill_data.get(&(*skill_id as i32));
        let harms = skill.is_some_and(|skill| skill.targets_enemy());
        if *source == own.0 && is_character && harms {
            commands.entity(player).insert(LastStruck::new(*target));
        }
    }
}

/// It is over after a while, and when that one dies or the mark of what it did is taken off it
/// (0x30BF) [F OpenVSRO, e404152d5].
fn forget(
    time: Res<Time>,
    mut states: MessageReader<EntityStateUpdate>,
    mut player: Query<(Entity, &mut LastStruck)>,
    mut commands: Commands,
) {
    let ends = |state: &&EntityStateUpdate| {
        state.is_death() || (state.kind == STATE_KIND_MURDER && state.value == 0)
    };
    let over = states.read().filter(ends).map(|state| state.unique_id);
    let over = over.collect::<Vec<_>>();
    for (player, mut last) in &mut player {
        if last.left.tick(time.delta()).is_finished() || over.contains(&last.uid) {
            commands.entity(player).remove::<LastStruck>();
        }
    }
}

/// 0x38F5: a war of the guild is over, and the player stops striking who was its enemy there,
/// or a pet of one. It would strike somebody that did nothing from now on
/// [F OpenVSRO, e404152d5].
fn stop_at_peace(
    mut updates: MessageReader<GuildUpdate>,
    roster: Res<GuildRoster>,
    foes: Foes,
    mut attack: ResMut<ActiveAttack>,
    mut waiting: ResMut<ActionSlot>,
    mut resume: ResMut<AutoAttackResume>,
    out: NetOut,
) {
    for update in updates.read() {
        let GuildUpdate::WarOver { war_id, .. } = update else {
            continue;
        };
        let Some(war) = roster.wars.get(war_id) else {
            continue;
        };
        let is_enemy = |who: &Entity| foes.is_of(*who, &war.enemy);
        if let Some(enemy) = attack.target.filter(is_enemy) {
            attack.target = None;
            waiting.forget_target(enemy);
            resume.0.take_if(|next| next.target == enemy);
            out.send(ObjectActionRequest::Cancel);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::state::app::StatesPlugin;

    use packets::agent::ingame::{LIFE_STATE_DEAD, STATE_KIND_LIFE};
    use packets::agent::pet::CosKind;
    use packets::agent::prelude::ActionKind;
    use packets::agent::spawn_reader::GuildTag;

    use super::super::AttackOrder;
    use super::*;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::queued;
    use crate::plugins::cos::CosEntity;
    use crate::plugins::foes::Strikes;
    use crate::plugins::hud::community::guild::test::record;
    use crate::plugins::net::entities::NetworkEntitiesPlugin;
    use crate::plugins::net::guild::war::War;
    use crate::plugins::siege_sides::tests::at_peace;
    use crate::plugins::skills::cast::PendingResume;
    use crate::plugins::textdata::ClientSkillData;

    const ME: u32 = 1;
    const STRANGER: u32 = 2;
    const BYSTANDER: u32 = 3;
    const WOLF: u32 = 4;
    const BLOW: u32 = 70;
    const CURE: u32 = 71;

    /// The player and two who did nothing. The first has a wolf, and a donkey with goods.
    struct Fight {
        app: App,
        stranger: Entity,
        wolf: Entity,
        donkey: Entity,
        bystander: Entity,
    }

    impl Fight {
        fn new() -> Self {
            let skill = |harms: &str| {
                let mut columns = vec![String::from("0"); 118];
                columns[29] = harms.into();
                columns[30] = harms.into();
                test_row(columns)
            };
            let mut app = App::new();
            at_peace(&mut app);
            app.add_plugins((StatesPlugin, NetworkEntitiesPlugin, plugin))
                .insert_state(SceneState::GameWorld)
                .add_message::<AttackOrder>()
                .add_message::<EntityStateUpdate>()
                .add_message::<GuildUpdate>()
                .add_message::<ObjectActionUpdate>()
                .init_resource::<ActionSlot>()
                .init_resource::<ActiveAttack>()
                .init_resource::<AutoAttackResume>()
                .init_resource::<ButtonInput<KeyCode>>()
                .init_resource::<Time>()
                .insert_resource(Tables {
                    skill_data: ClientSkillData::from_rows([
                        (BLOW as i32, skill("1")),
                        (CURE as i32, skill("0")),
                    ]),
                    ..default()
                })
                .add_systems(Update, on_guild_update);
            let world = app.world_mut();
            let (connection, _peer) = SilkroadConnection::loopback();
            world.spawn((connection, AgentConnection));
            world.spawn((Player, NetworkId(ME)));
            let mut other = |uid| world.spawn((RemoteEntity::Player, NetworkId(uid))).id();
            let (stranger, bystander) = (other(STRANGER), other(BYSTANDER));
            let mut pet = |uid, kind| {
                let owner_uid = Some(STRANGER);
                let pet = (CosEntity { kind, owner_uid }, NetworkId(uid));
                world.spawn(pet).id()
            };
            Self {
                stranger,
                wolf: pet(WOLF, CosKind::GrowthPet),
                donkey: pet(5, CosKind::Transport),
                bystander,
                app,
            }
        }

        /// `source` uses a skill at `target`.
        fn uses(&mut self, source: u32, skill_id: u32, target: u32) {
            let world = self.app.world_mut();
            world.write_message(ObjectActionUpdate::Success {
                unknown: 0x3000,
                skill_id,
                source,
                instance: 0,
                target,
                kind: ActionKind::None,
            });
        }

        fn goes_by(&mut self, secs: u64) {
            let mut time = self.app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_secs(secs));
            self.app.update();
        }

        /// Whom a click attacks: the stranger, its wolf, its donkey, and who stands by.
        fn clicks(&mut self) -> [bool; 4] {
            let world = self.app.world_mut();
            [self.stranger, self.wolf, self.donkey, self.bystander].map(|who| {
                let click = move |mut strikes: Strikes| strikes.strike(who);
                world.run_system_once(click).unwrap();
                let mut orders = world.resource_mut::<Messages<AttackOrder>>();
                let is_struck = orders.drain().any(|AttackOrder(struck)| struck == who);
                is_struck
            })
        }
    }

    #[test]
    fn only_the_first_blow_at_a_stranger_needs_alt_for_a_while() {
        let mut fight = Fight::new();
        assert_eq!(fight.clicks(), [false; 4]);
        fight.uses(ME, BLOW, STRANGER);
        fight.goes_by(0);
        assert_eq!(fight.clicks(), [true, true, false, false]);

        fight.goes_by(19);
        fight.uses(ME, BLOW, STRANGER);
        fight.goes_by(0);
        fight.goes_by(19);
        assert_eq!(fight.clicks(), [true, true, false, false]);
        fight.goes_by(1);
        assert_eq!(fight.clicks(), [false; 4]);

        let world = fight.app.world_mut();
        let mut keys = world.resource_mut::<ButtonInput<KeyCode>>();
        keys.press(KeyCode::AltLeft);
        assert_eq!(fight.clicks(), [true; 4]);
    }

    /// The blow that kills and the death come at once.
    #[test]
    fn it_is_over_when_that_one_dies_or_its_mark_is_taken_off() {
        let is_over = |unique_id, kind, value| {
            let mut fight = Fight::new();
            fight.uses(ME, BLOW, STRANGER);
            fight.app.world_mut().write_message(EntityStateUpdate {
                unique_id,
                kind,
                value,
                unk_u8_00: None,
            });
            fight.goes_by(0);
            !fight.clicks()[0]
        };
        assert!(is_over(STRANGER, STATE_KIND_LIFE, LIFE_STATE_DEAD));
        assert!(is_over(STRANGER, STATE_KIND_MURDER, 0));
        assert!(!is_over(STRANGER, STATE_KIND_MURDER, 1));
        assert!(!is_over(BYSTANDER, STATE_KIND_LIFE, LIFE_STATE_DEAD));
    }

    #[test]
    fn only_a_skill_of_the_player_that_harms_a_character_counts() {
        let counts = |source, skill, target| {
            let mut fight = Fight::new();
            fight.uses(source, skill, target);
            fight.goes_by(0);
            fight.clicks()[0]
        };
        assert!(counts(ME, BLOW, STRANGER));
        assert!(!counts(BYSTANDER, BLOW, STRANGER));
        assert!(!counts(ME, CURE, STRANGER));
        assert!(!counts(ME, BLOW, WOLF));
    }

    /// Of two wars the one with the wolves is over.
    #[test]
    fn at_peace_the_player_stops_striking_the_former_enemy() {
        let stops = |guild: &str, victim: fn(&Fight) -> Entity| {
            let mut fight = Fight::new();
            let (stranger, target) = (fight.stranger, victim(&fight));
            let world = fight.app.world_mut();
            world.entity_mut(stranger).insert(GuildTag {
                name: guild.into(),
                granted_nick: String::new(),
            });
            let mut roster = world.resource_mut::<GuildRoster>();
            roster.data = Some(record());
            for (war_id, enemy) in [(5, "Wolves"), (6, "Bears")] {
                let enemy = enemy.into();
                roster.wars.insert(war_id, War { enemy, ..default() });
            }
            world.resource_mut::<ActiveAttack>().target = Some(target);
            world.resource_mut::<AutoAttackResume>().0 = Some(PendingResume {
                target,
                at: None,
                expires_at: f64::MAX,
            });
            world.write_message(GuildUpdate::WarOver {
                war_id: 5,
                winner: 0,
            });
            fight.goes_by(0);
            let world = fight.app.world_mut();
            assert_eq!(world.resource::<GuildRoster>().wars.len(), 1);
            let attacks = world.resource::<ActiveAttack>().target.is_some();
            let resumes = world.resource::<AutoAttackResume>().0.is_some();
            (attacks, resumes, queued::<AgentConnection>(world))
        };
        let cancel = vec![(0x7074, vec![2])];
        assert_eq!(
            stops("Wolves", |fight| fight.stranger),
            (false, false, cancel.clone())
        );
        assert_eq!(stops("Wolves", |fight| fight.wolf), (false, false, cancel));
        assert_eq!(stops("Bears", |fight| fight.stranger), (true, true, vec![]));
    }
}
