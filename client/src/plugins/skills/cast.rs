//! The skill-cast pipeline and its offline/online split.
//!
//! Idea: the underbar (and later the world click paths) only emit
//! [`CastRequest`]s. With a live agent connection the request becomes the
//! same experimental 0x7074 CastSkill packet as before — the server then
//! drives presentation through 0xB070. In the offline Skills test scene the
//! [`LocalCombat`] resource is present instead and [`dispatch_casts`] runs
//! the whole loop locally: validate against the [`SkillBook`] + skilldata
//! target rules, resolve the skill's shot animation from skilleffect.txt
//! ([`SkillSwing`] → played one-shot by the player plugin, which reports the
//! clip's combat-hit keytimes back as [`SkillSwingStarted`], by which
//! [`super::show`] times all that is seen of it), schedule flat per-hit damage
//! ([`PendingHits`]), and apply self-buffs/status effects.

use bevy::prelude::*;

use packets::agent::prelude::CharacterFinished;

use crate::assets::efp::JMXVEFF;
use crate::assets::textdata::skilldata::SkillDataRow;
use crate::assets::textdata::skilleffect::{
    slot_to_anim_type, EffectPhase, SkillAniSet, SkillEmission, SkillEntry,
};
use crate::plugins::combat::action_slot::{Action, ActionRefused, ActionSlot};
use crate::plugins::combat::leap::is_leap;
use crate::plugins::combat::{
    ActiveAttack, AttackOrder, FaceTarget, HitcountSet, QueuedPopup, TimedEffect,
};
use crate::plugins::effects::spawn::DelayedEffect;
use crate::plugins::effects::OneShotEffect;
use crate::plugins::error_text::{
    Refusal, SKILL_NOT_ENOUGH_HP, SKILL_NOT_ENOUGH_MP, SKILL_NO_TARGET, SKILL_WRONG_WEAPON,
};
use crate::plugins::foes::Foes;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::net::entities::{EntityVitals, RemoteEntity};
use crate::plugins::net::news::{News, NewsTeller};
use crate::plugins::player::motion_lock::HeldMoveOrder;
use crate::plugins::player::shapes::Turning;
use crate::plugins::player::Player;
use crate::plugins::skills::book::SkillBook;
use crate::plugins::skills::status::{apply_status_effects, IncapacitatedFilter};
use crate::plugins::skills::{EquippedWeapon, LocalCombat};
use crate::plugins::textdata::{ClientSkillData, ClientSkillEffects, Tables};
use rand::seq::IndexedRandom;

/// Ask to cast a skill (by skilldata id) at an optional target entity.
/// Emitted by the underbar; consumed by [`dispatch_casts`].
#[derive(Message)]
pub struct CastRequest {
    pub skill_id: u32,
    pub target: Option<Entity>,
}

/// A locally simulated cast ready for presentation: the player plugin plays
/// the charge (ready) then shot clip on `owner`'s body wrapper and reports
/// back via [`SkillSwingStarted`].
#[derive(Message)]
pub struct SkillSwing {
    pub owner: Entity,
    /// Ref skill id of the cast, when the writer knows it — lets consumers
    /// resolve the EXACT skilldata row (a codename scan lands on an
    /// arbitrary level of the group).
    pub skill_id: Option<u32>,
    /// skilleffect codename (skilldata `basic_group`) for the effect lookup.
    pub codename: String,
    /// Animation group of the aniset (lowercased to match .bsr group names);
    /// `None` falls back to the wrapper's own group.
    pub anim_group: Option<String>,
    /// Charge (ready) animation type id, held during `preparing_secs`; `None`
    /// skips straight to the wait pose (or the shot, if that's absent too).
    pub ready_anim_type: Option<u32>,
    /// Wait/casting animation type id (skilleffect `AniWait`, col 8), held
    /// during the charge's second sub-phase (`charge_secs - preparing_secs`);
    /// `None` leaves whatever's already showing (the ready pose, or nothing)
    /// alone for that span rather than clearing it.
    pub wait_anim_type: Option<u32>,
    /// Shot animation type id; `None` falls back to basic-attack cycling.
    pub anim_type: Option<u32>,
    /// An ordinary blow. The next one ends its clip, and so does setting off.
    pub blow: bool,
    /// Whether it waited behind a cast ([`PendingSwings`]). Who is on the way by then does
    /// not strike any more, and only the numbers of the blow are left.
    pub waited: bool,
    /// Wind-up before the shot fires, in seconds (skilldata preparing +
    /// casting time) — the charge phase plays the ready clip then the wait
    /// clip (each held for its own authored sub-duration) + READY
    /// emissions throughout, then the shot lands. Without a wait clip the
    /// casting time is in the shot clip itself (see `wind_up`).
    pub charge_secs: f32,
    /// The `preparing_secs` (skilldata col 11) portion of `charge_secs` —
    /// the ready pose's own duration; the remainder (`charge_secs -
    /// preparing_secs`) is the wait pose's.
    pub preparing_secs: f32,
    /// Authored projectile speed in world units/sec (skilldata col 16,
    /// Action_FlyingSpeed); `None` = the fixed presentation fallback.
    pub flying_speed: Option<f32>,
    /// Damage template: every combat-hit keytime of the resolved clip lands
    /// one hit of `per_hit` on `target` (popup + HP decrement). Offline local
    /// simulation only — the flat per-hit amount comes from [`LocalCombat`],
    /// not a server packet.
    pub damage: Option<SwingDamage>,
    /// The cast's victim, on EVERY path — deliberately independent of
    /// [`Self::damage`], which only the offline sim populates.
    ///
    /// This is what [`super::show`] needs: every target-directed
    /// emission (`AT_MOV_*` projectiles, `AT_TARGET`/`AT_TARGET_F`/
    /// `AT_DMG_POS` impacts, the aniset `DamageEfp`) is gated on knowing where
    /// the victim is. Deriving it from `damage` meant online casts — where
    /// `damage` is always `None` because the numbers ride
    /// [`Self::popups`] — silently dropped all of them, so no skill projectile
    /// or impact effect had ever played online (bows included).
    pub target: Option<Entity>,
    /// Real server-computed damage popups (`combat::queue_damage_popups`),
    /// released once this swing's clip resolves its combat-hit keytimes —
    /// each `hit_index` picks the matching keytime. Online path only;
    /// empty for offline sim and for the click-predicted swing (whose real
    /// damage hasn't arrived yet — see [`SkillSwingTimings`]).
    pub popups: Vec<QueuedPopup>,
    /// The server's cast-instance id (0xB070 `instance`), when this swing is
    /// driven by a real packet — `None` for the offline sim and for the
    /// click-predicted swing, which fires before the server names one.
    /// Threaded into [`SkillSwingStarted`] so [`SkillSwingTimings`] can
    /// correlate a later 0xB071's deferred damage back to this swing's
    /// resolved timing.
    pub instance: Option<u32>,
}

#[derive(Clone, Copy)]
pub struct SwingDamage {
    pub target: Entity,
    pub per_hit: u32,
    pub set: HitcountSet,
}

/// The cast started on `wrapper`: the charge duration before the shot, and
/// the shot clip's combat-hit keytimes (seconds into the shot clip). READY
/// emissions fire at charge start, SHOT emissions at `charge_secs` + keytime.
#[derive(Message)]
pub struct SkillSwingStarted {
    pub owner: Entity,
    pub wrapper: Entity,
    /// Ref skill id carried over from the [`SkillSwing`], when known.
    pub skill_id: Option<u32>,
    pub codename: String,
    /// The type of its shot clip, carried over from the [`SkillSwing`]. The cuts of an ordinary
    /// blow lie by it.
    pub anim_type: Option<u32>,
    pub charge_secs: f32,
    pub hit_times: Vec<f32>,
    /// The played clip's own length, so [`RunningSwings`] knows when the body
    /// is free again. `0.0` when no clip played (an imbue, or a group missing
    /// the shot animation).
    pub duration_secs: f32,
    /// Whether the skill has a loop to wait in before it goes off.
    pub waits: bool,
    /// The offensive cast's victim (target-anchored and projectile
    /// emissions need it).
    pub target: Option<Entity>,
    /// Authored projectile speed (skilldata col 16), carried over from the
    /// [`SkillSwing`].
    pub flying_speed: Option<f32>,
    /// Carried over from [`SkillSwing::instance`] — lets
    /// [`track_skill_swing_timing`] file this swing's resolved timing under
    /// the right key ([`SkillSwingTimings`]).
    pub instance: Option<u32>,
    /// The projectile's flight time at launch, if the cast flies one
    /// ([`projectile_flight_secs`]).
    pub flight_secs: f32,
}

/// A bone-parented effect whose WORLD orientation is held fixed at `rotation`
/// while its position rides the animated bone: [`orient_aimed_bone_effects`]
/// rewrites the local rotation each frame as inverse(parent affine linear) ×
/// desired, re-orthonormalized — the mirror-safe recipe of
/// `billboard_effect_nodes`.
#[derive(Component)]
pub struct AimedBoneEffect {
    pub rotation: Quat,
}

/// One scheduled damage application, released at its clip-synced moment.
pub struct PendingHit {
    pub target: Entity,
    pub amount: u32,
    /// `Time::elapsed_secs_f64` timestamp to apply at.
    pub at: f64,
}

/// Damage waiting for its visual hit moment (local simulation only).
#[derive(Resource, Default)]
pub struct PendingHits(pub Vec<PendingHit>);

/// Per-skill cooldowns (skilldata `ReuseDelay`), keyed by skill id →
/// ready-at timestamp. Local simulation only; the server owns this online.
#[derive(Resource, Default)]
pub struct SkillCooldowns(pub std::collections::HashMap<u32, f64>);

impl SkillCooldowns {
    pub fn ready(&self, skill_id: u32, now: f64) -> bool {
        self.0.get(&skill_id).is_none_or(|&at| now >= at)
    }

    /// Seconds until `skill_id` is ready again (0 when it already is).
    pub fn remaining(&self, skill_id: u32, now: f64) -> f64 {
        self.0.get(&skill_id).map_or(0.0, |&at| (at - now).max(0.0))
    }
}

/// The next character has cooldowns of its own: the server tells of those that
/// outlive a visit ([`apply_cooldown_replay`]).
pub fn forget_cooldowns(mut cooldowns: ResMut<SkillCooldowns>) {
    cooldowns.0.clear();
}

/// How early a press may land before its skill's cooldown ends and still be
/// honoured instead of dropped.
///
/// **Stated deviation (ADR 0009).** Nothing records the original dropping or
/// keeping an early press; the rationale is feel. Players press as a cooldown
/// runs out, and a press 100 ms early used to vanish (logged, never sent), so
/// the skill had to be pressed again. 0.4 s covers the p90 send→ack round trip
/// in the captures (219 ms, see `combat::action_slot::ACK_TIMEOUT_SECS`) plus
/// the anticipation of a press timed to the sweep, and stays short enough that
/// a press made well before the cooldown is still refused.
pub const PRESS_QUEUE_WINDOW_SECS: f64 = 0.4;

/// A skill press made just before its cooldown ended, held until it ends.
///
/// One slot: a newer press of any skill replaces it (the player's latest
/// intent wins, the same rule as [`ActionSlot`]), and a ground click drops it.
#[derive(Resource, Default)]
pub struct QueuedPress(Option<HeldPress>);

struct HeldPress {
    skill_id: u32,
    target: Option<Entity>,
    fire_at: f64,
}

impl QueuedPress {
    /// Hold `skill_id` until `fire_at`.
    pub fn hold(&mut self, skill_id: u32, target: Option<Entity>, fire_at: f64) {
        self.0 = Some(HeldPress {
            skill_id,
            target,
            fire_at,
        });
    }

    /// Drop whatever is held.
    pub fn clear(&mut self) {
        self.0 = None;
    }

    /// The held press, once its time has come.
    fn take_due(&mut self, now: f64) -> Option<CastRequest> {
        if self.0.as_ref().is_some_and(|held| now >= held.fire_at) {
            self.0.take().map(|held| CastRequest {
                skill_id: held.skill_id,
                target: held.target,
            })
        } else {
            None
        }
    }
}

/// Re-issue a held press once its cooldown has run out, or drop it when the
/// player clicked the ground since (walking away cancels the intent, the same
/// as for the action slot).
pub fn release_queued_press(
    time: Res<Time>,
    mut queued: ResMut<QueuedPress>,
    moves: Option<Res<bevy::ecs::message::Messages<crate::plugins::player::PlayerMoveOrder>>>,
    mut move_cursor: Local<
        bevy::ecs::message::MessageCursor<crate::plugins::player::PlayerMoveOrder>,
    >,
    mut requests: MessageWriter<CastRequest>,
) {
    if moves.is_some_and(|m| move_cursor.read(&m).count() > 0) {
        queued.clear();
    }
    if let Some(request) = queued.take_due(time.elapsed_secs_f64()) {
        requests.write(request);
    }
}

/// How long an emission wrapper outlives its start moment before cleanup —
/// our effect runtime loops programs, so this is what makes one-shot cast
/// visuals actually end.
pub(super) const EMISSION_LINGER_SECS: f32 = 2.5;
/// Rough mid-body height of a character, in world units (SRO bodies are
/// ~18 tall) — where projectiles/target flashes anchor.
pub(super) const EFFECT_MID_HEIGHT: f32 = 9.0;

/// How long what a cast sends off flies until it is at a victim `distance` away, which is when
/// the cast hits. 0 if it sends nothing off.
pub fn projectile_flight_secs(entry: &SkillEntry, flying_speed: Option<f32>, distance: f32) -> f32 {
    let mut rows = entry.emissions.iter();
    let sent =
        rows.find(|row| row.phase == EffectPhase::Shot && row.act_type.starts_with("AT_MOV"));
    let own = sent.map(|row| (row.speed[0] + row.speed[1]) / 2.0);
    // `Action_FlyingSpeed` is 0 or 400 throughout: whether a skill sends something off, not how
    // fast.
    let mut speeds = [own, sent.and(flying_speed)].into_iter().flatten();
    let speed = speeds.find(|&speed| speed > 0.0);
    speed.map_or(0.0, |speed| distance / speed)
}

/// 0xB070 cast instances awaiting their 0xB071 end, for damage attribution
/// (this server delivers targeted skill damage in the 0xB071 tail). Entries
/// are removed by `on_skill_end` and pruned after [`CAST_INSTANCE_TTL_SECS`]
/// so unended casts can't leak.
#[derive(Resource, Default)]
pub struct CastInstances(pub std::collections::HashMap<u32, CastInstanceInfo>);

pub struct CastInstanceInfo {
    /// Unique id of the casting entity.
    pub source: u32,
    pub skill_id: u32,
    /// `Time::elapsed_secs_f64` when the 0xB070 arrived, for pruning.
    pub recorded_at: f64,
}

pub const CAST_INSTANCE_TTL_SECS: f64 = 30.0;

/// Whether the caster is already close enough to act on `target` right now.
///
/// This is the gate that keeps prediction honest. The server walks the
/// character into range before executing a cast (`combat::close_attack_gap`
/// mirrors the remainder locally), and vanilla plays the swing at *execution*,
/// not at the keypress. Predicting unconditionally would therefore animate a
/// full skill while the body is still sprinting at its victim.
///
/// An untargeted cast (a self-buff) has nothing to approach, so it is always in
/// range. A targeted one is measured against the same reach the gap-close uses,
/// so "close enough" means one thing in both systems.
pub fn within_cast_range(
    caster: Entity,
    target: Option<Entity>,
    reach: f32,
    transforms: &Query<&GlobalTransform>,
) -> bool {
    let Some(target) = target else {
        return true;
    };
    let (Ok(from), Ok(to)) = (transforms.get(caster), transforms.get(target)) else {
        // Not placed yet — let the server drive rather than guess.
        return false;
    };
    from.translation().distance(to.translation()) <= reach
}

/// How long a local prediction suppresses the server's own copy of the cast.
///
/// The window only has to cover the round trip: we predict *only* when already
/// inside the stop range, so the server has no approach walk to do first. Two
/// seconds is generous for that and still short enough that a genuine re-cast
/// of the same skill a moment later is presented rather than swallowed.
const PREDICTION_WINDOW_SECS: f64 = 2.0;

/// Casts already presented locally, so the server's announcement of the *same*
/// cast does not present them a second time.
///
/// Idea: with prediction on, one keypress produces two presentation triggers —
/// ours at the keypress and the server's 0xB070 a round trip later. Nothing
/// deduplicates `SkillSwing`, so the second one restarts the clip mid-swing,
/// re-arms the charge, spawns a *second* projectile and impact effect, and
/// re-fires every animation-keyed sound. This records what we already played so
/// `on_object_action_update` can drop its copy.
///
/// Keyed by skill id rather than by an instance id because the client has no
/// cast instance until the server names one — the id plus a short window is
/// the most specific key available at keypress time.
#[derive(Resource, Default)]
pub struct PredictedCasts {
    skills: std::collections::HashMap<u32, f64>,
}

impl PredictedCasts {
    /// Record that we have presented `skill_id` locally.
    pub fn record(&mut self, skill_id: u32, now: f64) {
        self.skills.insert(skill_id, now);
    }

    /// Whether the server's announcement of `skill_id` is the echo of a cast we
    /// already played. Consumes the record, so only the *first* announcement is
    /// suppressed and a genuine second cast still presents.
    pub fn claim_echo(&mut self, skill_id: u32, now: f64) -> bool {
        // Outside the window the prediction never got its answer (a refused cast, or a very
        // late packet), so the packet is a genuine presentation and must not be swallowed.
        let taken = self.skills.remove(&skill_id);
        taken.is_some_and(|at| now - at <= PREDICTION_WINDOW_SECS)
    }

    /// Forget a prediction whose cast the server refused, so the retry that
    /// follows presents normally instead of being mistaken for an echo.
    ///
    /// Returns whether there WAS a prediction — which is what tells the caller
    /// it may retract a swing. A refusal retracts the body's current clip, so
    /// doing that for a cast we never predicted cuts whatever else is playing:
    /// pressing a second skill mid-cast made the refusal land on the FIRST
    /// skill's animation.
    pub fn forget(&mut self, skill_id: u32) -> bool {
        self.skills.remove(&skill_id).is_some()
    }
}

/// One swing's resolved presentation timing: when it started and the
/// combat-hit keytimes (seconds into the shot clip) its damage lands on.
/// Recorded from [`SkillSwingStarted`] once the clip actually resolves — the
/// same data [`super::show`] already uses to time impact VFX, kept
/// here so damage popups can be timed to it too, even when the popup arrives
/// on a *later* packet than the one that started the swing.
#[derive(Clone)]
pub struct SwingTiming {
    /// `Time::elapsed_secs_f64` when this swing's [`SkillSwingStarted`] was
    /// recorded — an approximation of the true animation start, exact for a
    /// fresh server-driven swing and off by up to one round trip for a
    /// claimed prediction (see [`SkillSwingTimings::claim`]).
    pub started_at: f64,
    pub charge_secs: f32,
    pub hit_times: Vec<f32>,
    /// A projectile's flight from launch to the victim, added after each hit
    /// keytime: the hit lands when the projectile ARRIVES, not when it leaves
    /// ([`projectile_flight_secs`]). `0.0` for melee.
    pub flight_secs: f32,
}

/// Correlates a swing's resolved timing to a server cast-instance id, so a
/// popup arriving on a packet that carries no animation info of its own — the
/// echo of a click-predicted cast, or a 0xB071's deferred damage — can still
/// be delayed to the swing's real hit keytime instead of popping at packet
/// arrival (`combat::residual_delay`).
///
/// Two-stage like [`PredictedCasts`]: a click prediction has no instance id
/// yet, so its timing is filed under `predicted` (keyed by skill id) until
/// the server's 0xB070 names an instance and [`Self::claim`] moves it over.
/// A fresh server-driven swing (no local prediction) is recorded straight
/// into `by_instance`.
#[derive(Resource, Default)]
pub struct SkillSwingTimings {
    predicted: std::collections::HashMap<u32, SwingTiming>,
    by_instance: std::collections::HashMap<u32, SwingTiming>,
}

impl SkillSwingTimings {
    /// File a click-predicted swing's timing under its skill id, awaiting a
    /// server instance to claim it.
    pub fn record_predicted(&mut self, skill_id: u32, timing: SwingTiming) {
        self.predicted.insert(skill_id, timing);
    }

    /// File a fresh server-driven swing's timing directly under its instance.
    pub fn record_instance(&mut self, instance: u32, timing: SwingTiming) {
        self.by_instance.insert(instance, timing);
    }

    /// Move a predicted swing's timing (if any) under the instance id the
    /// server just named for it. A no-op when nothing was predicted for
    /// `skill_id` (the common non-predicted case).
    pub fn claim(&mut self, skill_id: u32, instance: u32) {
        if let Some(timing) = self.predicted.remove(&skill_id) {
            self.by_instance.insert(instance, timing);
        }
    }

    /// Look up a cast instance's resolved swing timing.
    pub fn get(&self, instance: u32) -> Option<&SwingTiming> {
        self.by_instance.get(&instance)
    }

    /// Drop entries older than [`CAST_INSTANCE_TTL_SECS`] — the same bound
    /// [`CastInstances`] prunes on, so an unclaimed prediction or an instance
    /// nothing ever ended for cannot leak.
    pub fn prune(&mut self, now: f64) {
        self.predicted
            .retain(|_, t| now - t.started_at < CAST_INSTANCE_TTL_SECS);
        self.by_instance
            .retain(|_, t| now - t.started_at < CAST_INSTANCE_TTL_SECS);
    }
}

/// Retract a presentation that turned out not to have happened: the body drops
/// back to stand and the cast's not-yet-started emissions are cancelled.
///
/// Written when the server REFUSES a cast we had already predicted at the
/// keypress. The prediction is a bet that the cast will execute; when the
/// refusal comes back, leaving the swing playing shows the player an attack
/// that never happened — which is exactly what a precondition-gated skill
/// (one needing a knocked-down target, say) looked like: a phantom swing, then
/// nothing. Consumed by `player::cancel_swings`.
///
/// Written as well when a cast comes to nothing on the way ([`BrokenCasts`]).
#[derive(Message)]
pub struct CancelSwing(pub Entity);

/// Stops the swing of a cast that the server broke off (0xB071 `02`), say because its target
/// died: the clip blends out within 0.2 s, what the caster held of the skill goes, and what was
/// yet to come of it does not `[F OpenVSRO, e404152d5]`.
#[derive(bevy::ecs::system::SystemParam)]
pub struct BrokenCasts<'w> {
    pending: ResMut<'w, PendingSwings>,
    running: ResMut<'w, RunningSwings>,
    cancels: MessageWriter<'w, CancelSwing>,
}

impl BrokenCasts<'_> {
    /// Stops the cast `instance` of `skill_id`, but nothing else that the caster does by now.
    pub fn stop(&mut self, instance: u32, caster: Entity, skill_id: u32, now: f64) {
        if !self.pending.forget(instance) && self.running.breaks_off(caster, skill_id, now) {
            self.cancels.write(CancelSwing(caster));
        }
    }
}

/// Server-driven swings waiting for the caster's current cast to finish.
///
/// **Chain/combo skills are server-driven online.** One `CastSkill` request
/// produces several 0xB070s with *consecutive* skill ids — the authored
/// `Basic_ChainCode` segments (`docs/formats/textdata-skilldata.md`) — and the
/// server sends them far faster than they play: in `packet_dump/0xb070.log`
/// segments 1 and 2 of a `CastSkill{6}` land in the SAME millisecond and
/// segment 3 half a second later, while each segment's own animation window
/// (charge + `Action_ActionDuration`) is several hundred ms.
///
/// Presenting each on arrival therefore cut the previous swing off at frame 0 —
/// the "the animation restarts half a second in" report. Each segment is a
/// real swing that should play, so they are queued here and released one at a
/// time instead of being dropped or deduplicated.
///
/// The damage popups ride their own segment's [`SkillSwing`] (see
/// [`SkillSwing::popups`]), so holding a segment holds its numbers with it —
/// they still land on the hit keytime of the swing that produced them.
///
/// The ordinary blows queue here as well: the server strikes on the moment a chain ends,
/// while its clip still plays.
#[derive(Resource, Default)]
pub struct PendingSwings {
    /// Per caster: the queued swings, and when the one in flight frees the
    /// body (`Time::elapsed_secs_f64`).
    casters: std::collections::HashMap<Entity, CasterQueue>,
}

/// Anti-stall bound: how long a queued swing may wait for the body to free up
/// before it is released anyway.
///
/// Purely a safety valve — the real release condition is that no cast is on the
/// body (see [`advance_pending_swings`]). It only has to be longer than any
/// legitimate clip, and the longest authored chain animation in the corpus is
/// `skill_ch_sword_chain_h.ban` at 5.1 s. Past this the wrapper is stuck
/// (a lost `all_finished`, a body that never streamed in), and showing the
/// swing late beats never showing it or its damage numbers.
const MAX_SWING_QUEUE_LAG_SECS: f64 = 6.0;

#[derive(Default)]
pub struct CasterQueue {
    /// `(swing, the time it must be released by)`.
    queued: std::collections::VecDeque<(SkillSwing, f64)>,
}

impl PendingSwings {
    /// Hold a swing that the server told of, behind those of its owner that wait already.
    pub fn offer(&mut self, swing: SkillSwing, now: f64) {
        let queue = self.casters.entry(swing.owner).or_default();
        // Bounded: a burst longer than any real combo is a desync, and
        // dropping its tail is better than parking the body for seconds.
        if queue.queued.len() >= MAX_CHAIN_STEPS as usize {
            warn_once!("skills: swing queue full for one caster — dropping a swing");
            return;
        }
        queue
            .queued
            .push_back((swing, now + MAX_SWING_QUEUE_LAG_SECS));
    }

    /// Drops the swing of the cast `instance` if it still waits, and says whether it did.
    fn forget(&mut self, instance: u32) -> bool {
        self.casters.values_mut().any(|queue| {
            let waiting = queue.queued.len();
            queue
                .queued
                .retain(|(swing, _)| swing.instance != Some(instance));
            queue.queued.len() < waiting
        })
    }

    /// Take the swings that may begin (`is_free`), plus any that
    /// have waited out [`MAX_SWING_QUEUE_LAG_SECS`].
    ///
    /// One per caster per call: releasing a second in the same frame would
    /// stack it on the clip the first just started.
    fn drain_due(&mut self, now: f64, is_free: impl Fn(&SkillSwing) -> bool) -> Vec<SkillSwing> {
        let mut released = Vec::new();
        for queue in self.casters.values_mut() {
            let due = queue
                .queued
                .front()
                .is_some_and(|(swing, deadline)| now >= *deadline || is_free(swing));
            if due {
                let (swing, _) = queue.queued.pop_front().expect("checked by front()");
                released.push(swing);
            }
            for (swing, _) in &mut queue.queued {
                swing.waited = true;
            }
        }
        self.casters.retain(|_, q| !q.queued.is_empty());
        released
    }
}

/// Release a queued swing as soon as no cast is on its caster's body any more.
///
/// The release condition is the wrapper's own animation state, not a duration
/// budget: the authored `Action_ActionDuration` is not the clip's length, and
/// a chain's clip runs 2.4-5.1 s where the per-segment numbers are ~0.6 s.
///
/// Whatever is no cast yields, the blow before as well, and so does the same skill when it
/// comes again: a crossbow shoots before its last shot has played to the end, and so do some
/// of the monsters. When each waited for the one before it, the numbers fell behind.
///
/// **Stated deviation (ADR 0009):** in the original every swing ends the one before it, a
/// cast as well `[F OpenVSRO, e404152d5]`. Here another skill waits until the cast is over.
pub fn advance_pending_swings(
    time: Res<Time>,
    mut pending: ResMut<PendingSwings>,
    children: Query<&Children>,
    casting: crate::plugins::player::CastingWrappers,
    turning: Query<(), With<Turning>>,
    running: Res<RunningSwings>,
    mut swings: MessageWriter<SkillSwing>,
) {
    let released = pending.drain_due(time.elapsed_secs_f64(), |swing| {
        let mid_cast = || crate::plugins::player::is_mid_cast(swing.owner, &children, &casting);
        !turning.contains(swing.owner) && (running.is_again(swing) || !mid_cast())
    });
    swings.write_batch(released);
}

/// Record every resolved swing's timing ([`SkillSwingStarted`]) into
/// [`SkillSwingTimings`], keyed by instance when the server named one or by
/// skill id otherwise (a click prediction, claimed later by
/// `combat::on_object_action_update`; harmless for offline-sim swings, which
/// are never looked up by either key).
pub fn track_skill_swing_timing(
    time: Res<Time>,
    mut started: MessageReader<SkillSwingStarted>,
    mut timings: ResMut<SkillSwingTimings>,
    mut running: ResMut<RunningSwings>,
) {
    let now = time.elapsed_secs_f64();
    for swing in started.read() {
        let timing = SwingTiming {
            started_at: now,
            charge_secs: swing.charge_secs,
            hit_times: swing.hit_times.clone(),
            flight_secs: swing.flight_secs,
        };
        running.begin(
            swing.owner,
            swing.skill_id,
            swing.codename.clone(),
            timing.clone(),
            now + (swing.charge_secs + swing.duration_secs) as f64,
        );
        match swing.instance {
            Some(instance) => timings.record_instance(instance, timing),
            None => {
                if let Some(skill_id) = swing.skill_id {
                    timings.record_predicted(skill_id, timing);
                }
            }
        }
    }
    timings.prune(now);
    running.prune(now);
}

/// The skill clip each caster is currently playing, so a chain's continuation
/// packets can land on it instead of restarting it.
///
/// **A combo is ONE animation.** Every segment of a chain carries the same
/// skilldata `Basic_Group`, and the skilleffect aniset is keyed on exactly
/// that — so all segments resolve one `AniShot`, one clip. Verified corpus
/// wide over the user's Media.pk2: of 1873 chains, **1873 share one
/// `Basic_Group` and none has a per-segment animation**. The `.ban` agrees to
/// the millisecond: `skill_ch_sword_chain_b.ban` (Blood Chain) is 2433 ms =
/// 596+602+605+630, the sum of its four segments' authored durations, and its
/// four combat-hit keytimes (266, 596, 1198, 1803 ms) sit on the cumulative
/// segment boundaries.
///
/// So the server's continuation 0xB070s are **damage, not animation**.
/// Presenting each as its own swing restarted a 2433 ms clip four times and
/// showed only its first ~600 ms, four times over — the "starts, restarts,
/// restarts" report. Segment *i*'s numbers instead ride hit event *i* of the
/// clip already playing.
#[derive(Resource, Default)]
pub struct RunningSwings(std::collections::HashMap<Entity, RunningSwing>);

pub struct RunningSwing {
    /// The shared `Basic_Group` — what identifies "still the same chain".
    codename: String,
    /// The segment that came last. Each has a higher id than the one before it, in all 2524
    /// that name a next one.
    segment: Option<u32>,
    timing: SwingTiming,
    /// Which combat-hit keytime the next continuation's damage lands on.
    next_hit: usize,
    /// When the clip stops (`Time::elapsed_secs_f64`) — charge + the played
    /// clip's own length. This, not a TTL, is what separates "the next segment
    /// of the chain still playing" from "the player pressed the skill again":
    /// a re-press after the clip ended is a NEW cast and must animate.
    ends_at: f64,
}

impl RunningSwings {
    /// A fresh clip started on `owner` — later segments of the same chain
    /// attach to it.
    fn begin(
        &mut self,
        owner: Entity,
        segment: Option<u32>,
        codename: String,
        timing: SwingTiming,
        ends_at: f64,
    ) {
        self.0.insert(
            owner,
            RunningSwing {
                codename,
                segment,
                timing,
                // Segment 1's own damage rides hit event 0; the next
                // continuation takes event 1.
                next_hit: 1,
                ends_at,
            },
        );
    }

    /// Whether `swing` is once more what its owner began last, and no later part of it.
    fn is_again(&self, swing: &SkillSwing) -> bool {
        self.0.get(&swing.owner).is_some_and(|running| {
            running.codename == swing.codename && swing.skill_id <= running.segment
        })
    }

    /// Forgets the clip of `owner` if it still plays `skill_id`, and says whether it did.
    fn breaks_off(&mut self, owner: Entity, skill_id: u32, now: f64) -> bool {
        let plays = self
            .0
            .get(&owner)
            .is_some_and(|running| running.segment == Some(skill_id) && now < running.ends_at);
        if plays {
            self.0.remove(&owner);
        }
        plays
    }

    /// Claim `hits` hit events for a continuation of `codename` on `owner`,
    /// returning the swing's timing and the hit index its FIRST hit lands on.
    ///
    /// Running past the clip's last keytime **clamps** rather than failing: a
    /// continuation is damage, never animation, so a chain with more segments
    /// than the clip has hit events lands its tail on the last event instead of
    /// restarting the clip. (It failed before, and the caller's fallback was to
    /// queue a fresh swing — which replayed the whole 2.4 s combo.)
    ///
    /// `None` means this genuinely is not a continuation: a different skill, the
    /// same segment again, which is a new swing, a clip that has already finished,
    /// or one with no hit events at all.
    pub fn claim_continuation(
        &mut self,
        owner: Entity,
        segment: u32,
        codename: &str,
        hits: usize,
        now: f64,
    ) -> Option<(SwingTiming, usize)> {
        let running = self.0.get_mut(&owner)?;
        if running.codename != codename
            || Some(segment) <= running.segment
            || running.timing.hit_times.is_empty()
            || now >= running.ends_at
        {
            return None;
        }
        let at = running
            .next_hit
            .min(running.timing.hit_times.len().saturating_sub(1));
        running.next_hit += hits.max(1);
        running.segment = Some(segment);
        Some((running.timing.clone(), at))
    }

    fn prune(&mut self, now: f64) {
        self.0
            .retain(|_, r| now - r.timing.started_at < CAST_INSTANCE_TTL_SECS);
    }
}

/// The presentation data a server-announced cast resolves to (a
/// [`SkillSwing`] minus owner/damage).
#[derive(Default)]
pub struct OnlineSwingSpec {
    pub codename: String,
    pub anim_group: Option<String>,
    pub ready_anim_type: Option<u32>,
    pub wait_anim_type: Option<u32>,
    pub anim_type: Option<u32>,
    pub blow: bool,
    pub charge_secs: f32,
    pub preparing_secs: f32,
    pub flying_speed: Option<f32>,
}

impl OnlineSwingSpec {
    /// The swing of `owner` with this look, as long as the server has not told of it: without
    /// an instance and without numbers.
    pub fn by(self, owner: Entity, skill_id: u32, target: Option<Entity>) -> SkillSwing {
        SkillSwing {
            owner,
            skill_id: Some(skill_id),
            codename: self.codename,
            anim_group: self.anim_group,
            ready_anim_type: self.ready_anim_type,
            wait_anim_type: self.wait_anim_type,
            anim_type: self.anim_type,
            blow: self.blow,
            waited: false,
            charge_secs: self.charge_secs,
            preparing_secs: self.preparing_secs,
            flying_speed: self.flying_speed,
            damage: None,
            target,
            popups: Vec::new(),
            instance: None,
        }
    }
}

/// How the swing of `skill_id` looks, an ordinary blow as well. `None` if the data has
/// neither a clip for its shot nor anything to show with it.
///
/// Whatever stays out of the skill book and has nothing but a clip to strike with is an
/// ordinary blow: those of a character, of a monster and of a companion.
pub fn resolve_online_swing(
    skill_id: u32,
    skill_data: &ClientSkillData,
    skill_effects: &ClientSkillEffects,
) -> Option<OnlineSwingSpec> {
    let row = skill_data.get(&(skill_id as i32))?;
    let codename = skill_data.look(skill_id)?.to_string();
    let SkillEntry {
        aniset, emissions, ..
    } = skill_effects.get(&codename)?;
    let shows = |row: &SkillEmission| {
        matches!(
            row.phase,
            EffectPhase::Ready | EffectPhase::Wait | EffectPhase::Shot
        )
    };
    if aniset.ani_shot.is_empty() && !emissions.iter().any(shows) {
        return None;
    }
    let (charge_secs, preparing_secs) = wind_up(row, Some(aniset));
    Some(OnlineSwingSpec {
        anim_group: Some(aniset.ani_group.to_lowercase()).filter(|g| !g.is_empty()),
        ready_anim_type: slot_to_anim_type(&aniset.ani_ready),
        wait_anim_type: slot_to_anim_type(&aniset.ani_wait),
        anim_type: aniset.ani_shot.choose(&mut rand::rng()).copied(),
        blow: aniset.strikes && row.ui_grid().is_none(),
        // A packet that brings its hits along zeroes it: see the `SkillSwing`
        // built in `combat::on_object_action_update`.
        charge_secs,
        preparing_secs,
        flying_speed: row.flying_speed(),
        codename,
    })
}

/// How long a cast winds up before its shot, in seconds: in all, and the part of it the
/// READY clip has. Only a WAIT clip holds the shot back for the casting time. Without one
/// that time is in the shot, whose hit lies on it [F OpenVSRO, e404152d5].
pub(super) fn wind_up(row: &SkillDataRow, aniset: Option<&SkillAniSet>) -> (f32, f32) {
    let secs = |ms: u32| ms as f32 / 1000.0;
    let preparing = row.preparing_time_ms();
    let has = |slot: &str| slot_to_anim_type(slot).is_some();
    let bare = |clips: &&SkillAniSet| !clips.ani_shot.is_empty() && !has(&clips.ani_wait);
    if let Some(clips) = aniset.filter(bare) {
        let ready = if has(&clips.ani_ready) { preparing } else { 0 };
        return (secs(ready), secs(ready));
    }
    (secs(preparing + row.casting_time_ms()), secs(preparing))
}

/// The player's last cast that should resume auto-attacking once it ends —
/// skilldata col 19 (Action_AutoAttackType) == 1, vanilla's behaviour after
/// offensive skills. `at` is the completion time for locally simulated casts
/// (charge + ActionDuration); `None` waits for [`LocalCastEnded`] instead.
#[derive(Resource, Default)]
pub struct AutoAttackResume(pub Option<PendingResume>);

pub struct PendingResume {
    pub target: Entity,
    pub at: Option<f64>,
    /// Wall-clock time this arm gives up at.
    ///
    /// The `at: None` arm waits for a [`LocalCastEnded`], which comes from our
    /// cast's 0xB071 — but a **chain skill never produces one**: its segments
    /// are announced as `kind = Attack` 0xB070s with inline damage, and the
    /// server only sends `SkillEnd` for `kind = None` cast starts (verified
    /// across `packet_dump/0xb071.log` — not one chain instance appears in it).
    /// So a combo armed a resume whose trigger never arrived, and it sat there
    /// until some unrelated later cast ended and fired it at a stale target.
    pub expires_at: f64,
}

/// How long a resume arm waits for its trigger before being given up on.
///
/// The trigger is our cast's own 0xB071, which the captures put 0.43-0.98 s
/// after the 0xB070 that started it; the action slot's own buffer window
/// already treats 3 s as "this intent has gone stale"
/// ([`CombatSettings::action_buffer_seconds`](crate::plugins::config::combat::CombatSettings)).
/// Five is generous against both and still
/// short enough that an arm which lost its trigger cannot survive into a
/// different engagement and re-attack a target the player has moved on from.
pub const RESUME_ARM_TTL_SECS: f64 = 5.0;

/// One of OUR cast instances ended (its 0xB071 arrived) — written by
/// combat's `on_skill_end` after attributing the instance through
/// [`CastInstances`]. Raw [`SkillEnd`]s won't do as a resume trigger: they
/// fire for every entity's casts, so a bystander's cast end would launch an
/// unrequested attack.
#[derive(Message)]
pub struct LocalCastEnded;

/// Fire the recorded [`AutoAttackResume`] by writing the same [`AttackOrder`]
/// a double-click does. Online that restarts the server's auto-attack loop;
/// offline the order is a no-op until a local basic-attack loop exists, but
/// both paths inherit the rule from here.
pub fn resume_auto_attack(
    time: Res<Time>,
    mut resume: ResMut<AutoAttackResume>,
    mut cast_ends: MessageReader<LocalCastEnded>,
    vitals: Query<&EntityVitals>,
    click: Option<Res<HeldMoveOrder>>,
    mut attacks: MessageWriter<AttackOrder>,
) {
    let cast_ended = cast_ends.read().count() > 0;
    let now = time.elapsed_secs_f64();
    let Some(pending) = &resume.0 else { return };
    // An arm whose trigger never came (a chain — see `PendingResume`) is
    // dropped rather than left primed to fire on somebody else's cast end.
    if now >= pending.expires_at {
        debug!("skills: auto-attack resume expired unfired");
        resume.0 = None;
        return;
    }
    let due = match pending.at {
        Some(at) => now >= at,
        None => cast_ended,
    };
    if !due {
        return;
    }
    let target = pending.target;
    resume.0 = None;
    // The end of a cast comes before that of its clip. A click on the ground still waits.
    if click.is_some_and(|click| click.is_holding()) {
        return;
    }
    // only chase a target that is still alive
    if vitals.get(target).is_ok_and(|v| v.hp > 0) {
        info!("skills: resuming auto-attack after cast");
        attacks.write(AttackOrder(target));
    }
}

/// Remaining cooldown to replay for one 0x3077 entry, in milliseconds.
///
/// The packet's per-entry record is **UNVERIFIED** — the only capture of
/// 0x3077 has both lists empty, so neither the field order nor the unit of
/// `cooldown` is confirmed (`packets/src/agent/ingame.rs:551-556`). What *is*
/// data-grounded is the ceiling: a skill's remaining reuse time can never
/// exceed its own `Action_ReuseDelay` (skilldata col 14). Clamping to that
/// keeps a wrong unit from parking a skill for hours — the worst case becomes
/// "one full reuse delay", which the very next successful cast overwrites.
fn replay_remaining_ms(raw: u32, reuse_delay_ms: u32) -> u32 {
    raw.min(reuse_delay_ms)
}

/// Replay the join-time cooldowns the server sends in 0x3077.
///
/// Without this the packet is decoded and dropped, so every cooldown is lost
/// across a relog (docs/re/ui/hud-cooldown.md §6). The items in it belong to
/// `hud::item_waits`.
pub fn apply_cooldown_replay(
    time: Res<Time>,
    tables: Res<Tables>,
    mut finished: MessageReader<CharacterFinished>,
    mut cooldowns: ResMut<SkillCooldowns>,
) {
    let skill_data = &tables.skill_data;
    let now = time.elapsed_secs_f64();
    for msg in finished.read() {
        let Some(data) = skill_data.data() else {
            if !msg.skill_cooldowns.is_empty() {
                warn!("skills: 0x3077 cooldown replay dropped — skilldata not loaded yet");
            }
            continue;
        };
        for entry in &msg.skill_cooldowns {
            let Some(row) = data.0.get(&(entry.ref_id as i32)) else {
                warn!(
                    "skills: 0x3077 replay for unknown skill {} — skipped",
                    entry.ref_id
                );
                continue;
            };
            let remaining = replay_remaining_ms(entry.cooldown, row.reuse_delay_ms());
            if remaining == 0 {
                continue;
            }
            cooldowns
                .0
                .insert(entry.ref_id, now + remaining as f64 / 1000.0);
        }
    }
}

/// Retract the presentation of a cast the server refused.
///
/// The client plays a cast optimistically at the keypress
/// ([`dispatch_casts`]), so a refusal has to take that swing back off the body
/// — otherwise it finishes a full phantom animation with no damage behind it,
/// which is what pressing an on-cooldown skill looked like (the
/// [`SkillCooldowns`] mirror is armed at execution, so it is blind to a
/// cooldown it never saw start).
///
/// Only ever retracts a swing **we actually predicted**: `cancel_swings` stops
/// whatever clip the body is currently playing, so retracting an unpredicted
/// cast cuts the clip that IS running — the skill pressed before this one.
/// That is what made a second press cut the first skill's animation while its
/// damage numbers and hit effects, timed off that clip, still played out.
///
/// Which cast was refused comes from [`ActionSlot`], which keeps at most one
/// request in flight and therefore simply knows. It cannot be read off the
/// ack: correlating the capture's sends against its acks shows the `code` byte
/// is not the action type (see [`ActionRefused`]).
pub fn retract_refused_casts(
    mut refusals: MessageReader<ActionRefused>,
    weapon: Res<EquippedWeapon>,
    players: Query<Entity, With<Player>>,
    mut predicted: ResMut<PredictedCasts>,
    mut cancels: MessageWriter<CancelSwing>,
) {
    for ActionRefused(action) in refusals.read() {
        let skill_id = match action {
            Action::Cast { skill_id, .. } => Some(*skill_id),
            Action::Attack(_) => weapon.blow,
            _ => None, // a refused pickup animates nothing to retract
        };
        let Some(skill_id) = skill_id else {
            continue;
        };
        // Drop the prediction either way, so the server's eventual 0xB070 for
        // a *later* attempt is not mistaken for this one's echo — which would
        // swallow the presentation of the cast that actually succeeded.
        if predicted.forget(skill_id) {
            info!("skills: cast {skill_id} refused — retracting its predicted swing");
            if let Ok(caster) = players.single() {
                cancels.write(CancelSwing(caster));
            }
        }
    }
}

/// The entity lookups [`dispatch_casts`] validates against, bundled to stay
/// under Bevy's 16-system-param limit.
#[derive(bevy::ecs::system::SystemParam)]
pub struct CastLookups<'w, 's> {
    players: Query<'w, 's, Entity, With<Player>>,
    incapacitated: Query<'w, 's, (), IncapacitatedFilter>,
    vitals: Query<'w, 's, &'static EntityVitals>,
    transforms: Query<'w, 's, &'static GlobalTransform>,
    /// The caster's body wrapper lives under it as a child, so the
    /// one-shot check has to hop through `Children` — see
    /// [`crate::plugins::player::is_mid_one_shot`].
    children: Query<'w, 's, &'static Children>,
    busy_wrappers: crate::plugins::player::BusyWrappers<'w, 's>,
    liveness: crate::plugins::combat::TargetLiveness<'w, 's>,
    kinds: Query<'w, 's, &'static RemoteEntity>,
    foes: Foes<'w, 's>,
}

/// Whom the server is told a cast of `row` is for. An attack is for what is
/// `selected`, but never for its `caster`; a skill that helps others is for the
/// selected player, else for its caster if it may be. The original refuses that
/// cast with nothing selected (0x3011) [F OpenVSRO, e404152d5]; here the caster
/// need not select themselves first (ADR-0009). What asks for no target gets none:
/// a self-buff or an imbue aimed at the selected monster is plausibly refused.
fn wire_target(
    row: &SkillDataRow,
    selected: Option<Entity>,
    is_player: impl Fn(Entity) -> bool,
    caster: Option<Entity>,
) -> Option<Entity> {
    if row.targets_enemy() {
        return selected.filter(|_| selected != caster);
    }
    if !row.target_required() || !row.targets_ally() {
        return None;
    }
    let own = caster.filter(|_| row.targets_self());
    selected.filter(|&target| is_player(target)).or(own)
}

/// Turn [`CastRequest`]s into either the 0x7074 packet (online) or the local
/// simulation pipeline (offline, [`LocalCombat`] present). A cast our own checks
/// turn down is told like one the server refuses: once per press, a held key is
/// one request.
#[allow(clippy::too_many_arguments)]
pub fn dispatch_casts(
    mut requests: MessageReader<CastRequest>,
    local: Option<Res<LocalCombat>>,
    time: Res<Time>,
    tables: Res<Tables>,
    book: Res<SkillBook>,
    weapon: Res<EquippedWeapon>,
    lookups: CastLookups,
    mut player_vitals: ResMut<PlayerVitals>,
    // Grouped: Bevy tops out at 16 system params and this one sits at the
    // limit, so the cast's bookkeeping resources travel as one tuple.
    (mut cooldowns, mut resume, mut active, mut slot, mut chain, mut predicted, mut queued): (
        ResMut<SkillCooldowns>,
        ResMut<AutoAttackResume>,
        ResMut<ActiveAttack>,
        ResMut<ActionSlot>,
        ResMut<ChainCast>,
        ResMut<PredictedCasts>,
        ResMut<QueuedPress>,
    ),
    mut swings: MessageWriter<SkillSwing>,
    (mut refusals, mut news): (MessageWriter<Refusal>, NewsTeller),
    mut commands: Commands,
) {
    let skill_data = &tables.skill_data;
    let skill_effects = &tables.skill_effects;
    let CastLookups {
        players,
        incapacitated,
        vitals,
        transforms,
        children,
        busy_wrappers,
        liveness,
        kinds,
        foes,
    } = lookups;
    for request in requests.read() {
        // Any press is newer than the one held for its cooldown.
        queued.clear();
        let Some(local) = local.as_deref() else {
            let row = skill_data.get(&(request.skill_id as i32));
            let is_player = |entity| matches!(kinds.get(entity), Ok(RemoteEntity::Player));
            let wire_target = row.map_or(request.target, |row| {
                wire_target(row, request.target, is_player, players.single().ok())
            });
            if let Some(row) = row {
                // the cooldown gate reads the mirror that on_object_action_
                // update records at EXECUTION time (our cast's 0xB070) — the
                // server sends no cooldown packet and enforces silently
                // (0x7074 reject 0x05), and vanilla starts the cooldown when
                // the skill fires, not at the keypress (the server may first
                // walk us into range). Pre-execution re-presses just re-send
                // 0x7074; the server arbitrates. A press on cooldown gets no
                // line: the original shows none (0x3005 has no text).
                let now = time.elapsed_secs_f64();
                if !cooldowns.ready(request.skill_id, now) {
                    let remaining = cooldowns.remaining(request.skill_id, now);
                    if remaining <= PRESS_QUEUE_WINDOW_SECS {
                        debug!(
                            "skills: {} ready in {remaining:.2}s — holding the press",
                            row.code_name()
                        );
                        queued.hold(request.skill_id, request.target, now + remaining);
                    } else {
                        info!("skills: {} still on cooldown", row.code_name());
                    }
                    continue;
                }
                // The gate the offline branch has always had (`hp > 0` at the
                // target rules below), which this branch was missing entirely:
                // an offensive cast at something already dead never reaches
                // the wire, and never occupies the action slot's one buffer
                // waiting to.
                if let Some(target) = wire_target {
                    if row.targets_enemy() && liveness.is_known_dead(target) {
                        info!("skills: {} — target is already dead", row.code_name());
                        continue;
                    }
                    // The server would let the player strike who did nothing. The
                    // original asks for Alt first, and says something only of the
                    // party [F OpenVSRO, e404152d5].
                    if row.targets_enemy() && !foes.contains(target) {
                        info!("skills: {} — target is no foe", row.code_name());
                        if let Some(row) = foes.refusal(target, true) {
                            news.tell(News(row, Vec::new()));
                        }
                        continue;
                    }
                } else if row.target_required() && (row.targets_enemy() || row.targets_ally()) {
                    info!("skills: {} needs a target", row.code_name());
                    refusals.write(Refusal::SkillUse(SKILL_NO_TARGET));
                    continue;
                }
                // The server ends the running attack for a cast on a player and
                // walks us to them: stop following the monster.
                if wire_target.is_some() && !row.targets_enemy() {
                    active.target = None;
                }
                if let Some(target) = wire_target {
                    if row.targets_enemy() {
                        // engage the approach corrections (0xB021 projection
                        // + close_attack_gap) like an auto-attack; ranged
                        // skills (bow/crossbow/harp cast weapons, or an
                        // authored col-21 range) stop at bow reach instead
                        // of melee
                        active.target = Some(target);
                        // The authored col-21 range only. 0 there means "use
                        // weapon range", which `engagement_reach` supplies at
                        // each point of use — so this no longer sniffs the
                        // required-weapon columns, which say what *may* cast
                        // the skill, not how far it reaches.
                        active.stop_range = row.action_range();
                        // Resume auto-attacking after offensive skills (col 19,
                        // Action_AutoAttackType 1) — armed here, fired on
                        // SkillEnd.
                        //
                        // NOT for a chain head. A chain's segments arrive as
                        // kind-Attack 0xB070s with inline damage and get **no
                        // 0xB071 at all**, so this arm's trigger would never
                        // come — it would sit primed and fire on some later,
                        // unrelated cast's end, sending an `AttackOrder` at a
                        // stale target. And it is not needed: the captures show
                        // this server restarting its own auto-attack loop
                        // unprompted after the last segment (1.99 / 2.68 /
                        // 3.74 s after segment 1 for a 3/4/5-segment chain,
                        // with no client 0x7074 in between).
                        if row.auto_attack_type() == 1 && row.chain_code().is_none() {
                            resume.0 = Some(PendingResume {
                                target,
                                at: None,
                                expires_at: time.elapsed_secs_f64() + RESUME_ARM_TTL_SECS,
                            });
                        }
                    }
                }
            }
            // Handed to the action slot rather than sent here: the server
            // takes one action at a time, and a fight is full of presses that
            // arrive faster than that. `ActionSlot` sends this now if the slot
            // is free, or holds it as THE pending intent — a newer press
            // replaces it — and fires it when the slot frees.
            slot.request(
                Action::Cast {
                    skill_id: request.skill_id,
                    target: wire_target,
                },
                time.elapsed_secs_f64(),
            );

            // Present the cast NOW rather than waiting a round trip for the
            // server's 0xB070 to announce it. Animation, the effects that ride
            // it, and the sounds keyed to its clip all start on the keypress;
            // the damage numbers deliberately do not — `damage: None` is what
            // makes `play_skill_swings` skip the popup/`PendingHits` block, so
            // the numbers still come from the server's own packets.
            //
            // Gated on already being in range: the server executes only after
            // walking us to the target, so predicting out of range would swing
            // at thin air mid-approach. Out of range we fall through to the old
            // server-driven presentation, which is correct, just later.
            //
            // Also gated on the action slot not looking busy: if another
            // action is still running, `ActionSlot` holds this cast until it
            // ends rather than sending it into a refusal — predicting here
            // would play a throwaway swing now and a second, real one when the
            // held request actually goes out. Skipping the prediction falls
            // through to the same "old server-driven presentation" path below,
            // which fires correctly once the cast really executes.
            //
            // ...and on the BODY being free, which the action slot does not
            // cover. `ActionSlot` tracks the server's action window (the
            // 0xB074 start/end acks), which closes well before our clip does: this
            // server answers a targeted skill with a kind-None 0xB070 and
            // sends the damage half a second later in 0xB071, while a chain's
            // clip runs 2.4-5.1 s. So `busy.0` is routinely false mid-cast,
            // and predicting there let a second keypress `stop_all()` the
            // first skill's clip (`play_skill_swings`; `may_take_body` allows
            // it, Cast replacing Cast) — the "first skill's animation stops
            // but its damage numbers and hit effects still appear" report,
            // those being timed off the clip that was killed underneath them.
            // The same guard `combat::send_attack_request` already uses.
            if let (Ok(caster), Some(spec)) = (
                players.single(),
                resolve_online_swing(request.skill_id, &skill_data, &skill_effects),
            ) {
                if crate::plugins::player::is_mid_one_shot(caster, &children, &busy_wrappers) {
                    debug!(
                        "skills: not predicting cast {} — a one-shot is still playing",
                        request.skill_id
                    );
                } else if !slot.occupied()
                    // Where a leap goes the server alone says.
                    && !row.is_some_and(is_leap)
                    && within_cast_range(
                        caster,
                        wire_target,
                        weapon.engagement_reach(row.and_then(SkillDataRow::action_range)),
                        &transforms,
                    )
                {
                    // The victim travels along, so the cast's projectile and impact effects
                    // have somewhere to fly. The damage is the server's, see above.
                    swings.write(spec.by(caster, request.skill_id, wire_target));
                    predicted.record(request.skill_id, time.elapsed_secs_f64());
                }
            }
            continue;
        };
        let Ok(caster) = players.single() else {
            warn!("skills: no player to cast with");
            continue;
        };
        if incapacitated.contains(caster) {
            info!("skills: cast blocked — caster is stunned/frozen");
            continue;
        }
        let Some(row) = skill_data.get(&(request.skill_id as i32)) else {
            warn!("skills: unknown skill id {}", request.skill_id);
            continue;
        };
        if !row.is_castable() {
            info!("skills: {} is passive, not castable", row.code_name());
            continue;
        }
        let group_id = row.group_id();
        if group_id != 0 && !book.knows(group_id, request.skill_id as i32) {
            info!("skills: {} is not learned", row.code_name());
            continue;
        }
        // cast-weapon requirement (cols 50/51): a sword skill can't fire
        // with a spear in hand
        if let (Some((w1, w2)), Some(equipped)) = (row.required_weapons(), weapon.class) {
            if equipped != w1 && equipped != w2 {
                info!(
                    "skills: {} requires weapon class {w1}/{w2}, wielding {equipped}",
                    row.code_name()
                );
                refusals.write(Refusal::SkillUse(SKILL_WRONG_WEAPON));
                continue;
            }
        }
        let now = time.elapsed_secs_f64();
        if !cooldowns.ready(request.skill_id, now) {
            info!("skills: {} still on cooldown", row.code_name());
            continue;
        }
        // resource gate (cols 52/53): vanilla refuses the cast client-side
        // too; only the local loop checks — online the server is the judge
        if player_vitals.mp < row.mp_cost() {
            info!(
                "skills: {} needs {} MP (have {})",
                row.code_name(),
                row.mp_cost(),
                player_vitals.mp
            );
            refusals.write(Refusal::SkillUse(SKILL_NOT_ENOUGH_MP));
            continue;
        }
        if row.hp_cost() > 0 && player_vitals.hp <= row.hp_cost() {
            info!("skills: {} would drain all HP", row.code_name());
            refusals.write(Refusal::SkillUse(SKILL_NOT_ENOUGH_HP));
            continue;
        }

        // target rules (cols 26-33): attacks need a LIVING target,
        // resurrection (SelectDeadBody) a dead one; ally-target skills fall
        // back to a self-cast until friendly entities exist offline
        let offensive = row.targets_enemy();
        let target = if row.targets_dead() {
            match request
                .target
                .filter(|t| vitals.get(*t).is_ok_and(|v| v.hp == 0))
            {
                Some(target) => Some(target),
                None => {
                    info!("skills: {} needs a dead target", row.code_name());
                    continue;
                }
            }
        } else if offensive {
            match request
                .target
                .filter(|t| vitals.get(*t).is_ok_and(|v| v.hp > 0))
            {
                Some(target) => Some(target),
                None => {
                    info!("skills: {} needs a target", row.code_name());
                    // The original's text covers nothing selected; what it
                    // shows for a dead target is `[U]`, so that stays logged.
                    if request.target.is_none() {
                        refusals.write(Refusal::SkillUse(SKILL_NO_TARGET));
                    }
                    continue;
                }
            }
        } else {
            if row.targets_ally() && request.target.is_some() {
                // heals/res/buffs castable on others (cols 27/28) — no
                // friendly entities exist offline yet, so cast on ourselves
                info!("skills: {} ally-cast falls back to self", row.code_name());
            }
            None
        };

        // range gate (col 21): authored on monster skills and some buffs;
        // 0 = "use weapon range", not modeled yet, so those pass. Unit scale
        // assumed 1:1 world units (monster rows author 150-200 against the
        // ~160-unit bow reach) — playtest-calibrated.
        if let (Some(range), Some(target)) = (row.action_range(), target) {
            if let (Ok(caster_at), Ok(target_at)) = (transforms.get(caster), transforms.get(target))
            {
                if caster_at.translation().distance(target_at.translation()) > range {
                    info!("skills: {} target is too far", row.code_name());
                    continue;
                }
            }
        }

        cooldowns
            .0
            .insert(request.skill_id, now + row.reuse_delay_ms() as f64 / 1000.0);
        player_vitals.mp -= row.mp_cost();
        player_vitals.hp = player_vitals.hp.saturating_sub(row.hp_cost());

        if let Some(target) = target {
            commands.entity(caster).insert(FaceTarget(target));
            apply_status_effects(&mut commands, row, target);
        }

        let charge_secs = (row.preparing_time_ms() + row.casting_time_ms()) as f32 / 1000.0;
        if row.auto_attack_type() == 1 {
            if let Some(target) = target {
                // locally the cast "ends" after charge + the shot's action
                // window (col 13 ActionDuration)
                let action_secs = charge_secs + row.action_duration_ms() as f32 / 1000.0;
                resume.0 = Some(PendingResume {
                    target,
                    at: Some(now + action_secs as f64),
                    expires_at: now + RESUME_ARM_TTL_SECS,
                });
            }
        }
        info!(
            "skills: casting {} (charge {charge_secs:.2}s)",
            row.code_name()
        );
        swings.write(build_swing(
            row,
            request.skill_id,
            caster,
            target,
            &skill_effects,
            local.damage_per_hit,
        ));
        // combo/chain: a chain head arms its continuation here; a cast with
        // no chain code clears any combo still in flight (a new cast
        // interrupts the old one, as vanilla does)
        chain.0 = chain_follow_up(row, MAX_CHAIN_STEPS).map(|next| ChainStep {
            skill_id: next,
            caster,
            target,
            at: now + segment_secs(row) as f64,
            remaining: MAX_CHAIN_STEPS - 1,
        });
    }
}

/// Build the presentation/damage message for one locally simulated swing —
/// shared by the first cast and by every chain continuation after it.
fn build_swing(
    row: &SkillDataRow,
    skill_id: u32,
    caster: Entity,
    target: Option<Entity>,
    skill_effects: &ClientSkillEffects,
    damage_per_hit: u32,
) -> SkillSwing {
    let codename = row.basic_group().unwrap_or(row.code_name()).to_string();
    let aniset = skill_effects.get(&codename).map(|entry| &entry.aniset);
    let (charge_secs, preparing_secs) = wind_up(row, aniset);
    SkillSwing {
        owner: caster,
        skill_id: Some(skill_id),
        codename,
        anim_group: aniset
            .map(|a| a.ani_group.to_lowercase())
            .filter(|g| !g.is_empty()),
        ready_anim_type: aniset.and_then(|a| slot_to_anim_type(&a.ani_ready)),
        wait_anim_type: aniset.and_then(|a| slot_to_anim_type(&a.ani_wait)),
        anim_type: aniset.and_then(|a| a.ani_shot.choose(&mut rand::rng()).copied()),
        blow: false,
        waited: false,
        charge_secs,
        preparing_secs,
        flying_speed: row.flying_speed(),
        damage: target.map(|target| SwingDamage {
            target,
            per_hit: damage_per_hit,
            set: HitcountSet::Dealt,
        }),
        target,
        // Offline sim: no server packet, no real damage popups to carry.
        popups: Vec::new(),
        instance: None,
    }
}

/// Combo / chain sequencing (skilldata col 9 `Basic_ChainCode`, #205).
///
/// Idea: a chain skill is authored as one row per *segment* — the head row
/// carries the MP price and the skill-board grid, and its `Basic_ChainCode`
/// names the id of the next segment, which names the next, up to seven deep
/// (`SKILL_CH_SWORD_CHAIN_F_1S_01` 7185 → `_2S_01` 7207 → `_3S_01` 7229 …,
/// verified over the user's `skilldata_*.txt`; continuation rows are priced
/// at 0 MP and hidden from the board with grid 255). So the continuations
/// are not casts the player makes: they are the later swings of the one cast
/// he already paid for. They are therefore expanded here into timed
/// follow-up swings rather than re-entered through [`dispatch_casts`], which
/// would re-charge MP, re-arm the cooldown and reject the continuation id as
/// unlearned.
///
/// Local (offline) simulation only: how the *server* drives a chain is
/// UNKNOWN — no chain skill appears in any `packet_dump/0xb070.log` capture
/// (only base attacks and monster skills do), so the online path keeps
/// sending exactly what the player pressed rather than inventing follow-up
/// 0x7074s.
#[derive(Resource, Default)]
pub struct ChainCast(pub Option<ChainStep>);

/// One armed continuation of a running combo.
#[derive(Clone, Copy, Debug)]
pub struct ChainStep {
    pub skill_id: u32,
    pub caster: Entity,
    pub target: Option<Entity>,
    /// When the previous segment's action window closes.
    pub at: f64,
    /// Remaining budget, so an authored cycle can never loop forever.
    pub remaining: u8,
}

/// The longest chain authored in the user's skilldata is 7 segments; the
/// budget is that plus slack, and it is what stops a cyclic `ChainCode`.
const MAX_CHAIN_STEPS: u8 = 8;

/// One segment's own window: charge (cols 11+12) plus the shot's action
/// duration (col 13). The next segment starts when it closes.
pub fn segment_secs(row: &SkillDataRow) -> f32 {
    (row.preparing_time_ms() + row.casting_time_ms() + row.action_duration_ms()) as f32 / 1000.0
}

/// The segment that follows `row`, if the chain continues and the step
/// budget is not spent.
fn chain_follow_up(row: &SkillDataRow, remaining: u8) -> Option<u32> {
    (remaining > 0)
        .then(|| row.chain_code())
        .flatten()
        .map(|code| code as u32)
}

/// Fire the armed chain continuation once the previous segment's window
/// closes, and arm the one after it. Aborts the combo when the caster is
/// incapacitated or the target died mid-chain.
pub fn advance_chain_casts(
    time: Res<Time>,
    local: Option<Res<LocalCombat>>,
    tables: Res<Tables>,
    incapacitated: Query<(), IncapacitatedFilter>,
    vitals: Query<&EntityVitals>,
    mut chain: ResMut<ChainCast>,
    mut swings: MessageWriter<SkillSwing>,
    mut commands: Commands,
) {
    let skill_data = &tables.skill_data;
    let skill_effects = &tables.skill_effects;
    let Some(local) = local.as_deref() else {
        // online the server drives execution (see the type doc)
        chain.0 = None;
        return;
    };
    let Some(step) = chain.0 else {
        return;
    };
    let now = time.elapsed_secs_f64();
    if now < step.at {
        return;
    }
    chain.0 = None;
    if incapacitated.contains(step.caster) {
        info!("skills: chain broken — caster is stunned/frozen");
        return;
    }
    if let Some(target) = step.target {
        if !vitals.get(target).is_ok_and(|v| v.hp > 0) {
            return;
        }
    }
    let Some(row) = skill_data.get(&(step.skill_id as i32)) else {
        warn!("skills: chain step {} is not in skilldata", step.skill_id);
        return;
    };
    if let Some(target) = step.target {
        commands.entity(step.caster).insert(FaceTarget(target));
        apply_status_effects(&mut commands, row, target);
    }
    info!("skills: chain step {} ({})", step.skill_id, row.code_name());
    swings.write(build_swing(
        row,
        step.skill_id,
        step.caster,
        step.target,
        &skill_effects,
        local.damage_per_hit,
    ));
    chain.0 = chain_follow_up(row, step.remaining).map(|next| ChainStep {
        skill_id: next,
        caster: step.caster,
        target: step.target,
        at: now + segment_secs(row) as f64,
        remaining: step.remaining - 1,
    });
}

/// Marks a one-shot cast effect whose despawn timer is refined to exactly
/// one authored program cycle once its `.efp` loads, so it plays once
/// instead of looping inside the fixed [`EMISSION_LINGER_SECS`] fallback
/// window (our effect runtime loops programs; without this a short cast
/// effect visibly repeats).
#[derive(Component)]
pub struct OneShotCastEffect {
    pub handle: Handle<JMXVEFF>,
    /// Seconds already spent (the emission's start delay).
    pub start_delay: f32,
}

/// The SRO mirror every character/effect is authored under (`scale.x = -1`),
/// so authored translations flip exactly once. Effects anchored under the
/// caster wrapper inherit it; unparented ones (projectiles, target flashes)
/// carry it themselves so their `.efp` content mirrors the same single time.
pub(super) const SRO_MIRROR: Vec3 = Vec3::new(-1.0, 1.0, 1.0);

/// Shows the `.efp` of a hit or a landing once, at a place in the world. It is turned like who
/// struck or what landed.
pub(crate) fn spawn_impact_effect(
    commands: &mut Commands,
    asset_server: &AssetServer,
    efp: &str,
    looks: Quat,
    at_world: Vec3,
    delay: f32,
) {
    let handle: Handle<JMXVEFF> = asset_server.load(format!("particles://{efp}"));
    commands.spawn((
        DelayedEffect {
            handle: handle.clone(),
            timer: Timer::from_seconds(delay, TimerMode::Once),
        },
        TimedEffect::new(delay + EMISSION_LINGER_SECS),
        Transform::from_translation(at_world)
            .with_rotation(looks)
            .with_scale(SRO_MIRROR),
        Visibility::Visible,
        Name::new(format!("skill impact: {efp}")),
        OneShotEffect,
        OneShotCastEffect {
            handle,
            start_delay: delay,
        },
    ));
}

/// Trim a [`OneShotCastEffect`] to exactly one authored program cycle once
/// its `.efp` is available — the fixed [`EMISSION_LINGER_SECS`] fallback
/// otherwise loops a short cast effect two or three times.
pub fn resolve_oneshot_cast_lifetime(
    effects: Res<Assets<JMXVEFF>>,
    mut pending: Query<(Entity, &OneShotCastEffect, &mut TimedEffect)>,
    mut commands: Commands,
) {
    for (entity, oneshot, mut timed) in pending.iter_mut() {
        let Some(effect) = effects.get(&oneshot.handle) else {
            continue;
        };
        let cycle = crate::plugins::effects::spawn::effect_oneshot_secs(effect);
        // start delay + one cycle + a short tail for trailing particles
        timed.set_remaining(oneshot.start_delay + cycle + 0.4);
        commands.entity(entity).remove::<OneShotCastEffect>();
    }
}

/// Hold [`AimedBoneEffect`] children world-aimed on their shot axis while the
/// animated (mirrored) bone chain moves under them: rewrite the local
/// rotation each frame as inverse(parent affine linear) × desired,
/// re-orthonormalized — the same mirror-safe recipe as
/// `billboard_effect_nodes` (whose doc explains why the full affine, not
/// `GlobalTransform::rotation()`, is required under the `scale.x = -1`
/// character mirror). Runs in PostUpdate before transform propagation; the
/// parent globals are one frame old, which is imperceptible.
pub fn orient_aimed_bone_effects(
    parents: Query<&GlobalTransform>,
    mut aimed: Query<(&mut Transform, &AimedBoneEffect, &ChildOf)>,
) {
    for (mut transform, effect, child_of) in &mut aimed {
        let parent_linear = parents
            .get(child_of.parent())
            .map(|p| bevy::math::Mat3::from(p.affine().matrix3))
            .unwrap_or(bevy::math::Mat3::IDENTITY);
        if let Some(rotation) =
            crate::plugins::effects::systems::aimed_local_rotation(parent_linear, effect.rotation)
        {
            transform.rotation = rotation;
        }
    }
}

/// Apply scheduled hits whose clip-synced moment has come: decrement the
/// target's vitals (the popup was already written with the same delay).
/// Death handling is deliberately absent — the Skills scene resets its
/// training dummy instead.
pub fn apply_pending_hits(
    time: Res<Time>,
    mut pending: ResMut<PendingHits>,
    mut vitals: Query<&mut EntityVitals>,
    mut player_vitals: ResMut<PlayerVitals>,
    players: Query<(), With<Player>>,
) {
    let now = time.elapsed_secs_f64();
    pending.0.retain(|hit| {
        if now < hit.at {
            return true;
        }
        if players.contains(hit.target) {
            player_vitals.hp = player_vitals.hp.saturating_sub(hit.amount);
        } else if let Ok(mut v) = vitals.get_mut(hit.target) {
            v.hp = v.hp.saturating_sub(hit.amount);
        }
        false
    });
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::core::hands::{hands_are_free, HandsAppExt};
    use crate::plugins::error_text::refusals_told;
    use crate::plugins::net::entities::NetworkEntities;
    use crate::plugins::player::motion_lock::MoveOrders;
    use crate::plugins::player::{ClipPriority, OneShotAttack, PlayerMoveOrder};
    use crate::plugins::siege_sides::tests::at_peace;

    /// A skilldata row from its columns, read the way the table reads it.
    fn skill_row(columns: Vec<String>) -> SkillDataRow {
        let table = sro_textdata::Table::<SkillDataRow>::parse(&columns.join("\t")).unwrap();
        table.into_rows().remove(0)
    }

    /// The core of the dedup: one keypress presents once, and the server's
    /// echo of that same cast presents nothing. Without this the clip restarts
    /// mid-swing and a second projectile, impact effect and set of sounds fire.
    #[test]
    fn the_servers_echo_of_a_predicted_cast_is_suppressed_once() {
        let mut predicted = PredictedCasts::default();
        predicted.record(7185, 100.0);
        assert!(predicted.claim_echo(7185, 100.1), "the echo is suppressed");
        assert!(
            !predicted.claim_echo(7185, 100.2),
            "only the first echo — a genuine re-cast must still present"
        );
    }

    /// A cast we never predicted is somebody else's, or one we skipped for
    /// being out of range. It must present normally.
    #[test]
    fn an_unpredicted_cast_is_never_suppressed() {
        let mut predicted = PredictedCasts::default();
        assert!(!predicted.claim_echo(7185, 100.0));
        // ...and a different skill's echo does not consume this one's record
        predicted.record(7185, 100.0);
        assert!(!predicted.claim_echo(7207, 100.1));
        assert!(predicted.claim_echo(7185, 100.1));
    }

    /// A prediction that never got its answer (a refused cast, or a very late
    /// packet) must not swallow a later, genuine presentation.
    #[test]
    fn a_stale_prediction_does_not_suppress() {
        let mut predicted = PredictedCasts::default();
        predicted.record(7185, 100.0);
        assert!(!predicted.claim_echo(7185, 100.0 + PREDICTION_WINDOW_SECS + 0.1));
    }

    /// A rejected cast is retried by re-issuing the same request; the stale
    /// record has to go or the retry's own echo would be swallowed.
    #[test]
    fn forgetting_a_rejected_cast_lets_the_retry_present() {
        let mut predicted = PredictedCasts::default();
        predicted.record(7185, 100.0);
        assert!(predicted.forget(7185), "there was a swing to retract");
        assert!(!predicted.claim_echo(7185, 100.1));
        // ...and forgetting a cast that was never predicted says so, which is
        // what stops its refusal from retracting somebody else's clip.
        assert!(!predicted.forget(7185), "nothing left to retract");
    }

    /// The blade force of Soul Cut Blade flies at its own 300 units a second, not at the 400 of
    /// its skilldata row. A cast that sends nothing off hits at once.
    #[test]
    fn a_projectile_flies_at_the_speed_of_its_row() {
        let flies = |act_type| {
            let mut row = [""; 28];
            let cells = [
                (1, "SKILL_A"),
                (2, "SHOT"),
                (13, act_type),
                (18, "blade.efp"),
            ];
            for (at, cell) in cells {
                row[at] = cell;
            }
            row[14] = "MOV_STRAIGHT,0,250,350";
            let sheet = format!(
                "#section\tskillaniset2\n1\t\tSKILL_A{}\n#section\tskilleffectset\n{}",
                "\t".repeat(24),
                row.join("\t")
            );
            let sheet = ClientSkillEffects::from_table(parse_skilleffect(&sheet).unwrap());
            projectile_flight_secs(sheet.get("SKILL_A").unwrap(), Some(400.0), 120.0)
        };
        assert_eq!(flies("AT_MOV_1TAR"), 0.4);
        assert_eq!(flies("AT_TARGET"), 0.0);
    }

    /// A bare swing for the queue tests.
    fn skill(owner: Entity, skill_id: u32) -> SkillSwing {
        OnlineSwingSpec::default().by(owner, skill_id, None)
    }

    /// A press inside the queue window is held until the cooldown ends, then
    /// handed back as an ordinary request; a newer press drops it.
    #[test]
    fn an_early_press_is_held_until_the_cooldown_ends() {
        let mut cooldowns = SkillCooldowns::default();
        cooldowns.0.insert(7, 10.3);
        let remaining = cooldowns.remaining(7, 10.0);
        assert!((remaining - 0.3).abs() < 1e-9);
        assert!(remaining <= PRESS_QUEUE_WINDOW_SECS);
        let mut queued = QueuedPress::default();
        queued.hold(7, None, 10.0 + remaining);
        assert!(queued.take_due(10.2).is_none());
        let request = queued.take_due(10.3).expect("due at the cooldown end");
        assert_eq!(request.skill_id, 7);
        assert!(queued.take_due(10.4).is_none(), "released once only");

        queued.hold(7, None, 11.0);
        queued.clear();
        assert!(queued.take_due(12.0).is_none());
    }

    fn timing_with_hits(started_at: f64, hits: &[f32]) -> SwingTiming {
        SwingTiming {
            started_at,
            charge_secs: 0.0,
            hit_times: hits.to_vec(),
            flight_secs: 0.0,
        }
    }

    /// **A combo is ONE animation.** Blood Chain's four segments all share the
    /// `SKILL_CH_SWORD_CHAIN_B` group, so they resolve one clip
    /// (`skill_ch_sword_chain_b.ban`, 2433 ms, hit events at 266/596/1198/1803
    /// ms). The continuations must attach to the clip already playing, taking
    /// the next hit event each — presenting them as their own swings restarted
    /// that clip four times, which is what the player saw.
    #[test]
    fn chain_continuations_ride_the_running_clip() {
        let caster = Entity::from_raw_u32(1).unwrap();
        let mut running = RunningSwings::default();
        running.begin(
            caster,
            Some(1),
            "SKILL_CH_SWORD_CHAIN_B".into(),
            timing_with_hits(0.0, &[0.266, 0.596, 1.198, 1.803]),
            2.433,
        );

        // the real wire arrivals: segments 2, 3 and 4 each take the next event
        for (segment, arrival, expected) in [(2, 0.18, 1), (3, 0.81, 2), (4, 1.47, 3)] {
            let (_, at) = running
                .claim_continuation(caster, segment, "SKILL_CH_SWORD_CHAIN_B", 1, arrival)
                .expect("a continuation of the running clip");
            assert_eq!(at, expected);
        }

        // A segment past the clip's last event CLAMPS to it. It stays damage,
        // never a fresh clip: failing here made the caller queue a new swing
        // and replay the whole 2433 ms combo.
        let (_, at) = running
            .claim_continuation(caster, 5, "SKILL_CH_SWORD_CHAIN_B", 1, 2.0)
            .expect("a surplus segment still rides the running clip");
        assert_eq!(at, 3, "clamped to the clip's last hit event");

        // Once the clip has actually stopped, the same skill is a NEW cast and
        // must animate again.
        assert!(running
            .claim_continuation(caster, 6, "SKILL_CH_SWORD_CHAIN_B", 1, 2.5)
            .is_none());
    }

    /// A different skill is never a continuation, however soon it arrives.
    #[test]
    fn a_different_skill_is_not_a_continuation() {
        let caster = Entity::from_raw_u32(1).unwrap();
        let mut running = RunningSwings::default();
        running.begin(
            caster,
            Some(1),
            "SKILL_CH_SWORD_CHAIN_B".into(),
            timing_with_hits(0.0, &[0.266, 0.596]),
            1.0,
        );
        assert!(running
            .claim_continuation(caster, 2, "SKILL_CH_SWORD_GEOMGI_A", 1, 0.1)
            .is_none());
    }

    /// Nor is the same segment once more: an ordinary blow comes again before the last one
    /// has played to its end, and has a clip of its own.
    #[test]
    fn the_same_blow_again_is_a_new_one() {
        let archer = Entity::from_raw_u32(1).unwrap();
        let mut running = RunningSwings::default();
        let timing = timing_with_hits(0.0, &[0.4]);
        running.begin(archer, Some(70), "SKILL_CH_BOW_BASE".into(), timing, 0.766);
        let again = running.claim_continuation(archer, 70, "SKILL_CH_BOW_BASE", 1, 0.7);
        assert!(again.is_none());
    }

    /// A finished clip must not swallow a later press of the same skill: the
    /// second press is a new cast and has to animate.
    #[test]
    fn a_finished_clip_is_not_continued() {
        let caster = Entity::from_raw_u32(1).unwrap();
        let mut running = RunningSwings::default();
        running.begin(
            caster,
            Some(1),
            "SKILL_CH_SWORD_CHAIN_B".into(),
            timing_with_hits(0.0, &[0.266, 0.596]),
            0.9,
        );
        // still playing
        assert!(running
            .claim_continuation(caster, 2, "SKILL_CH_SWORD_CHAIN_B", 1, 0.5)
            .is_some());
        // stopped
        assert!(running
            .claim_continuation(caster, 3, "SKILL_CH_SWORD_CHAIN_B", 1, 0.9)
            .is_none());
    }

    /// A clip with no combat-hit keytimes has nothing for a continuation to
    /// ride, so it is never one.
    #[test]
    fn a_clip_without_hit_events_is_not_continued() {
        let caster = Entity::from_raw_u32(1).unwrap();
        let mut running = RunningSwings::default();
        running.begin(caster, Some(1), "X".into(), timing_with_hits(0.0, &[]), 1.0);
        assert!(running.claim_continuation(caster, 2, "X", 1, 0.1).is_none());
    }

    /// A multi-hit segment consumes as many events as it carried, so the next
    /// segment does not land on one already used.
    #[test]
    fn a_multi_hit_segment_consumes_its_events() {
        let caster = Entity::from_raw_u32(1).unwrap();
        let mut running = RunningSwings::default();
        running.begin(
            caster,
            Some(1),
            "X".into(),
            timing_with_hits(0.0, &[0.1, 0.2, 0.3, 0.4, 0.5]),
            1.0,
        );
        let (_, at) = running.claim_continuation(caster, 2, "X", 2, 0.05).unwrap();
        assert_eq!(at, 1);
        let (_, at) = running.claim_continuation(caster, 3, "X", 1, 0.15).unwrap();
        assert_eq!(at, 3, "the two-hit segment took events 1 and 2");
    }

    /// The queue holds a swing while the body is busy and releases it the
    /// moment it frees — the authored durations are not the clip's length, so
    /// the body's own state is the only honest gate.
    #[test]
    fn the_queue_releases_when_the_body_is_free() {
        let caster = Entity::from_raw_u32(1).unwrap();
        let mut pending = PendingSwings::default();
        pending.offer(skill(caster, 6), 0.0);

        assert!(
            pending.drain_due(0.5, |_| false).is_empty(),
            "held while the body is playing something"
        );
        let released = pending.drain_due(1.0, |_| true);
        assert_eq!(released.first().expect("released").skill_id, Some(6));
    }

    /// Only one swing per caster per frame — releasing two would stack the
    /// second on the clip the first just started.
    #[test]
    fn the_queue_releases_one_swing_per_caster_per_call() {
        let caster = Entity::from_raw_u32(1).unwrap();
        let mut pending = PendingSwings::default();
        pending.offer(skill(caster, 6), 0.0);
        pending.offer(skill(caster, 7), 0.0);
        assert_eq!(pending.drain_due(1.0, |_| true).len(), 1);
        assert_eq!(pending.drain_due(1.1, |_| true).len(), 1);
        assert!(pending.drain_due(1.2, |_| true).is_empty());
    }

    /// The anti-stall valve: a body that never reports free still gets its
    /// swing (and its damage numbers) eventually.
    #[test]
    fn a_stuck_body_still_releases_at_the_deadline() {
        let caster = Entity::from_raw_u32(1).unwrap();
        let mut pending = PendingSwings::default();
        pending.offer(skill(caster, 6), 0.0);
        assert!(pending
            .drain_due(MAX_SWING_QUEUE_LAG_SECS - 0.01, |_| false)
            .is_empty());
        assert_eq!(
            pending.drain_due(MAX_SWING_QUEUE_LAG_SECS, |_| false).len(),
            1
        );
    }

    /// A blow takes the place of the one before it, and waits only for a cast to end. The same
    /// skill once more waits for nothing, but a later part of it does.
    #[test]
    fn a_swing_waits_for_the_cast_of_another_skill() {
        use crate::plugins::player::{ClipPriority, OneShotAttack};

        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<PendingSwings>()
            .init_resource::<RunningSwings>()
            .add_message::<SkillSwing>()
            .add_systems(Update, advance_pending_swings);
        let body = app.world_mut().spawn_empty().id();
        let owner = app.world_mut().spawn_empty().add_child(body).id();
        let mut running = app.world_mut().resource_mut::<RunningSwings>();
        let timing = timing_with_hits(0.0, &[]);
        running.begin(owner, Some(7), "BITE".into(), timing, 1.0);

        // The swings that go out, by whether they waited, while the body plays a clip of
        // that rank and the server tells of one more, or of none.
        let mut go_out = |playing: ClipPriority, one_more: Option<(&str, u32)>| {
            let world = app.world_mut();
            world.entity_mut(body).insert(OneShotAttack(playing));
            if let Some((codename, skill_id)) = one_more {
                let swing = SkillSwing {
                    codename: codename.into(),
                    ..skill(owner, skill_id)
                };
                world.resource_mut::<PendingSwings>().offer(swing, 0.0);
            }
            app.update();
            let mut swings = app.world_mut().resource_mut::<Messages<SkillSwing>>();
            swings.drain().map(|swing| swing.waited).collect::<Vec<_>>()
        };
        for (other, skill_id) in [("BLOW", 1), ("BITE", 8)] {
            let other = Some((other, skill_id));
            assert_eq!(go_out(ClipPriority::Action, other), [false]);
            assert_eq!(go_out(ClipPriority::Reaction, other), [false]);
            assert_eq!(go_out(ClipPriority::Cast, Some(("BITE", 7))), [false]);
            assert!(go_out(ClipPriority::Cast, other).is_empty());
            assert!(go_out(ClipPriority::Cast, None).is_empty());
            assert_eq!(go_out(ClipPriority::Action, None), [true]);
        }
    }

    /// Two casters never block each other — the queue is per body.
    #[test]
    fn casters_queue_independently() {
        let a = Entity::from_raw_u32(1).unwrap();
        let b = Entity::from_raw_u32(2).unwrap();
        let mut pending = PendingSwings::default();
        pending.offer(skill(a, 6), 0.0);
        pending.offer(skill(b, 6), 0.0);
        // only `b` reports free; `a` stays held
        let released = pending.drain_due(0.1, |swing| swing.owner == b);
        assert_eq!(released.len(), 1);
    }

    /// A burst longer than any authored chain is a desync; its tail is dropped
    /// rather than parking the body for seconds.
    #[test]
    fn the_queue_is_bounded() {
        let caster = Entity::from_raw_u32(1).unwrap();
        let mut pending = PendingSwings::default();
        for id in 0..100 {
            pending.offer(skill(caster, id), 0.0);
        }
        let mut released = 0;
        for step in 1..200 {
            released += pending.drain_due(step as f64, |_| true).len();
        }
        assert_eq!(
            released, MAX_CHAIN_STEPS as usize,
            "only the bounded queue's worth is ever replayed"
        );
    }

    /// The server breaks off a cast, and what its caster did before or does by now goes on.
    #[test]
    fn a_broken_cast_stops_only_its_own_swing() {
        let mut world = World::new();
        world.init_resource::<PendingSwings>();
        world.init_resource::<RunningSwings>();
        world.init_resource::<Messages<CancelSwing>>();
        let caster = world.spawn_empty().id();
        let (timing, name) = (timing_with_hits(0.0, &[]), "SPELL".to_owned());
        let mut running = world.resource_mut::<RunningSwings>();
        running.begin(caster, Some(7), name, timing, 2.0);
        let waits = SkillSwing {
            instance: Some(2),
            ..OnlineSwingSpec::default().by(caster, 7, None)
        };
        let mut pending = world.resource_mut::<PendingSwings>();
        pending.offer(waits, 0.0);

        let mut stops = |instance, skill_id, now| {
            let breaks =
                move |mut broken: BrokenCasts| broken.stop(instance, caster, skill_id, now);
            world.run_system_once(breaks).unwrap();
            let stopped = world
                .resource_mut::<Messages<CancelSwing>>()
                .drain()
                .count();
            let waiting = world.resource::<PendingSwings>().casters[&caster]
                .queued
                .len();
            (stopped, waiting)
        };
        assert_eq!(stops(1, 6, 0.5), (0, 1));
        assert_eq!(stops(1, 7, 2.5), (0, 1));
        // The one that still waits for the body never begins.
        assert_eq!(stops(2, 7, 0.5), (0, 0));
        assert_eq!(stops(1, 7, 0.5), (1, 0));
        assert_eq!(stops(1, 7, 0.5), (0, 0));
    }

    /// A refusal retracts the swing it refused — and ONLY that one.
    ///
    /// `cancel_swings` stops whatever clip the body is currently playing, so a
    /// `CancelSwing` written for a cast we never predicted lands on the skill
    /// that IS running. That is what made a second skill press (or a press of
    /// one still on cooldown) cut the first skill's animation while its damage
    /// numbers and hit effects, timed off that clip, still played out.
    #[test]
    fn a_refusal_retracts_only_a_swing_we_predicted() {
        /// Returns how many `CancelSwing` messages a refusal of skill 7185
        /// produces, given whether that keypress played an optimistic swing.
        fn cancels_for(refused: Action, predict: bool) -> usize {
            let mut app = App::new();
            app.init_resource::<PredictedCasts>()
                .insert_resource(EquippedWeapon {
                    blow: Some(7185),
                    ..Default::default()
                })
                .add_message::<ActionRefused>()
                .add_message::<CancelSwing>()
                .add_systems(Update, retract_refused_casts);
            app.world_mut().spawn(Player);
            if predict {
                app.world_mut()
                    .resource_mut::<PredictedCasts>()
                    .record(7185, 0.0);
            }
            app.world_mut().write_message(ActionRefused(refused));
            app.update();
            app.world_mut()
                .resource_mut::<bevy::ecs::message::Messages<CancelSwing>>()
                .drain()
                .count()
        }

        let cast = Action::Cast {
            skill_id: 7185,
            target: None,
        };
        assert_eq!(
            cancels_for(cast, true),
            1,
            "a refused cast we DID predict must retract its swing"
        );
        assert_eq!(
            cancels_for(cast, false),
            0,
            "a refused cast we never predicted must not touch the body"
        );
        // A refused attack goes the same way with the blow of the weapon.
        let attack = Action::Attack(Entity::from_raw_u32(1).unwrap());
        assert_eq!(
            [true, false].map(|predict| cancels_for(attack, predict)),
            [1, 0]
        );
        // A refused pickup animates nothing through this path, so it
        // must never reach for the body either.
        let pickup = Action::Pickup(Entity::from_raw_u32(1).unwrap());
        assert_eq!(
            cancels_for(pickup, true),
            0,
            "only swings are retracted here"
        );
    }

    /// Real chain rows from the user's `skilldata_5000.txt`:
    /// `SKILL_CH_SWORD_CHAIN_F_1S_01` (7185, chain → 7207, cast 256ms,
    /// duration 340ms) → `_2S_01` (7207, chain → 7229, duration 1188ms) →
    /// `_3S_01` (7229, chain → 7251, duration 464ms).
    fn chain_row(chain_code: &str, preparing: &str, casting: &str, duration: &str) -> SkillDataRow {
        let mut fields = vec![String::from("0"); 119];
        fields[9] = chain_code.to_string();
        fields[11] = preparing.to_string();
        fields[12] = casting.to_string();
        fields[13] = duration.to_string();
        skill_row(fields)
    }

    #[test]
    fn chain_follow_up_walks_the_chaincode_and_stops_at_the_last_segment() {
        let head = chain_row("7207", "0", "256", "340");
        assert_eq!(chain_follow_up(&head, MAX_CHAIN_STEPS), Some(7207));
        // last segment of a chain: col 9 is 0
        let last = chain_row("0", "0", "0", "464");
        assert_eq!(chain_follow_up(&last, MAX_CHAIN_STEPS), None);
        // spent budget stops an authored cycle
        assert_eq!(chain_follow_up(&head, 0), None);
    }

    #[test]
    fn chain_segment_window_is_charge_plus_action_duration() {
        // 7185: preparing 0 + casting 256 + duration 340
        assert!((segment_secs(&chain_row("7207", "0", "256", "340")) - 0.596).abs() < 1e-6);
        // 7207: a pure 1188ms continuation swing
        assert!((segment_secs(&chain_row("7229", "0", "0", "1188")) - 1.188).abs() < 1e-6);
    }

    /// 0x3077's per-entry record is UNVERIFIED (the only capture has both
    /// lists empty), so a replayed remaining time is clamped to the skill's
    /// own `Action_ReuseDelay` — a wrong unit can then cost at most one full
    /// reuse delay instead of parking the skill for hours.
    #[test]
    fn cooldown_replay_is_clamped_to_the_skills_reuse_delay() {
        // in range: taken as-is
        assert_eq!(replay_remaining_ms(1_200, 3_000), 1_200);
        // over the ceiling (e.g. seconds misread as ms, or a stale entry)
        assert_eq!(replay_remaining_ms(3_000_000, 3_000), 3_000);
        // a skill with no reuse delay can never be on cooldown
        assert_eq!(replay_remaining_ms(5_000, 0), 0);
        assert_eq!(replay_remaining_ms(0, 3_000), 0);
    }

    /// How `BITE_CLON` looks, a copy of `BITE` with times of its own, on this tab of the skill
    /// window. `BITE` has these clips, ready, wait and shot, and an effect in this phase.
    fn look_of_copy(clips: [&str; 3], tab: &str, phase: &str) -> Option<OnlineSwingSpec> {
        let row = |code: &str, original: &str, casting: &str| {
            let mut row = vec![String::from("0"); 119];
            row[3] = code.into();
            row[5] = "xxx".into(); // no group
            row[6] = original.into();
            row[11] = "200".into();
            row[12] = casting.into();
            row[57] = tab.into();
            skill_row(row)
        };
        let bite = (3, row("BITE", "0", "500"));
        let copy = (4, row("BITE_CLON", "3", "700"));
        let skills = ClientSkillData::from_rows([bite, copy]);
        let mut aniset = [""; 27];
        aniset[0] = "1";
        aniset[2] = "BITE";
        aniset[7..10].copy_from_slice(&clips);
        let mut effect = [""; 28];
        [effect[1], effect[2], effect[18]] = ["BITE", phase, "bite.efp"];
        let sheet = format!(
            "#section\tskillaniset2\n{}\n#section\tskilleffectset\n{}",
            aniset.join("\t"),
            effect.join("\t")
        );
        let effects = ClientSkillEffects::from_table(parse_skilleffect(&sheet).unwrap());
        resolve_online_swing(4, &skills, &effects)
    }

    /// The swing of a copy in the skill window.
    fn copied_swing(clips: [&str; 3]) -> OnlineSwingSpec {
        look_of_copy(clips, "0", "ACT_L").unwrap()
    }

    /// What strikes and stays out of the skill window is an ordinary blow, with any of its
    /// clips. The skills of a harp strike as well.
    #[test]
    fn an_ordinary_blow_does_nothing_but_strike() {
        let blow = |clips, tab| look_of_copy(clips, tab, "SHOT").unwrap().blow;
        assert!(blow(["none", "none", "ANI_ATTACK1,ANI_ATTACK2"], "255"));
        assert!(!blow(["none", "none", "ANI_ATTACK1"], "3"));
        assert!(!blow(["ANI_READY01", "none", "ANI_ATTACK1"], "255"));
        assert!(!blow(["none", "none", "ANI_SKILL_1"], "255"));

        let clips = (0..64).filter_map(|_| {
            let clips = ["none", "none", "ANI_ATTACK1,ANI_ATTACK2"];
            look_of_copy(clips, "255", "SHOT").unwrap().anim_type
        });
        let clips: std::collections::BTreeSet<u32> = clips.collect();
        assert_eq!(Vec::from_iter(clips), [2, 5]);
    }

    /// A tower has no clip, but what it shoots flies. What only lasts is no swing.
    #[test]
    fn a_shot_without_a_clip_is_a_swing_too() {
        let none = ["none"; 3];
        assert!(look_of_copy(none, "255", "SHOT").is_some());
        assert!(look_of_copy(none, "255", "ACT_L").is_none());
    }

    /// `skilleffect.txt` has nothing under the name of a copy, so it is shown as its original
    /// is. The times stay its own.
    #[test]
    fn a_copied_skill_looks_like_its_original() {
        let swing = copied_swing(["ANI_READY01", "ANI_WAIT01", "ANI_ATTACK2"]);
        assert_eq!(swing.codename, "BITE");
        assert_eq!(swing.anim_type, slot_to_anim_type("ANI_ATTACK2"));
        assert_eq!((swing.charge_secs, swing.preparing_secs), (0.9, 0.2));
    }

    /// A shot starts at once, or when the clip before it is over. Only one that has to wait
    /// is held back for the casting time.
    #[test]
    fn only_a_clip_before_the_shot_holds_it_back() {
        let wind_up = |clips| {
            let swing = copied_swing(clips);
            (swing.charge_secs, swing.preparing_secs)
        };
        assert_eq!(wind_up(["none", "none", "ANI_ATTACK2"]), (0.0, 0.0));
        assert_eq!(wind_up(["ANI_READY01", "none", "ANI_ATTACK2"]), (0.2, 0.2));
        assert_eq!(wind_up(["none", "ANI_WAIT01", "ANI_ATTACK2"]), (0.9, 0.2));
    }

    #[test]
    fn who_clicked_the_ground_during_a_cast_strikes_no_more_after_it() {
        for clicked in [false, true] {
            let mut app = App::new();
            app.init_resource::<Time>()
                .init_resource::<HeldMoveOrder>()
                .add_message::<LocalCastEnded>()
                .add_message::<AttackOrder>()
                .add_message::<PlayerMoveOrder>()
                .add_systems(Update, resume_auto_attack);
            let world = app.world_mut();
            world.spawn((Player, children![OneShotAttack(ClipPriority::Cast)]));
            let target = world.spawn(EntityVitals { hp: 1, max_hp: 1 }).id();
            world.insert_resource(AutoAttackResume(Some(PendingResume {
                target,
                at: None,
                expires_at: 1.0,
            })));
            if clicked {
                let click = |mut orders: MoveOrders| orders.go_to(Vec3::X);
                world.run_system_once(click).expect("a click");
            }
            world.write_message(LocalCastEnded);
            app.update();
            let attacks = app.world().resource::<Messages<AttackOrder>>();
            assert_eq!(attacks.is_empty(), clicked);
        }
    }

    /// An app that casts from these rows, their ids from 1 on.
    fn cast_app<const N: usize>(rows: [Vec<String>; N]) -> App {
        let rows = (1..).zip(rows).map(|(id, row)| (id, skill_row(row)));
        let mut app = App::new();
        at_peace(&mut app);
        app.insert_resource(crate::plugins::textdata::Tables {
            skill_data: ClientSkillData::from_rows(rows),
            ..Default::default()
        })
        .init_resource::<Time>()
        .init_resource::<SkillBook>()
        .init_resource::<EquippedWeapon>()
        .init_resource::<PlayerVitals>()
        .init_resource::<SkillCooldowns>()
        .init_resource::<AutoAttackResume>()
        .init_resource::<ActiveAttack>()
        .init_resource::<ActionSlot>()
        .init_resource::<ChainCast>()
        .init_resource::<PredictedCasts>()
        .init_resource::<QueuedPress>()
        .init_resource::<NetworkEntities>()
        .init_resource::<ButtonInput<KeyCode>>()
        .add_message::<CastRequest>()
        .add_message::<SkillSwing>()
        .add_message::<Refusal>()
        .add_systems(Update, dispatch_casts.run_if(hands_are_free));
        app.world_mut().spawn(Player);
        app
    }

    /// A castable skill that hits monsters.
    fn attack_columns() -> Vec<String> {
        let mut attack = vec![String::from("0"); 119];
        attack[8] = "2".into(); // castable
        attack[22] = "1".into(); // needs a target
        attack[29] = "1".into(); // targets enemy monsters
        attack
    }

    /// A skill that helps another, and its caster if `own` is 1.
    fn aid_columns(own: &str) -> Vec<String> {
        let mut aid = vec![String::from("0"); 119];
        aid[8] = "2".into(); // castable
        aid[22] = "1".into(); // needs a target
        aid[26] = own.into(); // may target its caster
        aid[27] = "1".into(); // targets allies
        aid
    }

    /// Offline the cast gates tell what they turn down: a skill costing more MP
    /// than the player has, and an attack with nothing selected.
    #[test]
    fn a_cast_our_own_gates_refuse_is_told() {
        let mut costly = attack_columns();
        costly[53] = "10".into(); // MP cost, the player has 0
        let mut app = cast_app([costly, attack_columns()]);
        app.insert_resource(LocalCombat::default());
        for skill_id in [1, 2] {
            app.world_mut().write_message(CastRequest {
                skill_id,
                target: None,
            });
        }
        app.update();

        assert_eq!(
            refusals_told(&mut app),
            [SKILL_NOT_ENOUGH_MP, SKILL_NO_TARGET].map(Refusal::SkillUse)
        );
    }

    /// In the game too: an attack with nothing selected is told, and neither
    /// swings nor asks the server, which leaves such a request unanswered. So is a
    /// skill for others alone.
    #[test]
    fn a_cast_without_a_target_stays_here() {
        let mut app = cast_app([attack_columns(), aid_columns("0")]);
        for skill_id in [1, 2] {
            app.world_mut().write_message(CastRequest {
                skill_id,
                target: None,
            });
        }
        app.update();

        assert_eq!(
            refusals_told(&mut app),
            [Refusal::SkillUse(SKILL_NO_TARGET); 2]
        );
        assert!(app.world().resource::<Messages<SkillSwing>>().is_empty());
    }

    /// A cast shows as soon as its key is pressed, but not a leap, as only the server says where
    /// that goes.
    #[test]
    fn a_leap_shows_nothing_before_the_server_answers() {
        let letters = |key: &str| key.bytes().fold(0, |n, b| n << 8 | u32::from(b));
        for (key, shows) in [
            ("att", true),
            ("tele", false),
            ("tel2", false),
            ("tel3", false),
        ] {
            let mut columns = vec![String::from("0"); 119];
            columns[5] = "LOOK".into();
            columns[8] = "2".into(); // castable
            columns[69] = letters(key).to_string();
            let mut app = cast_app([columns]);
            let mut look = [""; 27];
            (look[0], look[2], look[9]) = ("1", "LOOK", "ANI_SKILL_1");
            let sheet = format!("#section\tskillaniset2\n{}", look.join("\t"));
            app.world_mut().resource_mut::<Tables>().skill_effects =
                ClientSkillEffects::from_table(parse_skilleffect(&sheet).unwrap());
            app.world_mut().write_message(CastRequest {
                skill_id: 1,
                target: None,
            });
            app.update();

            let swings = app.world().resource::<Messages<SkillSwing>>();
            assert_eq!(!swings.is_empty(), shows, "{key}");
        }
    }

    /// The skill has no target, which is told once it is looked at.
    #[test]
    fn nobody_casts_with_busy_hands() {
        #[derive(Resource)]
        struct Trade;
        let mut app = cast_app([attack_columns()]);
        app.hold_hands_while(resource_exists::<Trade>);
        let looked_at = |app: &mut App| {
            app.world_mut().write_message(CastRequest {
                skill_id: 1,
                target: None,
            });
            app.update();
            refusals_told(app).len()
        };
        app.insert_resource(Trade);
        assert_eq!(looked_at(&mut app), 0);
        app.update();
        app.world_mut().remove_resource::<Trade>();
        assert_eq!(looked_at(&mut app), 1);
    }

    /// An attack goes to a monster, but not to a player that did nothing.
    #[test]
    fn an_attack_spares_who_is_no_foe() {
        for (kind, attacks) in [(RemoteEntity::Monster, true), (RemoteEntity::Player, false)] {
            let mut app = cast_app([attack_columns()]);
            let target = app.world_mut().spawn(kind).id();
            app.world_mut().write_message(CastRequest {
                skill_id: 1,
                target: Some(target),
            });
            app.update();
            let attacked = app.world().resource::<ActiveAttack>().target;
            assert_eq!(attacked, Some(target).filter(|_| attacks));
            assert!(refusals_told(&mut app).is_empty());
        }
    }

    /// A skill that helps others goes to the selected player. With a monster, the
    /// caster or nothing selected it goes to its caster, if it may.
    #[test]
    fn a_skill_that_helps_others_goes_to_a_player() {
        let mut world = World::new();
        let [caster, player, monster] = std::array::from_fn(|_| world.spawn_empty().id());
        // One that names foes too, but does them no harm.
        let mut link = aid_columns("0");
        (link[29], link[30]) = ("1".into(), "1".into());
        link[69] = u32::from_be_bytes(*b"lkdh").to_string();
        for (columns, otherwise) in [
            (aid_columns("1"), Some(caster)),
            (aid_columns("0"), None),
            (link, None),
        ] {
            let row = skill_row(columns);
            let targets = [Some(player), Some(monster), Some(caster), None]
                .map(|selected| wire_target(&row, selected, |e| e == player, Some(caster)));
            assert_eq!(targets, [Some(player), otherwise, otherwise, otherwise]);
        }
    }

    /// Nobody attacks themselves, whoever is selected.
    #[test]
    fn an_attack_never_goes_to_its_caster() {
        let mut world = World::new();
        let [caster, monster] = std::array::from_fn(|_| world.spawn_empty().id());
        let row = skill_row(attack_columns());
        let targets = [monster, caster]
            .map(|selected| wire_target(&row, Some(selected), |_| false, Some(caster)));
        assert_eq!(targets, [Some(monster), None]);
    }

    /// The server ends the attack for a cast on a player, so the client no longer
    /// follows the monster.
    #[test]
    fn a_cast_on_a_player_ends_the_attack() {
        let mut app = cast_app([aid_columns("0")]);
        let [monster, player] = [RemoteEntity::Monster, RemoteEntity::Player]
            .map(|kind| app.world_mut().spawn(kind).id());
        app.world_mut().resource_mut::<ActiveAttack>().target = Some(monster);
        app.world_mut().write_message(CastRequest {
            skill_id: 1,
            target: Some(player),
        });
        app.update();

        assert_eq!(app.world().resource::<ActiveAttack>().target, None);
    }
}
