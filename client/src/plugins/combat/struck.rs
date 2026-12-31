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
            (forget, remember).chain(),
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
