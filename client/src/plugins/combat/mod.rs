//! Auto-attack combat: click-again-to-attack → 0x7074 → server-driven swings.
//!
//! Idea: vSRO combat is server-driven. One 0x7074 Attack request makes the
//! server path the character into range (through the normal 0xB021 movement
//! reconciliation) and repeat basic-attack swings until a Cancel or the target
//! dies — the client never schedules swings itself. Its job is presentation:
//! each 0xB070 [`ObjectActionUpdate`] names the acting entity (one-shot attack
//! animation via [`SkillSwing`]) and the damaged targets (floating hitcount
//! numbers via [`DamagePopup`] plus an optimistic HP decrement); 0x3057
//! remains the authoritative HP source and later overwrites the same values.

use bevy::prelude::*;

pub mod action_slot;
mod afterimage;
mod hit_effects;
mod hit_shakes;
pub(crate) mod hit_sounds;
pub(crate) mod leap;
mod orbs;
pub(crate) mod struck;

use packets::agent::prelude::{
    ActionKind, AilmentDamage, CharacterDied, DamageContent, EntityLevelUp, EntityStateUpdate,
    HitEffect, HitPosition, ObjectActionRequest, ObjectActionResponse, ObjectActionUpdate,
    SkillEnd, SkillEvent,
};

use crate::commands::SpawnedFromResource;
use crate::core::hands::hands_are_free;
use crate::net::out::NetOut;
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::effects::EffectCommandsExt;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::death::PlayerDeath;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::net::entities::{
    EntityVitals, NetworkEntities, NetworkId, RemoteEntity, RemoteMovement, VitalsSet,
};
use crate::plugins::player::fade::fade_away;
use crate::plugins::player::sit::player_sits;
use crate::plugins::player::{Player, PlayerCommands, PlayerMoveOrder};
use crate::plugins::skills::cast::{
    resolve_online_swing, BrokenCasts, CastInstanceInfo, CastInstances, LocalCastEnded,
    OnlineSwingSpec, RunningSwings, SkillCooldowns, SkillSwing, SkillSwingTimings, SwingTiming,
};
use crate::plugins::skills::EquippedWeapon;
use crate::plugins::textdata::Tables;
use crate::scenes::game_scene::facing;
use crate::scenes::SceneState;

/// Order to start auto-attacking a world entity (double-click / re-click on
/// the selected monster).
#[derive(Message)]
pub struct AttackOrder(pub Entity);

/// Order to pick up a ground item (click on it) — server-driven like attacks:
/// the server paths the character there, answers 0xB034 (inventory gain) and
/// broadcasts the 0x3036 bow-down.
#[derive(Message)]
pub struct PickupOrder(pub Entity);

/// The local player's own attack just landed, carrying how many damage
/// instances it delivered per target — one arrow each for a drawn bow, so a
/// 2-arrow combo reports 2 and a 3-arrow combo 3.
///
/// Raised from the server's 0xB070 rather than from [`SkillSwing`], because
/// that one is a *presentation* message: it travels through
/// `PendingSwings`, which delays it behind a busy body, releases at most one
/// per caster per frame and drops the tail of a long burst. Fine for playing a
/// clip, useless as a count of shots fired — reading it spent one arrow per
/// engagement instead of one per shot.
#[derive(Message)]
pub struct LocalAttackLanded(pub u16);

/// A damage popup waiting for its swing's Nth combat-hit moment.
#[derive(Clone)]
pub struct QueuedPopup {
    /// Index into the swing's hit-event list (the Nth damage instance).
    pub hit_index: usize,
    pub popup: DamagePopup,
}

/// Who deals out what a damage popup tells, and who takes it. `hud::hitcount`
/// gives it its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitcountSet {
    /// Damage dealt by the local player.
    Dealt,
    /// Damage the local player received.
    Received,
    /// Damage between third parties.
    Other,
    /// What an ailment took off a monster or a character.
    Ailment { on_monster: bool },
    /// The part somebody takes of a hit on another; the local player is `own`.
    Part { own: bool },
}

impl HitcountSet {
    /// Of a hit by the local player or by another, on the local player or not.
    pub(crate) fn of(by_local: bool, on_local: bool) -> Self {
        if by_local {
            HitcountSet::Dealt
        } else if on_local {
            HitcountSet::Received
        } else {
            HitcountSet::Other
        }
    }
}

/// Who strikes, and with which skill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blow {
    pub attacker: Entity,
    pub skill: u32,
}

/// One damage number to float above `anchor`, `delay` seconds from now.
#[derive(Message, Clone)]
pub struct DamagePopup {
    pub anchor: Entity,
    /// Anchor position snapshot — the fallback when the anchor has despawned
    /// by the time the (delayed) popup fires.
    pub world: Vec3,
    pub delay: f32,
    pub amount: u32,
    pub critical: bool,
    /// The defender took no damage — wire hit arm 2
    /// ([`packets::agent::ingame::HIT_ARM_AVOIDED`]).
    ///
    /// Such a record carries no damage word at all, so this popup shows the
    /// `blocking` word glyph **alone**, with no number: `amount` is 0 and
    /// meaningless. It also draws no HP and, deliberately, no hit reaction —
    /// see `player::reaction_delay`.
    ///
    /// The wire does not distinguish miss from parry from block (it carries no
    /// discriminator); "BLOCK" is the label we present for the whole avoided
    /// class. Mutually exclusive with `critical`, which needs a number.
    pub blocked: bool,
    /// The hit was to bring states alone, and the target kept them off: a word tells of it
    /// where others have a number, and `amount` is 0 [F OpenVSRO, e404152d5].
    pub resisted: bool,
    /// Not styled yet (vanilla shows no special art); kept for death-effect
    /// consumers.
    #[allow(dead_code)]
    pub killing_blow: bool,
    pub set: HitcountSet,
    /// Set when this hit also knocked its target down.
    ///
    /// The knockdown rides the popup rather than travelling as its own message
    /// because the two are strictly 1:1 — a displacement arm always carries a
    /// `DamageValue`, so it always produces a popup at the same `hit_index`,
    /// and the only thing that skips one (a missing anchor) skips both.
    ///
    /// Riding along is what makes the *timing* right for free: a knockdown that
    /// fired at packet arrival dropped the body a few hundred ms before the
    /// number and the flinch it belongs to, because only the popup knew the
    /// swing clip's hit keytime. Now it inherits [`Self::delay`] on every
    /// path — every popup-producing path is hit-keytime-timed today
    /// (via [`SkillSwing::popups`] or a
    /// `residual_delay` lookup); only the source-entity-not-found fallback in
    /// [`on_object_action_update`] still releases at `delay: 0.0`, because
    /// there is nothing to animate.
    pub knockdown: Option<KnockdownHit>,
    /// What the damage came from, which is how it sounds. None of what an ailment
    /// took, nor of the part somebody takes of a hit on another.
    pub blow: Option<Blow>,
}

/// What a hit that threw its target carries: the arm, `HIT_ARM_DOWN` or `HIT_ARM_BACK`, and
/// where the body slides to.
#[derive(Clone, Copy, Debug)]
pub struct KnockdownHit {
    pub arm: u8,
    pub position: HitPosition,
}

/// The in-flight engagement (auto-attack loop or a targeted skill cast), if
/// any. Cleared on cancel, rejection, or target despawn — the server owns
/// the actual attack loop; the client uses this to steer the approach
/// corrections (0xB021 projection + [`close_attack_gap`]).
#[derive(Resource, Default)]
pub struct ActiveAttack {
    pub target: Option<Entity>,
    /// An *authored* reach override for this engagement — a skill's col-21
    /// Action_Range. `None`, the usual case for a plain weapon attack, means
    /// "use the equipped weapon's reach"; both are resolved by
    /// [`EquippedWeapon::engagement_reach`], never read raw.
    pub stop_range: Option<f32>,
}

/// Keeps an attacker's body turned toward its current victim between swings
/// (set from each 0xB070; the server never sends facing).
#[derive(Component)]
pub struct FaceTarget(pub Entity);

/// Yaw slerp fraction per second while facing a victim (matches the remote
/// walking turn speed).
const FACE_TURN_SPEED: f32 = 12.0;

/// Fallback reach (world units) for an engagement whose weapon is unknown:
/// empty hands, or itemdata not loaded yet. A known weapon uses its own
/// itemdata reach instead — see [`EquippedWeapon::engagement_reach`], which
/// is the only thing that reads this.
pub const ATTACK_GAP_STOP: f32 = 16.0;
/// Standoff slack past the stop distance before the gap-close corrects —
/// the server sometimes stops the approach short (its destination is
/// range-checked against where the monster *was*, or the monster drifted).
const ATTACK_GAP_SLACK: f32 = 4.0;

/// Marks an entity a 0xB070 killing blow has landed on: its upcoming 0x3016
/// despawn plays the death animation instead of vanishing instantly.
#[derive(Component)]
pub struct Slain;

/// A slain entity's despawn arrived — start the death presentation (emitted
/// by the despawn handlers in `game_scene`; consumed here for state and by
/// the animation layer for the die clip).
#[derive(Message)]
pub struct EntityDied(pub Entity);

/// A corpse playing its death animation; despawned when the timer runs out.
#[derive(Component)]
pub struct Dying {
    timer: Timer,
}

impl Dying {
    /// A fresh corpse, lingering for [`CORPSE_LINGER_SECS`].
    pub fn lingering() -> Self {
        Self::for_at_least(0.0)
    }

    /// A fresh corpse whose fall takes `secs`.
    pub fn for_at_least(secs: f32) -> Self {
        let secs = secs.max(CORPSE_LINGER_SECS);
        Dying {
            timer: Timer::from_seconds(secs, TimerMode::Once),
        }
    }
}

/// How long a corpse lingers before despawning — long enough for the die
/// clip plus the death smoke (fires ~2.4s in on classic monsters).
const CORPSE_LINGER_SECS: f32 = 4.0;

/// A player who lies dead. It is no [`Dying`] corpse: it stays, and can be clicked, until
/// the server takes it away or somebody raises it.
#[derive(Component)]
pub struct Fallen;

/// "Is this entity dead, as far as this client knows?"
///
/// The one place that question is answered. [`Dying`] alone misses the frames
/// between the killing blow and its landing, and a fallen gate, which stays.
/// `vitals.get(e).is_ok_and(|v| v.hp > 0)` (`skills::cast`) is fail-*closed*:
/// it calls anything without [`EntityVitals`] dead, which is every ground
/// item, NPC and remote player.
///
/// The shape here is the authoritative one `game_scene::despawn_or_die`
/// already uses to decide whether a despawn plays a death or just vanishes.
#[derive(bevy::ecs::system::SystemParam)]
pub struct TargetLiveness<'w, 's> {
    dead: Query<
        'w,
        's,
        (
            Has<Slain>,
            Option<&'static EntityVitals>,
            Has<Dying>,
            Has<Fallen>,
        ),
    >,
}

impl TargetLiveness<'_, '_> {
    /// Known dead: a killing blow has landed, the corpse is lingering, a player
    /// lies there, or its HP has reached zero.
    ///
    /// Fail-**open** on the unknown. An entity we cannot see at all (already
    /// despawned) is not "dead" here either — the caller's own id lookup is
    /// what rejects that, and answering `true` would conflate "gone" with
    /// "a corpse", which want different messages.
    pub fn is_known_dead(&self, entity: Entity) -> bool {
        match self.dead.get(entity) {
            Ok((slain, vitals, dying, fallen)) => {
                slain || dying || fallen || vitals.is_some_and(|v| v.hp == 0)
            }
            Err(_) => false,
        }
    }
}

/// How many frames a 0x30BF whose entity is not spawned yet is kept before
/// being given up on.
///
/// A state update can genuinely arrive **before** its entity exists on our
/// side. A spawn packet turns into `commands.spawn`, which is deferred, and the
/// uid only enters `NetworkEntities` when the `NetworkId` component hook runs
/// at the next sync point — so there is a window of a frame or two after the
/// spawn record in which the uid is unknown. A GM `/zoe2` monster is the case
/// that exposed it: the capture has its life→dead land **38 ms** after its
/// spawn record, inside that window, and dropping it left a monster that was
/// never marked `Dying` — so it kept its hover, its hit proxy and its pickable
/// meshes, and `finish_dying` never despawned it either. A monster killed in a
/// normal fight dies minutes after spawning and never hit this.
///
/// Frames rather than seconds because the thing being waited on is a command
/// flush, which is per-frame. Eight is generous for a one-to-two-frame gap and
/// still bounded, so a state update for an entity we never spawn (one that
/// left range between the two packets) is discarded rather than retried
/// forever.
///
/// Damage blocks wait on the same budget ([`hold_for_unindexed_targets`]).
pub(crate) const STATE_UPDATE_RETRY_FRAMES: u8 = 8;

pub struct CombatPlugin;

impl Plugin for CombatPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((orbs::OrbsPlugin, afterimage::plugin, struck::plugin))
            .init_resource::<ActiveAttack>()
            .init_resource::<action_slot::ActionSlot>()
            .add_message::<action_slot::ActionRefused>()
            .add_message::<AttackOrder>()
            .add_message::<PickupOrder>()
            .add_message::<LocalAttackLanded>()
            .add_message::<DamagePopup>()
            .add_message::<EntityDied>()
            .add_systems(
                Update,
                (
                    // Who sits gets up first (`player::sit`).
                    (send_attack_request, send_pickup_request)
                        .run_if(not(player_sits))
                        .run_if(hands_are_free),
                    cancel_attack_on_move,
                    clear_attack_on_target_gone,
                    // A refused skill brings a failed 0xB070 as well, which only
                    // forgets the target.
                    on_object_action_response.before(on_object_action_update),
                    action_slot::apply_action_acks,
                    // After every producer, so a press onto a free slot still
                    // reaches the wire in the frame it was made.
                    action_slot::drive_action_slot
                        .after(send_attack_request)
                        .after(send_pickup_request)
                        .after(cancel_attack_on_move)
                        .after(crate::plugins::skills::cast::dispatch_casts)
                        .after(action_slot::apply_action_acks),
                    // The two predicted-HP writers. They must land before the
                    // server's absolute values or the prediction stacks on a
                    // number that already contains it — see `VitalsSet`.
                    on_object_action_update.in_set(VitalsSet::Predicted),
                    (leap::run_leaps, leap::leave_trails)
                        .chain()
                        .after(on_object_action_update),
                    tell_refused_actions,
                    on_entity_state_update,
                    on_character_died,
                    // A pet that rises is another entity from then on.
                    on_entity_level_up.after(crate::plugins::cos::respawn_grown_cos),
                    handle_entity_death,
                    close_attack_gap,
                    finish_dying,
                    // A broken cast is off the body before the next swing takes it.
                    on_skill_end
                        .in_set(VitalsSet::Predicted)
                        .before(crate::plugins::skills::cast::advance_pending_swings),
                    on_ailment_damage,
                    on_part_taken,
                    on_turn.in_set(VitalsSet::Predicted),
                )
                    .run_if(in_state(SceneState::GameWorld)),
            )
            // timed effect wrappers and target-facing are also used by the
            // offline skill simulation (cast emissions + the caster turning
            // to face its skill target), so they run in the Skills scene too
            .add_systems(
                Update,
                (
                    expire_timed_effects,
                    face_attack_targets,
                    hit_sounds::sound_hits,
                    hit_shakes::shake_at_hits,
                    hit_effects::show_hits,
                )
                    .run_if(in_state(SceneState::GameWorld).or_else(in_state(SceneState::Skills))),
            );
    }
}

/// Turn an [`AttackOrder`] into the 0x7074 Attack request and remember the
/// engagement. Fire-and-forget like all action packets.
fn send_attack_request(
    time: Res<Time>,
    mut orders: MessageReader<AttackOrder>,
    ids: Query<&NetworkId>,
    players: Query<Entity, With<Player>>,
    transforms: Query<&GlobalTransform>,
    children: Query<&Children>,
    busy_wrappers: crate::plugins::player::BusyWrappers,
    weapon: Res<EquippedWeapon>,
    tables: Res<Tables>,
    mut active: ResMut<ActiveAttack>,
    mut slot: ResMut<action_slot::ActionSlot>,
    mut predicted: ResMut<crate::plugins::skills::cast::PredictedCasts>,
    mut swings: MessageWriter<SkillSwing>,
) {
    for AttackOrder(target) in orders.read() {
        // The uid is resolved again at send time; this only rejects an order
        // for something that was never a network entity.
        if ids.get(*target).is_err() {
            continue;
        }
        // Re-clicking a monster orders an attack per click
        // (`entity_select::update_selection`), so these go through the action
        // slot like every other 0x7074 rather than straight onto the wire.
        slot.request(
            action_slot::Action::Attack(*target),
            time.elapsed_secs_f64(),
        );
        active.target = Some(*target);
        // No *authored* override: a plain weapon attack's reach is the
        // weapon's own, which `EquippedWeapon::engagement_reach` resolves at
        // each point of use. Resolving there rather than latching a number
        // here is what makes a mid-fight weapon swap take effect.
        active.stop_range = None;

        // Swing now rather than a round trip from now, for the same reason and
        // with the same guard as the skill prediction in `skills::cast`: only
        // when already in reach, because the server walks us to the target
        // before it executes, and a swing played mid-approach hits thin air.
        //
        // Only the OPENING swing is predicted. The rest of the loop stays
        // server-timed, so the attack cadence still comes from the server and
        // cannot drift; this just removes the latency from the first blow.
        //
        // No popups: the numbers ride the server's own 0xB070.
        //
        // And never over a running one-shot. `resume_auto_attack` issues this
        // order the moment our cast's 0xB071 lands, which the captures put
        // 0.43-0.98 s after the cast started — i.e. while its shot clip is
        // still playing. Predicting there restarted the body mid-swing; the
        // server's own 0xB070 presents the swing a moment later anyway.
        let Ok(player) = players.single() else {
            continue;
        };
        if crate::plugins::player::is_mid_one_shot(player, &children, &busy_wrappers) {
            debug!("combat: not predicting the opening swing — a one-shot is still playing");
            continue;
        }
        let blow = weapon.blow.and_then(|skill| {
            let look = resolve_online_swing(skill, &tables.skill_data, &tables.skill_effects)?;
            Some((skill, look))
        });
        let Some((skill, look)) = blow else {
            continue;
        };
        if crate::plugins::skills::cast::within_cast_range(
            player,
            Some(*target),
            weapon.engagement_reach(active.stop_range),
            &transforms,
        ) {
            swings.write(look.by(player, skill, Some(*target)));
            predicted.record(skill, time.elapsed_secs_f64());
        }
    }
}

/// Turn a [`PickupOrder`] into the 0x7074 Pickup request.
fn send_pickup_request(
    time: Res<Time>,
    mut orders: MessageReader<PickupOrder>,
    ids: Query<&NetworkId>,
    mut slot: ResMut<action_slot::ActionSlot>,
) {
    for PickupOrder(target) in orders.read() {
        if ids.get(*target).is_err() {
            continue;
        }
        slot.request(
            action_slot::Action::Pickup(*target),
            time.elapsed_secs_f64(),
        );
    }
}

/// A ground click while engaged cancels the server's attack loop — matching
/// the original client, where moving away stops auto-attacking.
fn cancel_attack_on_move(
    mut moves: MessageReader<PlayerMoveOrder>,
    out: NetOut,
    mut active: ResMut<ActiveAttack>,
    mut slot: ResMut<action_slot::ActionSlot>,
) {
    if moves.is_empty() {
        return;
    }
    moves.clear();
    // A deliberate stop must not be chased by whatever was waiting for the
    // slot — walking away cancels the intent, not just the running action.
    slot.clear_pending();
    if active.target.take().is_none() {
        return;
    }
    info!("combat: move order cancels attack");
    out.send(ObjectActionRequest::Cancel);
}

/// Drop the engagement when the target despawns (killed/desynced). No packet:
/// the server ends its own loop on death.
fn clear_attack_on_target_gone(mut active: ResMut<ActiveAttack>, entities: Query<&NetworkId>) {
    if let Some(target) = active.target {
        if entities.get(target).is_err() {
            active.target = None;
        }
    }
}

/// Log the 0xB074 ack. Its second byte is the server's action-queue length;
/// the slot state it implies is [`action_slot::apply_action_acks`]'s job.
///
/// A refusal that leaves the queue empty ends the engagement: the server attacks
/// nobody, so nobody is run after ([`close_attack_gap`]). It comes wherever the
/// state of the character forbids to act, at a stall or while it sits. A target out
/// of reach is not refused, the server walks there itself.
fn on_object_action_response(
    mut reader: MessageReader<ObjectActionResponse>,
    mut active: ResMut<ActiveAttack>,
    mut player_commands: ResMut<PlayerCommands>,
) {
    for msg in reader.read() {
        match msg {
            ObjectActionResponse::Started { .. } if msg.is_queued() => {
                info!("combat: action queued behind the running one")
            }
            ObjectActionResponse::Started { queue_len } => {
                debug!("combat: action started ({queue_len} in the queue)")
            }
            ObjectActionResponse::Ended { queue_len } => {
                debug!("combat: action ended ({queue_len} left)")
            }
            ObjectActionResponse::Failed { queue_len, error } => {
                warn!("combat: action refused (error {error:#06x}, {queue_len} in the queue)");
                if *queue_len == 0 && active.target.take().is_some() {
                    player_commands.stop();
                }
            }
            ObjectActionResponse::Unknown { result, tail } => warn!(
                "combat: unknown 0xB074 shape (result {result} tail {}) — capture for decode",
                hex(tail)
            ),
        }
    }
}

/// Tell the player why an action was refused. The reason comes with a failed
/// 0xB070. Our server sends a failed 0xB074 beside it, for the action queue,
/// whose code (`0x4004`) the original has no text for.
fn tell_refused_actions(
    mut updates: MessageReader<ObjectActionUpdate>,
    mut acks: MessageReader<ObjectActionResponse>,
    mut refusals: MessageWriter<Refusal>,
) {
    for update in updates.read() {
        if let ObjectActionUpdate::Failure { error } = update {
            refusals.write(Refusal::SkillUse(*error));
        }
    }
    for ack in acks.read() {
        if let ObjectActionResponse::Failed { error, .. } = ack {
            refusals.write(Refusal::Action(*error));
        }
    }
}

/// Holds a damage-carrying update back when it names an entity the index does
/// not know yet, instead of losing its numbers: it is tried again next frame,
/// until `age` — the frames it has waited — spends the budget. Returns whether
/// it was held, so the caller skips it for now.
///
/// Idea: `receive_packets` drains a whole TCP read into one tick, so a monster
/// that comes into view and is hit in the same read is created through deferred
/// `Commands` and reaches [`NetworkEntities`] only when they apply — after this
/// frame's damage systems have looked its uid up. An ordering edge behind the
/// spawn consumers would not do: they despawn as well, so a killing blow in the
/// tick of its target's despawn would find nothing to anchor to, and other
/// systems insert [`NetworkId`] too (`cos::on_pet_mounted` documents the same
/// race and retries for that reason). Waiting covers every producer, on the
/// budget of the 0x30BF readers ([`STATE_UPDATE_RETRY_FRAMES`]); once it is
/// spent the update goes through and [`queue_damage_popups`] drops what it
/// still cannot anchor.
///
/// Call it before the update has changed anything, so a held update is never
/// applied twice.
fn hold_for_unindexed_targets<M: Clone>(
    held: &mut Vec<(M, u8)>,
    msg: &M,
    age: u8,
    damage: &DamageContent,
    net: &NetworkEntities,
) -> bool {
    let unknown = damage
        .entities
        .iter()
        .any(|per_entity| net.get(per_entity.target).is_none());
    if !unknown || age >= STATE_UPDATE_RETRY_FRAMES {
        return false;
    }
    held.push((msg.clone(), age + 1));
    true
}

/// Build the popups for one damage block and apply its side effects:
/// optimistic HP decrement per target and a [`Slain`] mark on killing blows
/// (turning the upcoming despawn into a death animation). HP writes are
/// presentation-latency cover only — 0x3057 overwrites authoritatively.
/// Shared by the 0xB070 inline-damage path and the 0xB071 deferred-damage
/// path this server uses for targeted skills.
#[allow(clippy::too_many_arguments)]
fn queue_damage_popups(
    damage: &DamageContent,
    // who struck, and with which skill
    source: Option<(u32, u32)>,
    local_uid: Option<u32>,
    net: &NetworkEntities,
    transforms: &Query<&GlobalTransform>,
    vitals: &mut Query<&mut EntityVitals>,
    player_vitals: &mut PlayerVitals,
    commands: &mut Commands,
) -> Vec<QueuedPopup> {
    let mut queued: Vec<QueuedPopup> = Vec::new();
    let source_is_local = source.is_some_and(|(uid, _)| local_uid == Some(uid));
    let blow = source.and_then(|(uid, skill)| {
        let attacker = net.get(uid)?;
        Some(Blow { attacker, skill })
    });
    for per_entity in &damage.entities {
        let target_is_local = local_uid == Some(per_entity.target);
        let set = HitcountSet::of(source_is_local, target_is_local);
        let anchor = net.get(per_entity.target);
        let world = anchor
            .and_then(|e| transforms.get(e).ok())
            .map(|gt| gt.translation())
            .unwrap_or_default();
        let mut total: u32 = 0;
        for (hit_index, hit) in per_entity.hits.iter().enumerate() {
            // A displacement arm knocks down (4) or pushes back (5) — the only
            // signal of it on the wire, since 0x30BF carries no such kind anywhere in
            // the captured corpus. It rides the popup this hit also produces
            // (always: `SkillPartDamage::value()` returns `Some` for
            // `Displaced`), which is what gives it the hit's own timing.
            let knockdown = match &hit.effect {
                HitEffect::Displaced { arm, pos, .. } => Some(KnockdownHit {
                    arm: *arm & 0x7F,
                    position: *pos,
                }),
                _ => None,
            };
            // Arm 2 is the one payload-less arm that still means something to
            // the player: the defender avoided the hit entirely. It has no
            // damage word, so it shows the BLOCK word on its own. So does a hit
            // that a wall took, since it costs its holder nothing. What the
            // original shows for that is not known [U].
            if hit.is_avoided() || matches!(hit.effect, HitEffect::Walled { .. }) {
                if let Some(anchor) = anchor {
                    queued.push(QueuedPopup {
                        hit_index,
                        popup: DamagePopup {
                            anchor,
                            world,
                            delay: 0.0,
                            amount: 0,
                            critical: false,
                            blocked: true,
                            resisted: false,
                            killing_blow: false,
                            set,
                            knockdown: None,
                            blow,
                        },
                    });
                }
                continue;
            }
            // every other payload-less arm carries no popup (#547). A hit that took nothing
            // has one: it looks and sounds like any other [F OpenVSRO, e404152d5].
            let Some(value) = hit.value() else { continue };
            let killing_blow = hit.killing_blow;
            total += value.amount;
            let Some(anchor) = anchor else {
                // Still not in `NetworkEntities` after the callers waited for
                // it ([`hold_for_unindexed_targets`]), so the entity is not
                // coming — `spawn_remote_entity` builds nothing for a ref
                // without a characterdata row, for one. Dropping the popup is
                // the safe move — there is nothing to anchor it to — but it was
                // silent, so say it.
                warn_once!(
                    "combat: damage popup dropped, target {} not in the network index after \
                     {STATE_UPDATE_RETRY_FRAMES} frames",
                    per_entity.target
                );
                continue;
            };
            if killing_blow {
                // `try_insert`, not `insert`: `anchor` came from the network
                // index when the packet arrived, and the entity can be gone by
                // the time this command applies — a COS unsummon, a 0x3016
                // despawn or a corpse expiry can all land in the same tick as
                // the killing blow. A plain insert panics there.
                commands.entity(anchor).try_insert(Slain);
            }
            queued.push(QueuedPopup {
                hit_index,
                popup: DamagePopup {
                    anchor,
                    world,
                    delay: 0.0,
                    amount: value.amount,
                    critical: value.is_critical(),
                    blocked: false,
                    resisted: hit.is_resisted(),
                    killing_blow,
                    set,
                    knockdown,
                    blow,
                },
            });
        }
        if total == 0 {
            continue;
        }
        if target_is_local {
            player_vitals.hp = player_vitals.hp.saturating_sub(total);
        } else if let Some(mut v) = anchor.and_then(|e| vitals.get_mut(e).ok()) {
            v.hp = v.hp.saturating_sub(total);
        }
    }
    queued
}

/// How long a popup should still wait, given the swing it belongs to already
/// has a resolved timing (`SkillSwingTimings`) but arrived on a packet that
/// carries no animation info of its own — the echo of a click-predicted cast,
/// or a 0xB071's deferred damage. `hit_index` picks the matching combat-hit
/// keytime the same way `play_skill_swings` does for a
/// fresh swing; clamped to 0 once the hit moment has already passed (a slow
/// packet, or a timing entry re-based to a claimed prediction's echo — see
/// [`SkillSwingTimings::claim`]) rather than going negative.
fn residual_delay(timing: &SwingTiming, hit_index: usize, now: f64) -> f32 {
    let hit_t = timing
        .hit_times
        .get(hit_index)
        .copied()
        .or_else(|| timing.hit_times.last().copied())
        .unwrap_or(0.0);
    let hit_at =
        timing.started_at + timing.charge_secs as f64 + hit_t as f64 + timing.flight_secs as f64;
    (hit_at - now).max(0.0) as f32
}

/// Apply one 0xB070 action update. A cast and an ordinary blow alike emit the offline
/// pipeline's [`SkillSwing`] — charge + shot animation, cast effects and self-buffs all
/// light up from that one message — carrying inline damage (when present) as
/// [`SkillSwing::popups`], released once the clip resolves its own hit
/// keytimes (or, on the echo of a swing already predicted at the keypress,
/// via [`residual_delay`] against that prediction's claimed timing); this
/// server announces targeted skills as kind-None cast starts and delivers the
/// damage later in 0xB071 (see [`on_skill_end`]), correlated through
/// [`CastInstances`] and [`SkillSwingTimings`].
#[allow(clippy::too_many_arguments)]
fn on_object_action_update(
    mut reader: MessageReader<ObjectActionUpdate>,
    time: Res<Time>,
    net: Res<NetworkEntities>,
    player: Query<&NetworkId, With<Player>>,
    transforms: Query<&GlobalTransform>,
    tables: Res<Tables>,
    mut vitals: Query<&mut EntityVitals>,
    mut player_vitals: ResMut<PlayerVitals>,
    mut active: ResMut<ActiveAttack>,
    mut instances: ResMut<CastInstances>,
    mut cooldowns: ResMut<SkillCooldowns>,
    mut predicted: ResMut<crate::plugins::skills::cast::PredictedCasts>,
    // Grouped: Bevy tops out at 16 system params and this system sits at the
    // limit, so the outgoing messages (plus the swing-timing lookup the echo
    // arm needs, and the updates held for a target that has not spawned yet)
    // travel as one tuple param.
    (mut popups, mut timings, mut pending_swings, mut running, mut landed, mut held): (
        MessageWriter<DamagePopup>,
        ResMut<SkillSwingTimings>,
        ResMut<crate::plugins::skills::cast::PendingSwings>,
        ResMut<RunningSwings>,
        MessageWriter<LocalAttackLanded>,
        Local<Vec<(ObjectActionUpdate, u8)>>,
    ),
    mut commands: Commands,
) {
    let skill_data = &tables.skill_data;
    let skill_effects = &tables.skill_effects;
    let local_uid = player.single().ok().map(|id| id.0);
    let now = time.elapsed_secs_f64();
    // Updates held from earlier frames go first, so they keep their order.
    let waiting = std::mem::take(&mut *held);
    for (msg, age) in waiting
        .iter()
        .map(|(msg, age)| (msg, *age))
        .chain(reader.read().map(|msg| (msg, 0)))
    {
        let ObjectActionUpdate::Success {
            skill_id,
            source,
            instance,
            target,
            kind,
            ..
        } = msg
        else {
            match msg {
                ObjectActionUpdate::Failure { error } => {
                    warn!("combat: action failed (error {error:#06x})");
                    active.target = None;
                }
                ObjectActionUpdate::Unknown { result, tail } => warn!(
                    "combat: unknown 0xB070 shape (result {result} tail {}) — capture for decode",
                    hex(tail)
                ),
                ObjectActionUpdate::Success { .. } => unreachable!(),
            }
            continue;
        };
        if let Some(damage) = kind.damage() {
            if hold_for_unindexed_targets(&mut held, msg, age, damage, &net) {
                continue;
            }
        }
        debug!(
            "combat: action update skill {skill_id} source {source} target {target} kind {kind:?}"
        );
        // remember the cast for 0xB071 damage attribution; prune stragglers
        instances.0.retain(|_, info| {
            now - info.recorded_at < crate::plugins::skills::cast::CAST_INSTANCE_TTL_SECS
        });
        instances.0.insert(
            *instance,
            CastInstanceInfo {
                source: *source,
                skill_id: *skill_id,
                recorded_at: now,
            },
        );
        // Pin the attacker's facing on its victim (both directions: the
        // player attacking a strafing monster AND monsters circling us).
        if let (ActionKind::Ahead { angle }, Some(owner)) = (kind, net.get(*source)) {
            look(&mut commands, owner, *angle);
        } else if let (Some(owner), Some(victim)) = (net.get(*source), net.get(*target)) {
            if owner != victim {
                commands.entity(owner).insert(FaceTarget(victim));
            }
        }
        // our cast just EXECUTED — start the cooldown mirror now (vanilla
        // timing: at the skill firing, not the keypress; the server sends no
        // cooldown packet and enforces silently via the 0x7074 reject)
        if local_uid == Some(*source) {
            if let Some(row) = skill_data.get(&(*skill_id as i32)) {
                if row.reuse_delay_ms() > 0 {
                    cooldowns
                        .0
                        .insert(*skill_id, now + row.reuse_delay_ms() as f64 / 1000.0);
                }
            }
        }
        // A ghost walk shows what it does by itself ([`leap::run_leaps`]).
        if let ActionKind::Leap {
            runs: true,
            damage: None,
            ..
        } = kind
        {
            continue;
        }
        // Of an attack that the data has no look for a blow is seen all the same.
        let spec = resolve_online_swing(*skill_id, &skill_data, &skill_effects).or_else(|| {
            let blow = OnlineSwingSpec {
                blow: true,
                ..default()
            };
            matches!(kind, ActionKind::Attack { .. }).then_some(blow)
        });
        // kind-None cast starts (and self-buffs): skill presentation
        // only, the damage follows in 0xB071.
        let damage = kind.damage();
        // Our own attack: say how many instances it delivered, so the ammo
        // prediction can spend one arrow per arrow actually loosed. Taken here,
        // off the packet itself, rather than off the swing presentation — every
        // swing produces exactly one of these, including the echo of a swing we
        // predicted at the click (the clip was already playing, but the arrow
        // still flew).
        if local_uid == Some(*source) && matches!(kind, ActionKind::Attack { .. }) {
            let instances = damage.map_or(1, |damage| damage.instance_count.max(1));
            landed.write(LocalAttackLanded(instances as u16));
        }
        let queued = damage
            .map(|damage| {
                queue_damage_popups(
                    damage,
                    Some((*source, *skill_id)),
                    local_uid,
                    &net,
                    &transforms,
                    &mut vitals,
                    &mut player_vitals,
                    &mut commands,
                )
            })
            .unwrap_or_default();
        let (Some(spec), Some(owner)) = (spec, net.get(*source)) else {
            // Nothing to show or nobody to show it on: the numbers go out at once.
            for q in queued {
                popups.write(q.popup);
            }
            continue;
        };
        // If we already played this cast at the keypress, this packet
        // is its echo: presenting it again would restart the clip
        // mid-swing and spawn a second projectile, impact effect and
        // set of sounds. The popups below are NOT suppressed — the
        // prediction deliberately shows no numbers, so these are the
        // only ones there are.
        let echo =
            local_uid == Some(*source) && predicted.claim_echo(*skill_id, time.elapsed_secs_f64());
        // A CONTINUATION of the clip already playing on this body.
        //
        // Every segment of a chain shares one skilldata `Basic_Group`,
        // so `spec.codename` is identical across the whole combo and
        // they all resolve the SAME animation — there is exactly one
        // clip for the chain (1873/1873 chains corpus-wide). Its
        // duration equals the sum of its segments' authored durations
        // and its combat-hit keytimes sit on the segment boundaries,
        // so a continuation is DAMAGE, not animation: it lands on the
        // next hit event of the running clip. Presenting each segment
        // as its own swing restarted a 2433 ms clip four times and
        // showed only its first ~600 ms, four times over.
        //
        // The count is the segment's HIT count, not its popup count:
        // `queued` holds one popup per (entity × instance), so an AoE
        // segment landing on three monsters would otherwise burn three
        // of the clip's hit events and exhaust the record after one
        // segment — after which every later segment fell through to a
        // fresh swing and replayed the whole clip.
        let hits = damage.map_or(1, |d| d.instance_count.max(1) as usize);
        let continuation = running.claim_continuation(owner, *skill_id, &spec.codename, hits, now);
        if let Some((timing, hit_at)) = continuation {
            for q in queued {
                let mut popup = q.popup;
                popup.delay = residual_delay(&timing, hit_at + q.hit_index, now);
                popups.write(popup);
            }
        } else if !echo {
            let mut swing = spec.by(owner, *skill_id, net.get(*target));
            // A kind-None 0xB070 is the cast START: its damage
            // arrives later, in the 0xB071 that closes the cast
            // (community protocol notes: 0xB070 "casting and
            // initial hits", 0xB071 the cast end and later hits;
            // and `ActionKind::None` above). So the server has
            // not performed the wind-up yet and the presentation
            // must, or every monster's and other player's cast —
            // and our own unpredicted ones — skipped straight to
            // the shot. An Attack-kind packet carries its hits
            // inline and IS the execution; a chain's clip also
            // bakes the wind-up in (its length is the sum of its
            // segments' preparing+casting+action), so those keep
            // no charge.
            if !matches!(kind, ActionKind::None | ActionKind::Ahead { .. }) {
                swing.charge_secs = 0.0;
                swing.preparing_secs = 0.0;
            }
            // Real damage rides the swing itself: play_skill_swings
            // releases each popup once it knows the clip's own hit
            // keytimes, instead of at packet arrival.
            swing.popups = queued;
            swing.instance = Some(*instance);
            // Queued rather than presented outright, so it cannot cut
            // a cast still playing on this body (the server restarts
            // its auto-attack loop while a chain clip is still
            // running). `advance_pending_swings` releases it as soon
            // as that is over; a standalone cast on an idle body
            // goes out on the next frame.
            pending_swings.offer(swing, now);
        } else {
            // The clip is already playing from the keypress
            // prediction. Time the popups against that prediction's
            // own resolved timing (claimed here, now that the server
            // has named this instance).
            timings.claim(*skill_id, *instance);
            let timing = timings.get(*instance);
            for q in queued {
                let mut popup = q.popup;
                popup.delay = timing
                    .map(|t| residual_delay(t, q.hit_index, now))
                    .unwrap_or(0.0);
                popups.write(popup);
            }
        }
    }
}

/// A slain entity's despawn arrived: keep the corpse for a few seconds (the
/// animation layer plays the die clip), stop its movement, and drop every
/// reference the UI holds on it — vanilla closes the target window on death.
/// A player only falls ([`Fallen`]), and who has it selected can still raise it.
fn handle_entity_death(
    mut deaths: MessageReader<EntityDied>,
    players: Query<(), With<Player>>,
    kinds: Query<&RemoteEntity>,
    mut movement: Query<&mut RemoteMovement>,
    mut selected: ResMut<SelectedEntity>,
    mut active: ResMut<ActiveAttack>,
    mut slot: ResMut<action_slot::ActionSlot>,
    mut commands: Commands,
) {
    for EntityDied(entity) in deaths.read() {
        let mut cmds = commands.entity(*entity);
        // Fallible throughout: this runs off a message, so the entity it names
        // may already have been despawned by whatever else the same tick
        // delivered (see the `try_insert` note in `queue_damage_popups`).
        // a corpse stops tracking whoever it was fighting
        cmds.try_remove::<FaceTarget>();
        // The local player must NOT despawn (#141): it enters the death window /
        // resurrect flow instead of the monster-corpse pipeline. Everything else
        // lingers as a corpse and the `Dying` timer despawns it.
        let is_player =
            players.contains(*entity) || matches!(kinds.get(*entity), Ok(RemoteEntity::Player));
        if is_player {
            cmds.try_insert(Fallen);
        } else {
            cmds.try_insert(Dying::lingering());
        }
        if let Ok(mut movement) = movement.get_mut(*entity) {
            movement.target = None;
        }
        if selected.0 == Some(*entity) && !is_player {
            selected.0 = None;
        }
        if active.target == Some(*entity) {
            active.target = None;
        }
        // ...and a press still waiting for the action slot must not go out at
        // the thing that just died. The slot re-checks liveness at send time
        // too; dropping it here frees the slot for the player's next press
        // instead of holding a doomed intent for the whole buffer window.
        slot.forget_target(*entity);
    }
}

/// While engaged, close a visible gap to the target: the server stops the
/// approach where *it* considers the target in range, which can be short
/// when the monster moved — walk the render-side remainder locally (no
/// packet; the server re-syncs us with its next 0xB021 anyway). Standing:
/// correct any standoff past the engagement's reach. Walking: re-aim only
/// when the current destination has gone stale (the monster drifted past
/// the slack), so a drifting monster gets chased instead of parked beside.
fn close_attack_gap(
    active: Res<ActiveAttack>,
    weapon: Res<EquippedWeapon>,
    liveness: TargetLiveness,
    players: Query<&Transform, With<Player>>,
    targets: Query<&Transform, Without<Player>>,
    mut player_commands: ResMut<PlayerCommands>,
) {
    let Some(target) = active.target else {
        return;
    };
    if liveness.is_known_dead(target) {
        return;
    }
    let (Ok(player), Ok(target_tf)) = (players.single(), targets.get(target)) else {
        return;
    };
    let stop_distance = weapon.engagement_reach(active.stop_range);
    let trigger = stop_distance + ATTACK_GAP_SLACK;
    let target_xz = target_tf.translation.xz();
    if let Some(destination) = player_commands.move_destination() {
        // mid-walk: the queued destination still lands within reach of the
        // monster's CURRENT position — leave the walk alone
        if target_xz.distance(destination.xz()) <= trigger {
            return;
        }
    } else if target_xz.distance(player.translation.xz()) <= trigger {
        return;
    }
    let delta = target_xz - player.translation.xz();
    let distance = delta.length().max(f32::EPSILON);
    let direction = delta / distance;
    let stop = target_xz - direction * stop_distance;
    player_commands.move_to(Vec3::new(stop.x, player.translation.y, stop.y));
}

/// 0x30BF life-state → dead is the real death signal (it arrives before the
/// 0x3016 despawn): start the death presentation immediately. The despawn
/// handlers keep their killing-blow fallback for deaths this misses.
///
/// The **local player** is special-cased (#141): its death sets the
/// [`PlayerDeath`] flag (driving the death window + input lock) but still plays
/// the die clip via [`EntityDied`] — `handle_entity_death` skips the corpse
/// `Dying`/despawn for it. A later life→Alive (the SPEC-derived revive signal)
/// clears the flag. It raises any player.
///
/// An update whose entity has not spawned yet is **retried**, not dropped:
/// see [`STATE_UPDATE_RETRY_FRAMES`] for the race that makes that necessary.
fn on_entity_state_update(
    mut reader: MessageReader<EntityStateUpdate>,
    net: Res<NetworkEntities>,
    dead: Query<(), Or<(With<Dying>, With<Fallen>)>>,
    players: Query<(), With<Player>>,
    mut pending: Local<Vec<(EntityStateUpdate, u8)>>,
    mut movement: Query<&mut RemoteMovement>,
    mut death: ResMut<PlayerDeath>,
    mut died: MessageWriter<EntityDied>,
    mut commands: Commands,
) {
    pending.extend(reader.read().map(|msg| (msg.clone(), 0)));
    pending.retain_mut(|(msg, attempts)| {
        let Some(entity) = net.get(msg.unique_id) else {
            // Not spawned *yet* — keep it and try again next frame. See
            // STATE_UPDATE_RETRY_FRAMES for why this cannot just be dropped.
            *attempts += 1;
            return *attempts < STATE_UPDATE_RETRY_FRAMES;
        };
        let is_local = players.contains(entity);
        // A gait change (kind 1) is the server telling us which locomotion
        // clip to play — monsters toggle it constantly while wandering (#275).
        if let Some(walking) = msg.motion_walking() {
            if let Ok(mut movement) = movement.get_mut(entity) {
                movement.walking = walking;
            }
        }
        if msg.is_death() {
            if is_local {
                death.set_dead();
            }
            if !dead.contains(entity) {
                died.write(EntityDied(entity));
            }
        } else if msg.is_revive() {
            commands.entity(entity).try_remove::<(Fallen, Slain)>();
            if is_local {
                death.set_alive();
            }
        }
        false
    });
}

/// 0x3011 is the server's dedicated "your character died" push, sent only to
/// the dying client, so it raises the death window directly. The 0x30BF
/// life→Dead path above still does the same, but only once the local player's
/// uid resolves through [`NetworkEntities`]; this one carries no uid and needs
/// no lookup. Both are idempotent, and the revive (life→Alive) clears the flag.
fn on_character_died(
    mut reader: MessageReader<CharacterDied>,
    mut death: ResMut<PlayerDeath>,
    mut attack: ResMut<ActiveAttack>,
) {
    for msg in reader.read() {
        debug!("character died, cause byte {:#04x}", msg.death_cause);
        death.set_dead();
        death.cause = msg.death_cause;
        // Drop the engagement: the gap-close chase re-queues a move order
        // every frame while a target is held, and the movement gate alone
        // would leave that queue churning behind a frozen corpse.
        attack.target = None;
        attack.stop_range = None;
    }
}

/// `body` looks along `angle` at once and turns after nobody: its blow goes that way, whoever
/// steps out of it, as in the original client [F OpenVSRO, e404152d5].
fn look(commands: &mut Commands, body: Entity, angle: f32) {
    let mut body = commands.entity(body);
    body.try_remove::<FaceTarget>();
    body.entry::<Transform>()
        .and_modify(move |mut at| at.rotation = facing(angle));
}

/// Slerp each [`FaceTarget`] holder's yaw toward its victim whenever it isn't
/// actively path-following (walking rotation wins while moving). Ends when
/// the victim despawns or one of the two dies. What is left of a gate stays, but nobody
/// looks at it any more.
#[allow(clippy::too_many_arguments)]
fn face_attack_targets(
    time: Res<Time>,
    player_commands: Res<PlayerCommands>,
    players: Query<(), With<Player>>,
    movement: Query<&RemoteMovement>,
    targets: Query<&GlobalTransform>,
    lives: Query<(Has<Dying>, Has<Fallen>, Option<&EntityVitals>)>,
    mut facing: Query<(Entity, &FaceTarget, &mut Transform)>,
    mut commands: Commands,
) {
    let is_dead = |entity| {
        lives.get(entity).is_ok_and(|(dying, fallen, vitals)| {
            dying || fallen || vitals.is_some_and(|vitals| vitals.hp == 0)
        })
    };
    for (entity, FaceTarget(target), mut transform) in facing.iter_mut() {
        let Ok(target_gt) = targets.get(*target) else {
            commands.entity(entity).remove::<FaceTarget>();
            continue;
        };
        if is_dead(*target) || is_dead(entity) {
            commands.entity(entity).remove::<FaceTarget>();
            continue;
        }
        let moving = (players.contains(entity) && player_commands.is_moving())
            || movement.get(entity).is_ok_and(|m| m.target.is_some());
        if moving {
            continue;
        }
        let delta = (target_gt.translation() - transform.translation).xz();
        if delta.length_squared() < f32::EPSILON {
            continue;
        }
        let direction = delta.normalize();
        // same convention as remote walking: SRO bodies face -Z, so add PI
        let target_rotation =
            Quat::from_rotation_y(direction.x.atan2(direction.y) + std::f32::consts::PI);
        transform.rotation = transform.rotation.slerp(
            target_rotation,
            (FACE_TURN_SPEED * time.delta_secs()).min(1.0),
        );
    }
}

/// The level-up flash, attached to whoever 0x3054 names.
const LEVELUP_EFFECT: &str = "particles://system/system_levelup.efp";
/// How long the level-up effect wrapper lives (the .efp finishes well within).
const LEVELUP_EFFECT_SECS: f32 = 6.0;

/// A fire-and-forget effect wrapper: despawned when the timer runs out
/// (effect wrappers are not cleaned up by the effects plugin itself).
#[derive(Component)]
pub struct TimedEffect {
    timer: Timer,
}

impl TimedEffect {
    pub fn new(secs: f32) -> Self {
        Self {
            timer: Timer::from_seconds(secs, TimerMode::Once),
        }
    }

    /// Reset the timer to a new total lifetime (used to refine a fallback
    /// lifetime once an effect's true duration is known).
    pub fn set_remaining(&mut self, secs: f32) {
        self.timer = Timer::from_seconds(secs.max(0.05), TimerMode::Once);
    }

    /// It goes in `secs` at the latest.
    pub fn go_within(&mut self, secs: f32) {
        if secs < self.timer.remaining_secs() {
            self.set_remaining(secs);
        }
    }
}

/// 0x3054: play the level-up flash on the leveling entity (attached to its
/// body wrapper so it follows and anchors at the feet like vanilla).
fn on_entity_level_up(
    mut reader: MessageReader<EntityLevelUp>,
    net: Res<NetworkEntities>,
    children: Query<&Children>,
    wrappers: Query<(), With<SpawnedFromResource>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for msg in reader.read() {
        let Some(owner) = net.get(msg.unique_id) else {
            continue;
        };
        info!("combat: level up for uid {}", msg.unique_id);
        let anchor = children
            .get(owner)
            .into_iter()
            .flat_map(|children| children.iter())
            .find(|child| wrappers.contains(*child))
            .unwrap_or(owner);
        let effect = commands.attach_effect(
            asset_server.load(LEVELUP_EFFECT),
            anchor,
            Transform::IDENTITY,
        );
        commands.entity(effect).insert(TimedEffect {
            timer: Timer::from_seconds(LEVELUP_EFFECT_SECS, TimerMode::Once),
        });
    }
}

/// Despawn expired fire-and-forget effect wrappers.
fn expire_timed_effects(
    time: Res<Time>,
    mut effects: Query<(Entity, &mut TimedEffect)>,
    mut commands: Commands,
) {
    for (entity, mut effect) in effects.iter_mut() {
        if effect.timer.tick(time.delta()).just_finished() {
            commands.entity(entity).despawn();
        }
    }
}

/// Lets corpses fade once their linger runs out.
fn finish_dying(time: Res<Time>, mut dying: Query<(Entity, &mut Dying)>, mut commands: Commands) {
    for (entity, mut dying) in dying.iter_mut() {
        if dying.timer.tick(time.delta()).just_finished() {
            commands.run_system_cached_with(fade_away, entity);
        }
    }
}

/// Apply 0xB071 cast ends: this server delivers a targeted skill's damage
/// here (~the visual hit moment) rather than inline in 0xB070, so a
/// damage-carrying end pops the numbers through the shared helper, with the
/// caster attributed via the [`CastInstances`] entry its 0xB070 recorded.
/// Popups are timed against that same instance's [`SkillSwingTimings`] entry
/// (its swing's own hit keytimes, via [`residual_delay`]) rather than
/// released at packet arrival — the swing already started when its 0xB070
/// landed, so "the server timed the packet" does not by itself mean this
/// packet's arrival is the visual hit moment.
#[allow(clippy::too_many_arguments)]
fn on_skill_end(
    mut reader: MessageReader<SkillEnd>,
    time: Res<Time>,
    net: Res<NetworkEntities>,
    player: Query<&NetworkId, With<Player>>,
    transforms: Query<&GlobalTransform>,
    mut vitals: Query<&mut EntityVitals>,
    mut player_vitals: ResMut<PlayerVitals>,
    mut instances: ResMut<CastInstances>,
    timings: Res<SkillSwingTimings>,
    mut popups: MessageWriter<DamagePopup>,
    mut local_ends: MessageWriter<LocalCastEnded>,
    mut broken: BrokenCasts,
    mut held: Local<Vec<(SkillEnd, u8)>>,
    mut commands: Commands,
) {
    let local_uid = player.single().ok().map(|id| id.0);
    let now = time.elapsed_secs_f64();
    // Ends held from earlier frames go first, so they keep their order.
    let waiting = std::mem::take(&mut *held);
    for (msg, age) in waiting
        .iter()
        .map(|(msg, age)| (msg, *age))
        .chain(reader.read().map(|msg| (msg, 0)))
    {
        match msg {
            SkillEnd::Success {
                instance,
                target,
                kind,
            } => {
                if let Some(damage) = kind.damage() {
                    if hold_for_unindexed_targets(&mut held, msg, age, damage, &net) {
                        continue;
                    }
                }
                let info = instances.0.remove(instance);
                debug!("combat: cast {instance} ended (target {target} kind {kind:?})");
                // our own cast ended → the auto-attack resume trigger
                if local_uid.is_some() && info.as_ref().map(|i| i.source) == local_uid {
                    local_ends.write(LocalCastEnded);
                }
                let Some(damage) = kind.damage() else {
                    continue;
                };
                let queued = queue_damage_popups(
                    damage,
                    info.map(|cast| (cast.source, cast.skill_id)),
                    local_uid,
                    &net,
                    &transforms,
                    &mut vitals,
                    &mut player_vitals,
                    &mut commands,
                );
                let timing = timings.get(*instance);
                for q in queued {
                    let mut popup = q.popup;
                    popup.delay = timing
                        .map(|t| residual_delay(t, q.hit_index, now))
                        .unwrap_or(0.0);
                    popups.write(popup);
                }
            }
            SkillEnd::Failure { error, instance } => {
                debug!("combat: cast {instance} came to nothing ({error:#06x})");
                let Some(cast) = instances.0.remove(instance) else {
                    continue;
                };
                if Some(cast.source) == local_uid {
                    local_ends.write(LocalCastEnded);
                }
                if let Some(caster) = net.get(cast.source) {
                    broken.stop(*instance, caster, cast.skill_id, now);
                }
            }
            SkillEnd::Unknown { result, tail } => debug!(
                "combat: unknown 0xB071 shape (result {result} tail {})",
                hex(tail)
            ),
        }
    }
}

/// What an ailment took (0x3058) becomes a number over whom it took it off. The
/// HP itself comes with 0x3057, to who has that one selected.
fn on_ailment_damage(
    mut told: MessageReader<AilmentDamage>,
    net: Res<NetworkEntities>,
    kinds: Query<&RemoteEntity>,
    transforms: Query<&GlobalTransform>,
    mut popups: MessageWriter<DamagePopup>,
) {
    for told in told.read() {
        let Some(anchor) = net.get(told.unique_id) else {
            continue;
        };
        let on_monster = matches!(kinds.get(anchor), Ok(RemoteEntity::Monster));
        let place = transforms.get(anchor).map(|at| at.translation());
        popups.write(DamagePopup {
            anchor,
            world: place.unwrap_or_default(),
            delay: 0.0,
            amount: told.damage,
            critical: false,
            blocked: false,
            resisted: false,
            killing_blow: false,
            set: HitcountSet::Ailment { on_monster },
            knockdown: None,
            blow: None,
        });
    }
}

/// The hits a curse deals at one of its turns, or a trap when it goes off (0xB0BC), are shown
/// like those of a cast, but at once, for the packet names none. Nor does it say whose trap
/// it was.
fn on_turn(
    mut told: MessageReader<SkillEvent>,
    net: Res<NetworkEntities>,
    player: Query<&NetworkId, With<Player>>,
    transforms: Query<&GlobalTransform>,
    mut vitals: Query<&mut EntityVitals>,
    mut player_vitals: ResMut<PlayerVitals>,
    mut popups: MessageWriter<DamagePopup>,
    mut commands: Commands,
) {
    let local = player.single().ok().map(|id| id.0);
    for told in told.read() {
        let (source, damage) = match told {
            SkillEvent::Pulse {
                source,
                ref_skill_id,
                damage,
            } => (Some((*source, *ref_skill_id)), damage),
            SkillEvent::Object { damage, .. } => (None, damage),
            _ => continue,
        };
        let hits = queue_damage_popups(
            damage,
            source,
            local,
            &net,
            &transforms,
            &mut vitals,
            &mut player_vitals,
            &mut commands,
        );
        popups.write_batch(hits.into_iter().map(|hit| hit.popup));
    }
}

/// The part somebody takes of each hit on another, or what a bomb takes from who has it
/// (0xB0BC), becomes a number over them. It shows at once, for the packet does not name the
/// cast it belongs to. The HP itself comes with 0x3057.
fn on_part_taken(
    mut told: MessageReader<SkillEvent>,
    net: Res<NetworkEntities>,
    transforms: Query<&GlobalTransform>,
    player: Query<(), With<Player>>,
    mut popups: MessageWriter<DamagePopup>,
    mut commands: Commands,
) {
    for told in told.read() {
        let burst;
        let (killing_blow, target, damage) = match told {
            SkillEvent::Damage {
                killing_blow,
                target,
                damage,
                ..
            } => (killing_blow, target, &damage[..]),
            SkillEvent::Explosion {
                killing_blow,
                target,
                damage,
            } => {
                burst = [u32::from(*damage)];
                (killing_blow, target, &burst[..])
            }
            _ => continue,
        };
        let Some(anchor) = net.get(*target) else {
            continue;
        };
        if *killing_blow {
            commands.entity(anchor).try_insert(Slain);
        }
        let place = transforms.get(anchor).map(|at| at.translation());
        let world = place.unwrap_or_default();
        let own = player.contains(anchor);
        for amount in damage {
            popups.write(DamagePopup {
                anchor,
                world,
                delay: 0.0,
                amount: *amount,
                critical: false,
                blocked: false,
                resisted: false,
                killing_blow: *killing_blow,
                set: HitcountSet::Part { own },
                knockdown: None,
                blow: None,
            });
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::error_text::refusals_told;
    use crate::plugins::net::entities::NetworkEntitiesPlugin;
    use packets::agent::prelude::{
        DamageValue, PerEntityDamage, SkillPartDamage, LIFE_STATE_ALIVE, LIFE_STATE_DEAD,
        STATE_KIND_LIFE,
    };

    /// A player at `player_x` engaged with a target at [`TARGET_X`] on +X.
    fn gap_app(weapon: EquippedWeapon, stop_range: Option<f32>, player_x: f32) -> App {
        let mut app = App::new();
        app.init_resource::<PlayerCommands>()
            .insert_resource(weapon)
            .add_systems(Update, close_attack_gap);
        let target = app
            .world_mut()
            .spawn(Transform::from_xyz(TARGET_X, 0.0, 0.0))
            .id();
        app.world_mut()
            .spawn((Player, Transform::from_xyz(player_x, 0.0, 0.0)));
        app.insert_resource(ActiveAttack {
            target: Some(target),
            stop_range,
        });
        app
    }

    const TARGET_X: f32 = 300.0;

    /// Where the queued walk ends up, as a distance from the target.
    fn standoff(app: &App) -> Option<f32> {
        let destination = app
            .world()
            .resource::<PlayerCommands>()
            .move_destination()?;
        Some(
            Vec3::new(TARGET_X, 0.0, 0.0)
                .xz()
                .distance(destination.xz()),
        )
    }

    /// A refusal ends the engagement if the server attacks nobody, and leaves the
    /// one alone that still runs there.
    #[test]
    fn a_refused_attack_is_not_run_after() {
        let mut app = gap_app(EquippedWeapon::default(), None, 0.0);
        app.add_message::<ObjectActionResponse>()
            .add_systems(Update, on_object_action_response);
        let mut runs_after_refusal = |queue_len| {
            let refused = ObjectActionResponse::Failed {
                queue_len,
                error: 0x4004,
            };
            app.world_mut().write_message(refused);
            app.update();
            standoff(&app).is_some()
        };

        assert!(runs_after_refusal(1));
        assert!(!runs_after_refusal(0));
    }

    /// A click into the hole of a fallen gate meets the gate. Nobody attacks it, so nobody runs
    /// to it.
    #[test]
    fn nobody_runs_to_a_fallen_gate() {
        for (hp, runs) in [(1, true), (0, false)] {
            let mut app = gap_app(EquippedWeapon::default(), None, 0.0);
            let gate = app.world().resource::<ActiveAttack>().target.unwrap();
            let vitals = EntityVitals { hp, max_hp: 1 };
            app.world_mut().entity_mut(gate).insert(vitals);
            app.update();
            assert_eq!(standoff(&app).is_some(), runs);
        }
    }

    /// The reported defect: with a bow the gap-close walked the *rendered*
    /// player to the melee fallback (16) while the server kept the real
    /// character at bow reach, so the body ended up beside the monster and the
    /// monster chased a position ~145 units behind it.
    #[test]
    fn a_bow_engagement_stops_at_the_weapons_reach() {
        let mut app = gap_app(
            EquippedWeapon {
                class: Some(6),
                reach: Some(180.0),
                ..default()
            },
            None,
            0.0,
        );
        app.update();

        let standoff = standoff(&app).expect("the gap-close queues a walk");
        assert!(
            (standoff - 180.0).abs() < 0.01,
            "walked to {standoff} from the target, expected the bow's 180"
        );
    }

    /// Empty hands (or itemdata still loading) keep the old behaviour exactly.
    #[test]
    fn an_unknown_weapon_still_closes_to_the_melee_fallback() {
        let mut app = gap_app(EquippedWeapon::default(), None, 0.0);
        app.update();

        let standoff = standoff(&app).expect("the gap-close queues a walk");
        assert!(
            (standoff - ATTACK_GAP_STOP).abs() < 0.01,
            "walked to {standoff}"
        );
    }

    /// A skill's authored col-21 range outranks the weapon it is cast with.
    #[test]
    fn an_authored_skill_range_overrides_the_weapon() {
        let mut app = gap_app(
            EquippedWeapon {
                class: Some(6),
                reach: Some(180.0),
                ..default()
            },
            Some(200.0),
            0.0,
        );
        app.update();

        let standoff = standoff(&app).expect("the gap-close queues a walk");
        assert!((standoff - 200.0).abs() < 0.01, "walked to {standoff}");
    }

    /// The other half of the symptom: already inside bow reach, the character
    /// must stand and shoot rather than close any further.
    #[test]
    fn a_bow_engagement_already_in_reach_queues_no_walk() {
        // 100 units out — comfortably inside the bow's reach
        let mut app = gap_app(
            EquippedWeapon {
                class: Some(6),
                reach: Some(180.0),
                ..default()
            },
            None,
            TARGET_X - 100.0,
        );
        app.update();

        assert_eq!(
            standoff(&app),
            None,
            "a character already in range must not walk closer"
        );
    }

    fn death_of(uid: u32) -> EntityStateUpdate {
        EntityStateUpdate {
            unique_id: uid,
            kind: STATE_KIND_LIFE,
            value: LIFE_STATE_DEAD,
            unk_u8_00: None,
        }
    }

    fn race_app() -> App {
        let mut app = App::new();
        app.init_resource::<NetworkEntities>()
            .init_resource::<PlayerDeath>()
            .add_message::<EntityStateUpdate>()
            .add_message::<EntityDied>()
            .add_systems(Update, on_entity_state_update);
        app
    }

    fn deaths_seen(app: &mut App) -> usize {
        app.world_mut()
            .resource_mut::<Messages<EntityDied>>()
            .drain()
            .count()
    }

    /// The defect: a `/zoe2` monster's life→dead lands 38 ms after its spawn
    /// record — inside the window where the uid is not in `NetworkEntities`
    /// yet, because the spawn is a deferred command. Dropping it left a
    /// monster that was never marked `Dying`, so it kept its hover and its
    /// pickable meshes and was still selectable as a corpse.
    #[test]
    fn a_death_that_beats_its_spawn_is_applied_once_the_entity_arrives() {
        let mut app = race_app();

        // the death arrives first, for a uid nothing has spawned
        app.world_mut().write_message(death_of(99));
        app.update();
        assert_eq!(deaths_seen(&mut app), 0, "nothing to kill yet");

        // ...then the spawn command lands and registers the uid
        app.world_mut().spawn(NetworkId(99));
        app.update();
        assert_eq!(
            deaths_seen(&mut app),
            1,
            "the held death was never delivered"
        );

        // and it is delivered exactly once
        app.update();
        assert_eq!(deaths_seen(&mut app), 0, "the death fired twice");
    }

    /// The other half: a uid that never appears must not be retried forever.
    /// An entity can leave range between the two packets.
    #[test]
    fn a_death_for_an_entity_that_never_spawns_is_given_up_on() {
        let mut app = race_app();
        app.world_mut().write_message(death_of(1234));

        for _ in 0..(STATE_UPDATE_RETRY_FRAMES as usize + 2) {
            app.update();
        }
        // it expired rather than lingering: a late spawn finds nothing waiting
        app.world_mut().spawn(NetworkId(1234));
        app.update();
        assert_eq!(deaths_seen(&mut app), 0, "an expired death still fired");
    }

    /// A death for an entity that IS registered still works the direct way —
    /// the retry must not have turned the common path into a one-frame delay.
    #[test]
    fn a_death_for_a_spawned_entity_lands_the_same_frame() {
        let mut app = race_app();
        app.world_mut().spawn(NetworkId(7));
        app.update();
        deaths_seen(&mut app);

        app.world_mut().write_message(death_of(7));
        app.update();
        assert_eq!(deaths_seen(&mut app), 1);
    }

    /// A dead monster is a corpse and nobody has it selected any more. A dead player
    /// lies there, selected as before, until it is told to live.
    #[test]
    fn a_dead_player_lies_there_until_it_is_raised() {
        let mut app = race_app();
        app.init_resource::<SelectedEntity>()
            .init_resource::<ActiveAttack>()
            .init_resource::<action_slot::ActionSlot>()
            .add_systems(Update, handle_entity_death.after(on_entity_state_update));
        for (uid, kind, lies) in [
            (7, RemoteEntity::Player, true),
            (8, RemoteEntity::Monster, false),
        ] {
            let entity = app.world_mut().spawn((NetworkId(uid), kind, Slain)).id();
            app.world_mut().resource_mut::<SelectedEntity>().0 = Some(entity);
            app.world_mut().write_message(death_of(uid));
            app.update();
            let selected = app.world().resource::<SelectedEntity>().0 == Some(entity);
            let it = app.world().entity(entity);
            let is = (selected, it.contains::<Fallen>(), it.contains::<Dying>());
            assert_eq!(is, (lies, lies, !lies), "uid {uid}");
        }

        app.world_mut().write_message(EntityStateUpdate {
            value: LIFE_STATE_ALIVE,
            ..death_of(7)
        });
        app.update();
        let player = app.world().resource::<NetworkEntities>().get(7).unwrap();
        let it = app.world().entity(player);
        assert!(!it.contains::<Fallen>() && !it.contains::<Slain>());
    }

    /// Stands in for the spawn consumers (`game_scene::on_single_spawn` and
    /// `on_group_spawn`): a spawn record read becomes an entity through
    /// deferred `Commands`, which is all that matters here.
    #[derive(Message)]
    struct Appears(u32);

    fn spawn_what_appears(mut appears: MessageReader<Appears>, mut commands: Commands) {
        for Appears(uid) in appears.read() {
            commands.spawn(NetworkId(*uid));
        }
    }

    /// The two damage consumers as `CombatPlugin` registers them
    /// (`VitalsSet::Predicted`, behind the real `NetworkEntitiesPlugin`), beside
    /// the stand-in spawn consumer. Nothing in the game orders the two against
    /// each other, and which runs first is not for a test to lean on: the
    /// single-threaded executor keeps insertion order, the multi-threaded one
    /// does not. So the stand-in is pinned to run before or after them, without
    /// a sync point either way (`*_ignore_deferred`), and each test runs both.
    fn damage_app(spawner_first: bool) -> App {
        let mut app = App::new();
        app.add_plugins(NetworkEntitiesPlugin)
            .init_resource::<Time>()
            .init_resource::<PlayerVitals>()
            .init_resource::<ActiveAttack>()
            .init_resource::<CastInstances>()
            .init_resource::<SkillCooldowns>()
            .init_resource::<SkillSwingTimings>()
            .init_resource::<RunningSwings>()
            .init_resource::<crate::plugins::skills::cast::PredictedCasts>()
            .init_resource::<crate::plugins::skills::cast::PendingSwings>()
            .init_resource::<crate::plugins::textdata::Tables>()
            .add_message::<Appears>()
            .add_message::<ObjectActionUpdate>()
            .add_message::<SkillEnd>()
            .add_message::<LocalAttackLanded>()
            .add_message::<LocalCastEnded>()
            .add_message::<DamagePopup>()
            .add_message::<crate::plugins::skills::cast::CancelSwing>()
            .add_systems(
                Update,
                (on_object_action_update, on_skill_end).in_set(VitalsSet::Predicted),
            );
        if spawner_first {
            app.add_systems(
                Update,
                spawn_what_appears.before_ignore_deferred(VitalsSet::Predicted),
            );
        } else {
            app.add_systems(
                Update,
                spawn_what_appears.after_ignore_deferred(VitalsSet::Predicted),
            );
        }
        app
    }

    /// The uid in the playtest's log line (`target 8195`).
    const MONSTER: u32 = 8195;

    fn hit_on(target: u32, amount: u32) -> DamageContent {
        DamageContent {
            instance_count: 1,
            entities: vec![PerEntityDamage {
                target,
                hits: vec![SkillPartDamage::hit(DamageValue {
                    kind: DamageValue::KIND_NORMAL,
                    amount,
                })],
            }],
        }
    }

    /// A basic attack by somebody the index does not know: with no body to
    /// swing, its numbers go out at once instead of queueing in `PendingSwings`
    /// — the same `queue_damage_popups` output either way.
    fn swing_on(target: u32, amount: u32) -> ObjectActionUpdate {
        ObjectActionUpdate::Success {
            unknown: 0x3000,
            skill_id: 1,
            source: 42,
            instance: 7,
            target,
            kind: ActionKind::Attack {
                damage: Some(hit_on(target, amount)),
            },
        }
    }

    fn cast_end_on(target: u32, amount: u32) -> SkillEnd {
        SkillEnd::Success {
            instance: 7,
            target,
            kind: ActionKind::Attack {
                damage: Some(hit_on(target, amount)),
            },
        }
    }

    /// The `(amount, anchor)` of every popup raised so far.
    fn popups_raised(app: &mut App) -> Vec<(u32, Entity)> {
        app.world_mut()
            .resource_mut::<Messages<DamagePopup>>()
            .drain()
            .map(|popup| (popup.amount, popup.anchor))
            .collect()
    }

    /// The number of a burning monster or character is one of the ailments' own, so
    /// that it gets the colour for either and no flinch.
    #[test]
    fn what_an_ailment_takes_pops_as_a_number_of_its_own() {
        for (kind, on_monster) in [(RemoteEntity::Monster, true), (RemoteEntity::Player, false)] {
            let mut app = damage_app(true);
            app.add_message::<AilmentDamage>()
                .add_systems(Update, on_ailment_damage);
            let burning = app.world_mut().spawn((NetworkId(MONSTER), kind)).id();
            app.world_mut().write_message(AilmentDamage {
                unique_id: MONSTER,
                damage: 24,
            });
            app.update();
            let mut raised = app.world_mut().resource_mut::<Messages<DamagePopup>>();
            let raised = raised.drain().map(|p| (p.amount, p.anchor, p.set));
            let raised: Vec<_> = raised.collect();
            assert_eq!(raised, [(24, burning, HitcountSet::Ailment { on_monster })]);
        }
    }

    /// The hit that breaks a wall says BLOCK over its holder, who neither loses HP nor dies.
    #[test]
    fn a_wall_that_breaks_costs_its_holder_nothing() {
        let mut app = damage_app(true);
        let foe = (NetworkId(MONSTER), EntityVitals::full(100));
        let foe = app.world_mut().spawn(foe).id();
        let mut damage = hit_on(MONSTER, 42);
        let hit = &mut damage.entities[0].hits[0];
        let value = hit.value().expect("it deals damage");
        *hit = SkillPartDamage {
            killing_blow: true,
            effect: HitEffect::Walled {
                value,
                left: 0,
                holds: 824,
            },
        };
        let mut swing = swing_on(MONSTER, 0);
        if let ObjectActionUpdate::Success { kind, .. } = &mut swing {
            *kind = ActionKind::Attack {
                damage: Some(damage),
            };
        }
        app.world_mut().write_message(swing);
        app.update();
        let mut raised = app.world_mut().resource_mut::<Messages<DamagePopup>>();
        let raised: Vec<_> = raised.drain().map(|p| (p.anchor, p.blocked)).collect();
        assert_eq!(raised, [(foe, true)]);
        let holder = app.world().entity(foe);
        assert_eq!(holder.get::<EntityVitals>().map(|v| v.hp), Some(100));
        assert!(!holder.contains::<Slain>());
    }

    /// Who takes a part of two hits on another gets a number for each, the player its own, and
    /// so does who a bomb goes off on.
    #[test]
    fn a_part_of_the_hits_on_another_pops_over_who_takes_it() {
        let mut app = damage_app(true);
        app.add_message::<SkillEvent>()
            .add_systems(Update, on_part_taken);
        let player = app.world_mut().spawn((NetworkId(5), Player)).id();
        let other = app.world_mut().spawn(NetworkId(6)).id();
        for (target, damage) in [(5, vec![30, 31]), (6, vec![12])] {
            app.world_mut().write_message(SkillEvent::Damage {
                ref_skill_id: 1,
                killing_blow: false,
                target,
                damage,
            });
        }
        app.world_mut().write_message(SkillEvent::Explosion {
            killing_blow: false,
            target: 6,
            damage: 60,
        });
        app.update();
        let mut raised = app.world_mut().resource_mut::<Messages<DamagePopup>>();
        let raised = raised.drain().map(|p| (p.amount, p.anchor, p.set));
        let raised: Vec<_> = raised.collect();
        let [mine, theirs] = [true, false].map(|own| HitcountSet::Part { own });
        let parts = [
            (30, player, mine),
            (31, player, mine),
            (12, other, theirs),
            (60, other, theirs),
        ];
        assert_eq!(raised, parts);
    }

    /// Each hit of a curse pops its number over who has it, and takes it off their HP. That of a
    /// trap does too, whose nobody can tell.
    #[test]
    fn a_turn_of_a_curse_and_a_trap_pop_their_numbers() {
        let mut app = damage_app(true);
        app.add_message::<SkillEvent>().add_systems(Update, on_turn);
        app.world_mut().spawn((NetworkId(5), Player));
        let foe = (NetworkId(6), EntityVitals::full(100));
        let foe = app.world_mut().spawn(foe).id();
        app.world_mut().write_message(SkillEvent::Pulse {
            source: 5,
            ref_skill_id: 10661,
            damage: hit_on(6, 30),
        });
        app.world_mut().write_message(SkillEvent::Object {
            object: 7,
            damage: hit_on(6, 20),
        });
        app.update();
        let mut raised = app.world_mut().resource_mut::<Messages<DamagePopup>>();
        let raised = raised.drain().map(|p| (p.amount, p.anchor, p.set));
        assert!(raised.eq([(30, foe, HitcountSet::Dealt), (20, foe, HitcountSet::Other)]));
        let left = app.world().get::<EntityVitals>(foe).map(|v| v.hp);
        assert_eq!(left, Some(50));
    }

    /// The defect: a monster comes into view and is hit in the same read. Its
    /// spawn is a deferred command, so the index cannot see it while the
    /// damage system runs, and the hit's number was dropped ("damage popup
    /// dropped, target 8195 not in the network index yet").
    #[test]
    fn a_hit_on_a_monster_that_appears_in_its_own_tick_still_pops_its_number() {
        for spawner_first in [true, false] {
            let mut app = damage_app(spawner_first);
            app.world_mut().write_message(Appears(MONSTER));
            app.world_mut().write_message(swing_on(MONSTER, 42));
            app.update();
            app.update();

            let monster = app
                .world()
                .resource::<NetworkEntities>()
                .get(MONSTER)
                .expect("the spawn applied");
            assert_eq!(
                popups_raised(&mut app),
                [(42, monster)],
                "a hit on a monster that appears in its own tick lost its number \
                 (spawn consumer first: {spawner_first})"
            );
        }
    }

    /// The same race on the other road: a targeted skill's damage rides the
    /// 0xB071 cast end, which `on_skill_end` reads.
    #[test]
    fn a_cast_end_on_a_monster_that_appears_in_its_own_tick_still_pops_its_number() {
        for spawner_first in [true, false] {
            let mut app = damage_app(spawner_first);
            app.world_mut().write_message(Appears(MONSTER));
            app.world_mut().write_message(cast_end_on(MONSTER, 42));
            app.update();
            app.update();

            let monster = app
                .world()
                .resource::<NetworkEntities>()
                .get(MONSTER)
                .expect("the spawn applied");
            assert_eq!(
                popups_raised(&mut app),
                [(42, monster)],
                "a cast end on a monster that appears in its own tick lost its number \
                 (spawn consumer first: {spawner_first})"
            );
        }
    }

    /// The wait is bounded: a uid that never spawns (no characterdata row, say)
    /// costs its update [`STATE_UPDATE_RETRY_FRAMES`] frames, then the update
    /// goes through and the number it cannot anchor is dropped.
    #[test]
    fn a_hit_on_an_entity_that_never_appears_is_given_up_on() {
        let mut app = damage_app(true);
        app.world_mut().write_message(swing_on(MONSTER, 42));
        for _ in 0..(STATE_UPDATE_RETRY_FRAMES as usize + 2) {
            app.update();
        }
        assert!(popups_raised(&mut app).is_empty(), "nothing to anchor to");

        // it expired rather than lingering: a late spawn finds nothing waiting
        app.world_mut().write_message(Appears(MONSTER));
        app.update();
        app.update();
        assert!(
            popups_raised(&mut app).is_empty(),
            "an expired hit popped when its target finally appeared"
        );
    }

    /// The wait is for the unknown only: a target already in the index pops in
    /// the frame its hit arrives, not one later, be it the hit of a charge.
    #[test]
    fn a_hit_on_a_monster_already_in_view_pops_in_its_own_frame() {
        let mut app = damage_app(true);
        app.world_mut().write_message(Appears(MONSTER));
        app.update();

        let swing = swing_on(MONSTER, 42);
        let mut charge = swing.clone();
        if let ObjectActionUpdate::Success { kind, .. } = &mut charge {
            let to = packets::agent::ingame::HitPosition {
                region: 25000,
                x: 0,
                y: 0,
                z: 0,
            };
            *kind = ActionKind::Leap {
                to,
                runs: true,
                damage: kind.damage().cloned(),
            };
        }
        for hit in [swing, charge] {
            app.world_mut().write_message(hit);
            app.update();
            assert_eq!(
                popups_raised(&mut app).len(),
                1,
                "a hit on a known monster waited for a later frame"
            );
        }
    }

    /// A monster whose blow goes ahead looks the way the server says, and no longer after whom it
    /// was after.
    #[test]
    fn a_blow_that_goes_ahead_holds_the_look() {
        let mut app = damage_app(true);
        app.world_mut().write_message(Appears(MONSTER));
        app.update();
        let mut begins = swing_on(MONSTER, 0);
        if let ObjectActionUpdate::Success { source, kind, .. } = &mut begins {
            (*source, *kind) = (MONSTER, ActionKind::Ahead { angle: 1.0 });
        }
        let body = app.world().resource::<NetworkEntities>().get(MONSTER);
        let body = body.expect("it has appeared");
        let after = (FaceTarget(body), Transform::default());
        app.world_mut().entity_mut(body).insert(after);
        app.world_mut().write_message(begins);
        app.update();
        let body = app.world().entity(body);
        assert!(!body.contains::<FaceTarget>());
        assert_eq!(body.get::<Transform>().unwrap().rotation, facing(1.0));
    }

    /// Who broke a gate turns to its remains no more: with its back to them it stays so.
    #[test]
    fn nobody_looks_at_a_gate_that_is_down() {
        let looks_at_it = |hp| {
            let mut app = App::new();
            app.init_resource::<Time>()
                .init_resource::<PlayerCommands>()
                .add_systems(Update, face_attack_targets);
            let world = app.world_mut();
            let vitals = EntityVitals { hp, max_hp: 1000 };
            let gate = world.spawn((vitals, GlobalTransform::from_xyz(0.0, 0.0, 9.0)));
            let after = (FaceTarget(gate.id()), Transform::default());
            let who = world.spawn(after).id();
            app.update();
            app.world().entity(who).contains::<FaceTarget>()
        };
        assert!(looks_at_it(1));
        assert!(!looks_at_it(0));
    }

    /// `residual_delay` should hand back the wait still remaining until the
    /// swing's own hit keytime, not the raw keytime itself — a popup arriving
    /// after the swing already started must not be re-delayed from zero.
    #[test]
    fn residual_delay_counts_down_from_the_swing_start_not_from_now() {
        let timing = SwingTiming {
            started_at: 10.0,
            charge_secs: 0.5,
            hit_times: vec![0.2, 0.6],
            flight_secs: 0.0,
        };
        // hit #0 lands at 10.0 + 0.5 + 0.2 = 10.7; asked 0.1s into the swing
        assert_eq!(residual_delay(&timing, 0, 10.1), 0.6);
        // hit #1 lands at 11.1; asked right at that instant
        assert!((residual_delay(&timing, 1, 11.1) - 0.0).abs() < f32::EPSILON);
    }

    /// A popup for a hit whose moment has already passed (a late packet, or a
    /// timing re-based to a claimed prediction's echo) clamps to an immediate
    /// pop rather than going negative.
    #[test]
    fn residual_delay_clamps_to_zero_once_the_hit_already_landed() {
        let timing = SwingTiming {
            started_at: 0.0,
            charge_secs: 0.0,
            hit_times: vec![0.1],
            flight_secs: 0.0,
        };
        assert_eq!(residual_delay(&timing, 0, 5.0), 0.0);
    }

    /// A hit index past the end of the swing's known keytimes (a multi-hit
    /// packet against a clip with fewer authored hit events) staggers past
    /// the last one instead of panicking or defaulting to an immediate pop.
    #[test]
    fn residual_delay_falls_back_to_the_last_known_keytime() {
        let timing = SwingTiming {
            started_at: 0.0,
            charge_secs: 0.0,
            hit_times: vec![0.3],
            flight_secs: 0.0,
        };
        // index 5 has no matching keytime — falls back to the last one (0.3)
        assert_eq!(residual_delay(&timing, 5, 0.0), 0.3);
    }

    /// `SkillSwingTimings::claim` moves a click-prediction's timing (filed
    /// under its skill id, before any server instance existed) over to the
    /// instance id the server names for it, so the echo path can look it up.
    #[test]
    fn claiming_a_prediction_makes_it_findable_by_instance() {
        let mut timings = SkillSwingTimings::default();
        let timing = SwingTiming {
            started_at: 1.0,
            charge_secs: 0.2,
            hit_times: vec![0.1],
            flight_secs: 0.0,
        };
        timings.record_predicted(42, timing);
        assert!(timings.get(99).is_none(), "not claimed yet");

        timings.claim(42, 99);
        assert!(
            timings.get(99).is_some(),
            "claim should file it by instance"
        );

        // claiming again (e.g. a stray duplicate) is a no-op, not a panic
        timings.claim(42, 100);
        assert!(timings.get(100).is_none());
    }

    /// The two packets of one refused action make one text: 0xB070's reason.
    #[test]
    fn a_refused_action_is_told_once() {
        let mut app = App::new();
        app.add_message::<ObjectActionUpdate>()
            .add_message::<ObjectActionResponse>()
            .add_message::<Refusal>()
            .add_systems(Update, tell_refused_actions);
        app.world_mut()
            .write_message(ObjectActionUpdate::Failure { error: 0x3004 });
        app.world_mut().write_message(ObjectActionResponse::Failed {
            queue_len: 0,
            error: 0x4004,
        });
        app.update();

        let mut told = refusals_told(&mut app);
        told.retain(|refusal| refusal.row().is_some());
        assert_eq!(told, [Refusal::SkillUse(0x3004)]);
    }
}
