//! Status effects: incapacitating debuffs (stun/freeze) and timed
//! self-buffs with their looping aura effects.
//!
//! Two sources, and they are not equally good. **Online the wire wins**: the
//! 0x3057 bad-status block is an absolute per-entity ailment bitmask, decoded
//! into `net::entities::EntityAilments` and presented by
//! [`sync_ailment_effects`] at the bottom of this file. That is the
//! authoritative path for monsters and the local player alike.
//!
//! The skilldata path below is the OFFLINE simulation's, and it rests on
//! weaker evidence: only `'st' <duration_ms> <prob%> <level>` (stun) is
//! corpus-verified. `'fz'/'fb'/'es'/'bu'` — freeze / frostbite / electric
//! shock / burn — have **inferred names**
//! (`docs/re/gamedata/textdata-effect-option-tables.md`). Treat what it
//! produces as a demo, not as fact. The local simulation applies them
//! deterministically (no
//! probability roll — documented simplification, so a stun skill always
//! demonstrably stuns). Incapacitated entities stop moving, stop facing,
//! and get their in-flight one-shot cast cancelled by the player plugin;
//! the cast pipeline refuses new casts from an incapacitated caster.
//! Self-buffs hold an [`AppliedBuff`] with the skill's `'dura'` duration
//! and own their ACT_S burst / ACT_L loop emissions, despawned on expiry.

use std::collections::HashMap;

use bevy::prelude::*;
use packets::agent::ingame::{Ailment, BadStatus};
use packets::agent::prelude::BuffRemainTime;

use super::falcon;
use super::tempo::TurnedToStone;
use crate::assets::textdata::effectsound::SoundAddress;
use crate::assets::textdata::skilldata::SkillDataRow;
use crate::assets::textdata::skilleffect::{EffectPhase, SkillEmission, SkillEntry};
use crate::commands::SkeletonBinding;
use crate::plugins::animation_sounds::WorldSound;
use crate::plugins::combat::{FaceTarget, TimedEffect};
use crate::plugins::dynamic_resource_loader::{MirroredResource, UnloadedResource};
use crate::plugins::effects::spawn::DelayedEffect;
use crate::plugins::effects::OneShotEffect;
use crate::plugins::net::entities::{EntityAilments, RemoteMovement};
use crate::plugins::net::own_ailments::key_part;
use crate::plugins::player::{Player, PlayerCommands};
use crate::plugins::skills::cast::SkillSwingStarted;
use crate::plugins::skills::hold::hold;
use crate::plugins::skills::sounds::{sound_in, DelayedSound};
use crate::plugins::textdata::Tables;

/// Stunned: no movement, no casting, current cast cancelled.
#[derive(Component)]
pub struct Stunned(pub Timer);

/// Frozen: same incapacitation as stun (visual distinction comes later).
#[derive(Component)]
pub struct Frozen(pub Timer);

/// Query filter matching any incapacitating status.
pub type IncapacitatedFilter = Or<(With<Stunned>, With<Frozen>)>;

/// Fallback duration for status params that carry no duration argument
/// (freeze & co.).
const STATUS_FALLBACK_SECS: f32 = 5.0;

/// One active self-buff on an entity, owning its aura effect wrappers.
pub struct BuffInstance {
    /// The skill's group, one buff whatever its level. The entity's own end of a link
    /// has its instance after it, for the ends of a skill run beside each other.
    pub codename: String,
    pub timer: Timer,
    /// Spawned ACT_L loop wrappers, despawned when the buff expires
    /// (ACT_S bursts clean themselves up via [`TimedEffect`]).
    pub loop_effects: Vec<Entity>,
    /// The skill's icon (`media://icon/...`), shown on the magic state
    /// board next to the player mini info.
    pub icon: Option<String>,
    /// The server's buff-instance id (0xB0BD), what the assumed 0xB072
    /// removal references; `None` for purely local applications.
    pub instance_id: Option<u32>,
    /// The skill it was cast from, which a request to end it names. The
    /// codename does not tell: all levels of a skill share it.
    pub skill_id: Option<u32>,
    /// What the entity holds with its end of a link (0xB0BE).
    pub partner: Option<Partner>,
}

impl BuffInstance {
    /// `None` for a buff without an end of its own.
    pub fn seconds_left(&self) -> Option<f32> {
        let is_endless = self.timer.duration().as_secs_f32() == PERMANENT_BUFF_SECS;
        (!is_endless).then(|| self.timer.remaining_secs())
    }
}

/// What a link holds: a character, or a trap, which has no name.
#[derive(Clone, Debug, PartialEq)]
pub struct Partner {
    pub uid: u32,
    pub name: String,
}

/// An entity's active buffs: the local player's and, online, every networked
/// entity's (0xB0BD/0xB072 and the spawn record keep them current).
#[derive(Component, Default)]
pub struct ActiveBuffs(pub Vec<BuffInstance>);

/// Read the row's status params and insert the matching debuff components
/// on `target`. Deterministic: any listed status applies.
pub fn apply_status_effects(commands: &mut Commands, row: &SkillDataRow, target: Entity) {
    if let Some(duration) = row.param_after("st") {
        let secs = (duration as f32 / 1000.0).max(0.1);
        info!("skills: stunning target for {secs:.1}s");
        commands
            .entity(target)
            .insert(Stunned(Timer::from_seconds(secs, TimerMode::Once)));
    }
    // freeze/frostbite share the frozen presentation; shock stuns briefly
    if row.param_after("fz").is_some() || row.param_after("fb").is_some() {
        info!("skills: freezing target for {STATUS_FALLBACK_SECS}s");
        commands.entity(target).insert(Frozen(Timer::from_seconds(
            STATUS_FALLBACK_SECS,
            TimerMode::Once,
        )));
    }
    if row.param_after("es").is_some() {
        info!("skills: shocking target");
        commands
            .entity(target)
            .insert(Stunned(Timer::from_seconds(2.0, TimerMode::Once)));
    }
}

/// While stunned/frozen: stop server-style movement and target facing; stop
/// the local player's click-to-move. (One-shot cast cancellation lives in
/// the player plugin, which owns the wrapper animation state.)
pub fn enforce_incapacitation(
    mut afflicted: Query<
        (
            Entity,
            Option<&mut RemoteMovement>,
            Has<Player>,
            Has<FaceTarget>,
        ),
        IncapacitatedFilter,
    >,
    mut player_commands: ResMut<PlayerCommands>,
    mut commands: Commands,
) {
    // Every write is guarded: this runs each frame of a stun, and an
    // unconditional one change-flags the movement and queues a command per
    // afflicted entity per frame for state that was cleared on the first.
    for (entity, movement, is_player, facing) in afflicted.iter_mut() {
        if let Some(mut movement) = movement {
            if movement.target.is_some() {
                movement.target = None;
            }
        }
        if is_player {
            player_commands.stop();
        }
        if facing {
            commands.entity(entity).remove::<FaceTarget>();
        }
    }
}

/// Tick status timers and drop expired components.
pub fn expire_status_effects(
    time: Res<Time>,
    mut stunned: Query<(Entity, &mut Stunned)>,
    mut frozen: Query<(Entity, &mut Frozen)>,
    mut commands: Commands,
) {
    for (entity, mut status) in stunned.iter_mut() {
        if status.0.tick(time.delta()).just_finished() {
            commands.entity(entity).remove::<Stunned>();
        }
    }
    for (entity, mut status) in frozen.iter_mut() {
        if status.0.tick(time.delta()).just_finished() {
            commands.entity(entity).remove::<Frozen>();
        }
    }
}

/// Spawn `emission` on `wrapper`, anchored to its authored bone (pelvis/waist/hand)
/// with the raw offset, inheriting the single character mirror — the same recipe as
/// `cast::spawn_cast_effects` and the always-on effect path; falls back to
/// the wrapper when the bone is unnamed. The balloons and the flag of a buff are models.
pub(crate) fn spawn_emission<'a>(
    emission: &SkillEmission,
    wrapper: Entity,
    skeletons: &Query<&SkeletonBinding>,
    asset_server: &AssetServer,
    commands: &'a mut Commands,
) -> EntityCommands<'a> {
    let bone = |binding: &SkeletonBinding| {
        let bone = emission.start_bone.as_ref()?;
        binding.bones.get(bone).copied()
    };
    let anchor = skeletons.get(wrapper).ok().and_then(bone);
    let file = &emission.efp_path;
    let mut effect = commands.spawn((
        Transform::from_translation(emission.start_offset).with_rotation(emission.turn),
        Visibility::Inherited,
        Name::new(format!("skill effect: {file}")),
        ChildOf(anchor.unwrap_or(wrapper)),
    ));
    if file.ends_with(".bsr") {
        let model = asset_server.load(format!("data://{file}"));
        effect.insert((UnloadedResource(model), MirroredResource));
    } else {
        effect.insert(DelayedEffect {
            handle: asset_server.load(format!("particles://{file}")),
            timer: Timer::from_seconds(0.0, TimerMode::Once),
        });
    }
    effect.insert(emission.size);
    hold(&mut effect, emission);
    effect
}

/// Spawn a buff's ACT_S burst + ACT_L loop emissions on `wrapper`, with their
/// sounds. Returns the loop wrappers (the caller despawns them when the buff
/// ends); ACT_S bursts clean themselves up via [`TimedEffect`] and play once
/// ([`OneShotEffect`]). A falcon is among the loops ([`falcon`]).
pub(crate) fn spawn_buff_auras(
    entry: &SkillEntry,
    wrapper: Entity,
    skeletons: &Query<&SkeletonBinding>,
    asset_server: &AssetServer,
    commands: &mut Commands,
) -> Vec<Entity> {
    let begin = EffectPhase::ActS;
    spawn_buff_phase(entry, begin, wrapper, skeletons, asset_server, commands);
    let runs = EffectPhase::ActL;
    spawn_buff_phase(entry, runs, wrapper, skeletons, asset_server, commands)
}

/// The phases of a buff as it begins and while it runs. The caster of an aura has others than
/// whom it reaches: the circle around a bard is around nobody else [F OpenVSRO, e404152d5].
fn phases(casts_aura: bool) -> [EffectPhase; 2] {
    match casts_aura {
        true => [EffectPhase::ActOs, EffectPhase::ActOl],
        false => [EffectPhase::ActS, EffectPhase::ActL],
    }
}

/// The sound that `skill` makes on `body` as it begins, next to those of its rows: hiding has
/// none there [F OpenVSRO, e404152d5].
fn sound_begin(skill: &str, tables: &Tables, body: Entity, commands: &mut Commands) {
    let address = SoundAddress::new("PLAYER", "SND_ACTIVATE").with_skill(skill);
    if let Some(row) = tables.effect_sounds.sounds(&address).first() {
        let sound = WorldSound {
            emitter: body,
            path: row.path.clone(),
            volume: row.gain(),
            varied: false,
        };
        commands.spawn((DelayedSound::new(0.0, sound), ChildOf(body)));
    }
}

/// One phase of a buff, and what it spawned. Only loops last.
pub(crate) fn spawn_buff_phase(
    entry: &SkillEntry,
    phase: EffectPhase,
    wrapper: Entity,
    skeletons: &Query<&SkeletonBinding>,
    asset_server: &AssetServer,
    commands: &mut Commands,
) -> Vec<Entity> {
    for sound in entry.sounds.iter().filter(|sound| sound.phase == phase) {
        let delay = sound.delay_ms as f32 / 1000.0;
        sound_in(delay, wrapper, &sound.path, commands);
    }
    let mut effects = Vec::new();
    if phase == EffectPhase::ActL {
        let changes = entry.changes.iter();
        effects.extend(changes.map(|&change| commands.spawn((change, ChildOf(wrapper))).id()));
    }
    for emission in entry.emissions.iter().filter(|row| row.phase == phase) {
        if emission.mover {
            let (model, impact) = (&emission.efp_path, entry.aniset.damage_efp.clone());
            effects.push(falcon::call(model, impact, wrapper, asset_server, commands));
            continue;
        }
        let mut spawned = spawn_emission(emission, wrapper, skeletons, asset_server, commands);
        if !phase.lasts() {
            spawned.insert((TimedEffect::new(6.0), OneShotEffect));
        }
        effects.push(spawned.id());
    }
    effects
}

/// Self-buff application, piggybacking on the swing-start report so the
/// aura effects anchor on the caster's loaded body wrapper: skills that run on
/// their caster hold an [`AppliedBuff`]-style entry for their `'dura'`
/// and spawn their ACT_S burst + ACT_L loop emissions. Re-casting an
/// active buff refreshes its timer.
pub fn apply_self_buffs(
    mut started: MessageReader<SkillSwingStarted>,
    tables: Res<Tables>,
    mut buffs: Query<&mut ActiveBuffs>,
    skeletons: Query<&SkeletonBinding>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let skill_data = &tables.skill_data;
    let skill_effects = &tables.skill_effects;
    for swing in started.read() {
        let Some(entry) = skill_effects.get(&swing.codename) else {
            continue;
        };
        // A buff has 3 in column 68, and one on its caster asks for no target —
        // imbues (activity 1) carry all-zero target columns, so a positive
        // `targets_self` requirement would miss them. Any other skill, like a
        // heal, is shown on whom its 0xB0BD names, when that comes. The EXACT
        // row (via the swing's skill id) wins: the codename scan lands on an
        // arbitrary level of the group, giving the wrong 'dura'/icon for
        // leveled buffs.
        let row = swing
            .skill_id
            .and_then(|id| skill_data.get(&(id as i32)))
            .or_else(|| {
                skill_data.data().and_then(|data| {
                    data.values()
                        .find(|r| r.basic_group() == Some(swing.codename.as_str()))
                })
            });
        let buff = row.filter(|r| r.column_68() == 3 && !r.target_required());
        let Some(buff) = buff else {
            continue;
        };
        let duration = buff_secs(buff);

        // re-cast of an active buff just refreshes its timer (only the
        // timer: an adopted 0xB0BD instance_id must survive the refresh)
        if let Ok(mut active) = buffs.get_mut(swing.owner) {
            if let Some(existing) = active
                .0
                .iter_mut()
                .find(|buff| buff.codename == swing.codename)
            {
                existing.timer = Timer::from_seconds(duration, TimerMode::Once);
                continue;
            }
        }

        sound_begin(&swing.codename, &tables, swing.wrapper, &mut commands);
        let [_, loop_effects] = phases(buff.param("efta").is_some()).map(|phase| {
            spawn_buff_phase(
                entry,
                phase,
                swing.wrapper,
                &skeletons,
                &asset_server,
                &mut commands,
            )
        });
        info!(
            "skills: buff {} active for {duration:.1}s ({} loop effects)",
            swing.codename,
            loop_effects.len()
        );
        let instance = BuffInstance {
            codename: swing.codename.clone(),
            timer: Timer::from_seconds(duration, TimerMode::Once),
            loop_effects,
            icon: row.and_then(|r| r.icon_path()),
            instance_id: None,
            skill_id: swing.skill_id,
            partner: None,
        };
        push_buff_instance(&mut buffs, &mut commands, swing.owner, instance);
    }
}

/// Push or refresh (by codename) a buff on `owner`. A re-application only
/// rewrites the timer and adopts a wire instance id — existing loop effects
/// and icon stay, so a 0xB0BD following our own cast's [`apply_self_buffs`]
/// entry MERGES instead of duplicating (the incoming duplicate's loop
/// effects are despawned).
pub(crate) fn push_buff_instance(
    buffs: &mut Query<&mut ActiveBuffs>,
    commands: &mut Commands,
    owner: Entity,
    instance: BuffInstance,
) {
    if let Ok(mut active) = buffs.get_mut(owner) {
        if let Some(existing) = active
            .0
            .iter_mut()
            .find(|buff| buff.codename == instance.codename)
        {
            existing.timer = instance.timer;
            if instance.instance_id.is_some() {
                existing.instance_id = instance.instance_id;
                existing.skill_id = instance.skill_id;
            }
            for effect in instance.loop_effects {
                if let Ok(mut e) = commands.get_entity(effect) {
                    e.despawn();
                }
            }
            return;
        }
        active.0.push(instance);
    } else {
        // Through the deferred entry, not `insert`: a second buff for the same
        // new owner in the same frame (a spawn record carrying several) would
        // otherwise overwrite the first, since `get_mut` above cannot see a
        // component that is still a queued command.
        commands
            .entity(owner)
            .entry::<ActiveBuffs>()
            .or_default()
            .and_modify(move |mut active| active.0.push(instance));
    }
}

/// Buffs the server never timed and skilldata gives no `'dura'` for are
/// treated as permanent-until-removed: a day-long Timer keeps the gauge/expiry
/// machinery untouched (infinite `Duration`s panic, and an `Option<Timer>`
/// would ripple through expire_buffs for no visible gain — the board gauge
/// simply reads full).
///
/// A placeholder, not an estimate, and 0x3206 is why it is no longer the answer
/// for the buffs that have one: of the 114 captured remaining times
/// (`packet_dump/0x3206.log`, 20898000…256516000 ms = 5.80 h…71.25 h) exactly
/// one sits within 1% of 24 h. It now only covers the gap until a refresh
/// arrives.
pub const PERMANENT_BUFF_SECS: f32 = 24.0 * 3600.0;

/// A buff's time, from its 0x3206 or its row, as Timer seconds.
///
/// No conversion of the time base is needed and that is the point: the wire
/// value counts down with time spent in the game, not with the clock
/// (`BuffRemainTime::Own::remaining_play_ms`), and a [`Timer`] ticked from
/// `Res<Time>` counts the same thing. Clamped away from zero the way
/// [`apply_status_effects`] clamps a stun duration — a zero-length Timer makes
/// `fraction_remaining()` divide by zero, and the board would paint a NaN gauge.
fn buff_timer_secs(remaining_ms: u32) -> f32 {
    (remaining_ms as f32 / 1000.0).max(0.1)
}

/// How long a buff of `row` is shown if the server does not say it: for its `'dura'`, or,
/// like a song, until the server ends it.
fn buff_secs(row: &SkillDataRow) -> f32 {
    row.duration_ms()
        .map_or(PERMANENT_BUFF_SECS, buff_timer_secs)
}

/// Whether who has a buff of `row` is a stone as long as it lasts [F OpenVSRO, e404152d5].
fn turns_to_stone(row: &SkillDataRow) -> bool {
    row.param("stns").is_some()
}

/// How much longer than its row says a buff of `row` lasts, by a passive skill of who has it.
/// 0xB0BD has that in `fields`, behind the byte that an aura has [F OpenVSRO, e404152d5].
fn longer_ms(row: &SkillDataRow, fields: &[u8]) -> u32 {
    let named = ["RPBU", "STDU", "DTDR"]
        .iter()
        .any(|name| row.carries(name));
    let from = usize::from(row.param("efta").is_some());
    let number = fields.get(from..).and_then(|fields| fields.first_chunk());
    number
        .filter(|_| named)
        .map_or(0, |ms| u32::from_le_bytes(*ms))
}

/// Whether who has a buff of `row` is the caster of an aura, which the first of `fields` says
/// behind its 0xB0BD and in a spawn record: 1, and 2 on whom it reaches
/// [F OpenVSRO, e404152d5].
fn casts_aura(row: &SkillDataRow, fields: &[u8]) -> bool {
    row.param("efta").is_some() && fields.first() == Some(&1)
}

/// 0xB0BD/0xB072/0x3206 — server-driven buff add, remove and remaining time
/// (the join-time auto-buffs and every networked cast's authoritative buff
/// state). Network adds also
/// spawn the ACT_S/ACT_L aura effects UNLESS the entity already shows the
/// buff (our own cast's [`apply_self_buffs`] entry — the following 0xB0BD
/// then merges by codename without re-spawning): without this, item/scroll
/// buffs got their board icon but no visual (the fourth-playtest report).
/// The aura anchors on the owner's body wrapper (the child carrying the
/// [`SkeletonBinding`]); if the body hasn't streamed in yet, the effects
/// fall back to the entity root.
///
/// The remaining time is read here, in the same system as the adds, rather
/// than in one of its own. 0xB0BD carries no duration and the server sends the
/// 0x3206 refresh for it in the same millisecond (measured over all 114 frames
/// of `packet_dump/0x3206.log`), so both land in one batch —
/// but [`push_buff_instance`] creates `ActiveBuffs` through `Commands`, so a
/// buff added in this run is invisible to every query until the next sync
/// point. A separate system would therefore drop exactly the first refresh,
/// the one that replaces [`PERMANENT_BUFF_SECS`]. Collected before the add
/// loop, the wire time becomes the buff's first duration instead.
pub fn apply_network_buffs(
    mut adds: MessageReader<packets::agent::prelude::BuffAdd>,
    mut removes: MessageReader<packets::agent::prelude::BuffRemove>,
    mut refreshes: MessageReader<BuffRemainTime>,
    mut links: MessageReader<packets::agent::prelude::LinkAdd>,
    player: Query<Entity, With<Player>>,
    spawned: Query<
        (Entity, &crate::plugins::net::entities::RemoteBuffs),
        Added<crate::plugins::net::entities::RemoteBuffs>,
    >,
    net: Res<crate::plugins::net::entities::NetworkEntities>,
    tables: Res<Tables>,
    mut buffs: Query<&mut ActiveBuffs>,
    holders: Query<Entity, With<ActiveBuffs>>,
    children: Query<&Children>,
    skeletons: Query<&SkeletonBinding>,
    asset_server: Res<AssetServer>,
    mut without_buff: Local<HashMap<u32, u32>>,
    mut commands: Commands,
) {
    let skill_data = &tables.skill_data;
    let skill_effects = &tables.skill_effects;
    // Both arms are keyed by instance id alone: 0xB072 removes buffs by
    // instance id with no uid beside it, so those ids are unique across
    // entities and the `Entity` arm's `unique_id` adds nothing a lookup needs.
    let early = std::mem::take(&mut *without_buff);
    let mut wire_remaining = early.clone();
    for refresh in refreshes.read() {
        match refresh {
            BuffRemainTime::Own {
                buff_instance_id,
                remaining_play_ms,
            } => {
                wire_remaining.insert(*buff_instance_id, *remaining_play_ms);
            }
            BuffRemainTime::Entity {
                buff_instance_id,
                remaining_ms,
                ..
            } => {
                wire_remaining.insert(*buff_instance_id, *remaining_ms);
            }
            BuffRemainTime::Unknown { raw } => {
                debug!(
                    "skills: 0x3206 kept whole, {} bytes (no modelled sub-type)",
                    raw.len()
                );
            }
        }
    }

    let body_of = |owner: Entity| {
        let mut children = children.get(owner).into_iter().flatten().copied();
        let body = children.find(|child| skeletons.contains(*child));
        body.unwrap_or(owner)
    };
    let mut adopt = |owner: Entity,
                     skill_id: u32,
                     instance_id: u32,
                     partner: Option<Partner>,
                     begins: bool,
                     fields: &[u8]| {
        let row = skill_data.get(&(skill_id as i32));
        let (Some(row), Some(look)) = (row, skill_data.look(skill_id)) else {
            debug!("skills: buff add for unknown skill {skill_id}");
            return;
        };
        // 0xB0BD carries no duration of its own, but its 0x3206 may have come with it.
        let longer = longer_ms(row, fields) as f32 / 1000.0;
        let duration = wire_remaining
            .remove(&instance_id)
            .map_or_else(|| buff_secs(row) + longer, buff_timer_secs);
        let mut codename = look.to_string();
        if partner.is_some() {
            codename = format!("{codename} {instance_id}");
        }
        let already_shown = buffs
            .get(owner)
            .is_ok_and(|active| active.0.iter().any(|buff| buff.codename == codename));
        info!("skills: buff {codename} on {owner} ({duration:.0}s, instance {instance_id})");
        let loop_effects = if already_shown {
            Vec::new()
        } else {
            skill_effects
                .get(&codename)
                .map(|entry| {
                    let wrapper = body_of(owner);
                    if begins {
                        sound_begin(&codename, &tables, wrapper, &mut commands);
                    }
                    let [begin, runs] = phases(casts_aura(row, fields));
                    let mut show = |phase| {
                        spawn_buff_phase(
                            entry,
                            phase,
                            wrapper,
                            &skeletons,
                            &asset_server,
                            &mut commands,
                        )
                    };
                    if begins {
                        show(begin);
                    }
                    show(runs)
                })
                .unwrap_or_default()
        };
        // What works once, like a heal, has the instance 0: its burst is all
        // there is to see of it, and it has no icon [F OpenVSRO, e404152d5].
        if instance_id == 0 {
            return;
        }
        if turns_to_stone(row) {
            commands.entity(owner).try_insert(TurnedToStone);
        }
        push_buff_instance(
            &mut buffs,
            &mut commands,
            owner,
            BuffInstance {
                codename,
                timer: Timer::from_seconds(duration, TimerMode::Once),
                loop_effects,
                icon: row.icon_path(),
                instance_id: Some(instance_id),
                skill_id: Some(skill_id),
                partner,
            },
        );
    };
    for add in adds.read() {
        let Some(owner) = net.get(add.unique_id) else {
            // join-order race: the buff may beat the entity registration —
            // logged so playtests can tell whether a retry buffer is needed
            debug!("skills: buff add for unknown uid {}", add.unique_id);
            continue;
        };
        let (skill, instance) = (add.ref_skill_id, add.buff_instance_id);
        adopt(owner, skill, instance, None, true, &add.skill_fields);
    }
    for link in links.read() {
        if let Ok(owner) = player.single() {
            let partner = Some(Partner {
                uid: link.partner,
                name: link.partner_name.clone(),
            });
            adopt(
                owner,
                link.ref_skill_id,
                link.buff_instance_id,
                partner,
                true,
                &[],
            );
        }
    }
    // Buffs an entity already carries when it comes into view arrive in its
    // spawn record, not as 0xB0BD, and join the same live list. The record does
    // not say how long they still run, so each shows the full authored 'dura'
    // until its 0xB072. Their beginning is over: only the loop shows, and is
    // heard [F OpenVSRO, e404152d5].
    for (owner, remote) in spawned.iter() {
        for buff in &remote.0 {
            let (skill, instance) = (buff.ref_skill_id, buff.buff_instance_id);
            adopt(owner, skill, instance, None, false, buff.holder.as_slice());
        }
    }
    // Whatever is left names a buff that was added in an earlier frame. No
    // captured frame does that — across 129 frames in six dump trees every
    // instance id appears exactly once, always beside its add — so this is
    // the unproven branch, kept because the refresh carries an instance id
    // and nothing in it says "only valid with an add". An id nothing holds
    // has nothing to refresh yet: that of a pet comes along with its spawn
    // record, whose buffs are there a run later.
    for (instance_id, remaining_ms) in wire_remaining {
        let secs = buff_timer_secs(remaining_ms);
        let mut refreshed = false;
        for mut active in buffs.iter_mut() {
            let Some(buff) = active
                .0
                .iter_mut()
                .find(|buff| buff.instance_id == Some(instance_id))
            else {
                continue;
            };
            buff.timer = Timer::from_seconds(secs, TimerMode::Once);
            info!(
                "skills: buff {} has {secs:.0}s of play time left (0x3206 instance {instance_id})",
                buff.codename
            );
            refreshed = true;
        }
        if refreshed {
            continue;
        }
        if early.contains_key(&instance_id) {
            debug!("skills: 0x3206 remaining time for unheld buff instance {instance_id}");
        } else {
            without_buff.insert(instance_id, remaining_ms);
        }
    }
    // 0xB072 is a LIST (count-prefixed) — see BuffRemove. Captures only ever
    // showed one id, but the original loops, so drop every id it names. The stone of a
    // monster's skill bursts at its end [F OpenVSRO, e404152d5].
    for remove in removes.read() {
        for instance_id in &remove.buff_instance_ids {
            info!("skills: buff remove instance {instance_id} (0xB072)");
            for owner in &holders {
                let Ok(mut active) = buffs.get_mut(owner) else {
                    continue;
                };
                let Some(pos) = active
                    .0
                    .iter()
                    .position(|buff| buff.instance_id == Some(*instance_id))
                else {
                    continue;
                };
                let buff = active.0.remove(pos);
                for effect in buff.loop_effects {
                    commands.entity(effect).try_despawn();
                }
                info!("skills: buff {} removed by server", buff.codename);
                let Some(skill) = buff.skill_id else {
                    continue;
                };
                let look = skill_data.look(skill);
                if let Some(entry) = look.and_then(|look| skill_effects.get(look)) {
                    let (ends, body) = (EffectPhase::Deact, body_of(owner));
                    spawn_buff_phase(entry, ends, body, &skeletons, &asset_server, &mut commands);
                }
                if skill_data.get(&(skill as i32)).is_some_and(turns_to_stone) {
                    commands.entity(owner).try_remove::<TurnedToStone>();
                }
            }
        }
    }
}

/// Cancel an active buff by codename: despawn its aura wrappers and drop
/// the instance (the magic state board's right-click path where combat is
/// simulated here; online the server's 0xB072 does it). Returns whether a buff
/// was removed.
pub fn cancel_buff(active: &mut ActiveBuffs, codename: &str, commands: &mut Commands) -> bool {
    let Some(pos) = active.0.iter().position(|buff| buff.codename == codename) else {
        return false;
    };
    let buff = active.0.remove(pos);
    for effect in buff.loop_effects {
        if let Ok(mut e) = commands.get_entity(effect) {
            e.despawn();
        }
    }
    info!("skills: buff {} cancelled", buff.codename);
    true
}

/// Tick buffs; despawn loop effects when one expires. What the server began it ends, too
/// (0xB072): how long one lasts that a spawn record named, nobody else knows
/// [F OpenVSRO, e404152d5].
pub fn expire_buffs(time: Res<Time>, mut buffs: Query<&mut ActiveBuffs>, mut commands: Commands) {
    for mut active in buffs.iter_mut() {
        active.0.retain_mut(|buff| {
            let is_over = buff.timer.tick(time.delta()).just_finished();
            if !is_over || buff.instance_id.is_some() {
                return true;
            }
            info!("skills: buff {} expired", buff.codename);
            for effect in buff.loop_effects.drain(..) {
                if let Ok(mut e) = commands.get_entity(effect) {
                    e.despawn();
                }
            }
            false
        });
    }
}

/// The loops of the ailments that somebody shows, each by its bit.
#[derive(Component, Clone, Default)]
pub struct AilmentEffects {
    mask: u32,
    loops: Vec<(u32, Vec<Entity>)>,
}

/// An ailment shows by its row of `skilleffect.txt`, and where the row says: a stun over the
/// head, a fire on the body. Ice and stone burst when they are over [F OpenVSRO, e404152d5].
/// Some colour the body besides ([`super::body`]).
///
/// The server sends the mask again with every change of the health, so it is compared with what
/// shows.
pub fn sync_ailment_effects(
    sick: Query<(Entity, &EntityAilments, &Children, Option<&AilmentEffects>)>,
    skeletons: Query<&SkeletonBinding>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (who, ailments, children, shown) in &sick {
        let BadStatus(mask) = ailments.0;
        let before = shown.map_or(0, |shown| shown.mask);
        if mask == before {
            continue;
        }
        // Until its body is there, nothing can hang on its bones.
        let Some(body) = children.iter().find(|child| skeletons.contains(*child)) else {
            continue;
        };
        let mut show = |ailment, phase| {
            let row = format!("PARAM_{}", key_part(ailment));
            let effects = tables.skill_effects.get(&row).map(|row| {
                spawn_buff_phase(row, phase, body, &skeletons, &asset_server, &mut commands)
            });
            effects.unwrap_or_default()
        };
        let only_in = |mask: u32, other: u32| {
            let ailments = Ailment::ALL.into_iter();
            ailments.filter(move |ailment| mask & !other & ailment.bit() != 0)
        };
        for over in only_in(before, mask) {
            show(over, EffectPhase::Deact);
        }
        let begun = only_in(mask, before)
            .map(|begun| (begun.bit(), show(begun, EffectPhase::ActL)))
            .collect::<Vec<_>>();

        let mut shown = shown.cloned().unwrap_or_default();
        shown.mask = mask;
        shown.loops.retain(|(bit, effects)| {
            let lasts = mask & bit != 0;
            for effect in effects.iter().filter(|_| !lasts) {
                commands.entity(*effect).try_despawn();
            }
            lasts
        });
        shown.loops.extend(begun);
        commands.entity(who).try_insert(shown);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::bsr::resource::SroResource;
    use crate::assets::efp::JMXVEFF;
    use crate::assets::textdata::effectsound::EffectSoundTable;
    use crate::assets::textdata::{test_row, test_skill};
    use crate::plugins::net::entities::{NetworkEntities, NetworkId, RemoteBuffs};
    use crate::plugins::skills::sounds::play_delayed_sounds;
    use crate::plugins::textdata::{ClientEffectSounds, ClientSkillEffects};
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::character_data::ActiveBuff;
    use packets::agent::prelude::{BuffAdd, BuffRemove, LinkAdd};
    use std::time::Duration;

    /// A balloon of the item mall, which is a model, and the glow of a power on a weapon.
    #[test]
    fn a_buff_shows_a_model_or_an_effect() {
        let sheet = ClientSkillEffects::from_emissions(&[
            ["BALLOON", "ACT_L", "balloon.bsr", "none"],
            ["POWER", "ACT_L", "power.efp", "none"],
        ]);
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<SroResource>()
            .init_asset::<JMXVEFF>();
        let world = app.world_mut();
        let body = world.spawn_empty().id();
        let turn = Quat::from_rotation_z(1.0);
        let show = move |skeletons: Query<&SkeletonBinding>,
                         assets: Res<AssetServer>,
                         mut commands: Commands| {
            ["BALLOON", "POWER"].map(|skill| {
                let mut entry = sheet.get(skill).unwrap().clone();
                entry.emissions[0].turn = turn;
                spawn_buff_auras(&entry, body, &skeletons, &assets, &mut commands)[0]
            })
        };
        let shown = world.run_system_once(show).unwrap();
        world.flush();
        let is_model = |of: Entity| world.get::<UnloadedResource>(of).is_some();
        let is_effect = |of: Entity| world.get::<DelayedEffect>(of).is_some();
        assert_eq!(shown.map(is_model), [true, false]);
        assert_eq!(shown.map(is_effect), [false, true]);
        let turned = |of: Entity| world.get::<Transform>(of).unwrap().rotation;
        assert_eq!(shown.map(turned), [turn; 2]);
    }

    /// One buff already held, started on [`PERMANENT_BUFF_SECS`] — the value
    /// the board gauge used to read for every server-timed buff. The skill
    /// tables stay empty on purpose: these tests drive the refresh path, which
    /// never consults them.
    ///
    /// `TaskPoolPlugin` before `AssetPlugin` is the house fixture pairing
    /// (#665, same shape as `player_mini_info`'s param smoke) — the system asks
    /// for `Res<AssetServer>`.
    fn app_holding(instance_id: Option<u32>) -> App {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_resource::<NetworkEntities>()
        .init_resource::<crate::plugins::textdata::Tables>()
        .add_message::<BuffAdd>()
        .add_message::<BuffRemove>()
        .add_message::<BuffRemainTime>()
        .add_message::<LinkAdd>()
        .add_systems(Update, apply_network_buffs);
        app.world_mut().spawn(ActiveBuffs(vec![BuffInstance {
            codename: "SKILL_SERVER_AUTO_BUFF".to_string(),
            timer: Timer::from_seconds(PERMANENT_BUFF_SECS, TimerMode::Once),
            loop_effects: Vec::new(),
            icon: None,
            instance_id,
            skill_id: None,
            partner: None,
        }]));
        app
    }

    fn held_timer(app: &mut App) -> Timer {
        let mut timers: Vec<Timer> = app
            .world_mut()
            .query::<&ActiveBuffs>()
            .iter(app.world())
            .flat_map(|active| active.0.iter().map(|buff| buff.timer.clone()))
            .collect();
        assert_eq!(timers.len(), 1, "the fixture holds exactly one buff");
        timers.remove(0)
    }

    /// Capture line `0x2557` from `packet_dump/0x3206.log` (the same body the
    /// packets-crate decode test pins): 134372000 ms = 37.3 h of play time.
    const CAPTURED_INSTANCE: u32 = 0x2557;
    const CAPTURED_REMAINING_MS: u32 = 134_372_000;

    #[test]
    fn a_refresh_replaces_the_permanent_placeholder_on_the_named_instance() {
        let mut app = app_holding(Some(CAPTURED_INSTANCE));
        app.world_mut().write_message(BuffRemainTime::Own {
            buff_instance_id: CAPTURED_INSTANCE,
            remaining_play_ms: CAPTURED_REMAINING_MS,
        });
        app.update();

        let timer = held_timer(&mut app);
        assert_eq!(
            timer.duration().as_secs(),
            u64::from(CAPTURED_REMAINING_MS / 1000),
            "the server's remaining time must land on the buff"
        );
        assert_ne!(timer.duration().as_secs(), PERMANENT_BUFF_SECS as u64);
        // What the board reads (`update_state_gauges` -> `gauge_fill_width`).
        assert_eq!(timer.fraction_remaining(), 1.0);
    }

    /// The instance id is the only key 0x3206 carries, so a refresh for an id
    /// nobody holds must leave every buff alone rather than pick one. (This
    /// drives the late-refresh branch, which no capture exercises.)
    #[test]
    fn a_refresh_for_an_unheld_instance_changes_nothing() {
        let mut app = app_holding(Some(CAPTURED_INSTANCE));
        app.world_mut().write_message(BuffRemainTime::Own {
            buff_instance_id: CAPTURED_INSTANCE + 1,
            remaining_play_ms: CAPTURED_REMAINING_MS,
        });
        app.update();
        assert_eq!(
            held_timer(&mut app).duration().as_secs(),
            PERMANENT_BUFF_SECS as u64
        );
    }

    /// A locally-applied buff (`instance_id: None`, our own cast before any
    /// 0xB0BD) must not be adopted by a refresh that names an id.
    #[test]
    fn a_local_buff_without_an_instance_id_is_never_refreshed() {
        let mut app = app_holding(None);
        app.world_mut().write_message(BuffRemainTime::Own {
            buff_instance_id: CAPTURED_INSTANCE,
            remaining_play_ms: CAPTURED_REMAINING_MS,
        });
        app.update();
        assert_eq!(
            held_timer(&mut app).duration().as_secs(),
            PERMANENT_BUFF_SECS as u64
        );
    }

    /// The levels of one skill, by their ids.
    fn levels<const N: usize>(ids: [i32; N]) -> crate::plugins::textdata::ClientSkillData {
        crate::plugins::textdata::ClientSkillData::from_rows(ids.map(|id| {
            let mut columns = vec!["0".to_string(); 119];
            columns[1] = id.to_string();
            (id, test_row(columns))
        }))
    }

    /// The files of the effects that are there.
    fn seen(app: &mut App) -> Vec<String> {
        let mut names = app.world_mut().query::<&Name>();
        let files = names.iter(app.world());
        let files = files.filter_map(|name| name.strip_prefix("skill effect: "));
        files.map(str::to_string).collect()
    }

    /// The mask that comes again shows nothing twice.
    #[test]
    fn ice_bursts_when_it_is_over() {
        let mut app = app_holding(None);
        app.init_asset::<JMXVEFF>()
            .add_systems(Update, sync_ailment_effects);
        app.world_mut().resource_mut::<Tables>().skill_effects =
            ClientSkillEffects::from_emissions(&[
                ["PARAM_FZ", "ACT_L", "ice.efp", "none"],
                ["PARAM_FZ", "DEACT", "burst.efp", "none"],
            ]);
        let body = SkeletonBinding {
            bones: default(),
            bind_poses: default(),
        };
        let body = app.world_mut().spawn(body).id();
        let frozen = EntityAilments(BadStatus(Ailment::Freezing.bit()));
        let who = app.world_mut().spawn(frozen).add_child(body).id();
        app.update();
        app.update();
        assert_eq!(seen(&mut app), ["ice.efp"]);

        let well = EntityAilments::default();
        app.world_mut().entity_mut(who).insert(well);
        app.update();
        assert_eq!(seen(&mut app), ["burst.efp"]);
    }

    /// The stone of a monster's skill is a buff of whom it hits.
    #[test]
    fn who_is_stone_keeps_still_until_it_bursts() {
        let mut app = app_holding(None);
        app.init_asset::<JMXVEFF>();
        let mut tables = app.world_mut().resource_mut::<Tables>();
        tables.skill_data = crate::plugins::textdata::ClientSkillData::from_rows([(
            5,
            test_skill(5, "stns 1 2 3"),
        )]);
        let look = tables.skill_data.look(5).unwrap().to_string();
        tables.skill_effects = ClientSkillEffects::from_emissions(&[
            [&look, "ACT_L", "stone.efp", "none"],
            [&look, "DEACT", "burst.efp", "none"],
        ]);
        let stone = ActiveBuff {
            ref_skill_id: 5,
            buff_instance_id: CAPTURED_INSTANCE,
            holder: None,
        };
        let who = app.world_mut().spawn(RemoteBuffs(vec![stone])).id();
        app.update();
        assert_eq!(seen(&mut app), ["stone.efp"]);
        assert!(app.world().entity(who).contains::<TurnedToStone>());

        app.world_mut().write_message(BuffRemove {
            buff_instance_ids: vec![CAPTURED_INSTANCE],
        });
        app.update();
        assert_eq!(seen(&mut app), ["burst.efp"]);
        assert!(!app.world().entity(who).contains::<TurnedToStone>());
    }

    /// Most buffs have a `'dura'`; a bard's song has `'onff'`, the MP it runs on.
    #[test]
    fn a_song_is_shown_until_it_ends() {
        let secs = |params: [&str; 3]| {
            let mut columns = vec!["0".to_string(); 119];
            columns[69..72].clone_from_slice(&params.map(str::to_string));
            buff_secs(&test_row(columns))
        };
        assert_eq!(secs(["1685418593", "60000", "0"]), 60.0);
        assert_eq!(secs(["1869506150", "5000", "63"]), PERMANENT_BUFF_SECS);
    }

    /// A rogue who learned to hide for longer does, which the server says with the buff: 60
    /// seconds and 24. Then he is hidden until the server ends it.
    #[test]
    fn a_buff_lasts_as_long_as_the_server_says() {
        let mut app = app_holding(None);
        let rows = [(9374, test_skill(9374, "dura 60000 getv STDU"))];
        app.world_mut()
            .resource_mut::<crate::plugins::textdata::Tables>()
            .skill_data = crate::plugins::textdata::ClientSkillData::from_rows(rows);
        let rogue = (NetworkId(7), ActiveBuffs::default());
        let rogue = app.world_mut().spawn(rogue).id();
        app.world_mut().write_message(BuffAdd {
            unique_id: 7,
            ref_skill_id: 9374,
            buff_instance_id: CAPTURED_INSTANCE,
            skill_fields: 24_000u32.to_le_bytes().to_vec().into(),
        });
        app.update();
        let mut time = Time::<()>::default();
        time.advance_by(Duration::from_secs(83));
        app.insert_resource(time);
        let mut left = || {
            app.world_mut().run_system_once(expire_buffs).unwrap();
            let buffs = app.world().get::<ActiveBuffs>(rogue).unwrap();
            buffs.0[0].timer.remaining_secs()
        };
        assert_eq!([left(), left()], [1.0, 0.0]);
    }

    /// The levels of a skill are one buff to the board: it is the one the server
    /// named last, by its instance and its skill.
    #[test]
    fn a_buff_is_the_level_cast_last() {
        let mut app = app_holding(None);
        app.world_mut()
            .resource_mut::<crate::plugins::textdata::Tables>()
            .skill_data = levels([5, 6]);
        let casts = [(5, 100), (6, 101)].map(|(ref_skill_id, buff_instance_id)| ActiveBuff {
            ref_skill_id,
            buff_instance_id,
            holder: None,
        });
        let holder = (ActiveBuffs::default(), RemoteBuffs(casts.to_vec()));
        let holder = app.world_mut().spawn(holder).id();
        app.update();
        let buffs = app.world().get::<ActiveBuffs>(holder).unwrap().0.iter();
        let known: Vec<_> = buffs.map(|b| (b.instance_id, b.skill_id)).collect();
        assert_eq!(known, [(Some(101), Some(6))]);
    }

    /// What works once, like a heal, has the instance 0 and is no buff to the
    /// board.
    #[test]
    fn a_skill_that_does_not_run_has_no_icon() {
        let mut app = app_holding(None);
        app.world_mut()
            .resource_mut::<crate::plugins::textdata::Tables>()
            .skill_data = levels([143]);
        let healed = (NetworkId(7), ActiveBuffs::default());
        let healed = app.world_mut().spawn(healed).id();
        app.world_mut().write_message(BuffAdd {
            unique_id: 7,
            ref_skill_id: 143,
            buff_instance_id: 0,
            skill_fields: Default::default(),
        });
        app.update();
        assert!(app.world().get::<ActiveBuffs>(healed).unwrap().0.is_empty());
    }

    /// Who holds two others with one skill has an icon for each, and loses the one whose
    /// link ended.
    #[test]
    fn each_link_of_the_player_has_an_icon_of_its_own() {
        let mut app = app_holding(None);
        app.world_mut()
            .resource_mut::<crate::plugins::textdata::Tables>()
            .skill_data = levels([5]);
        let holder = (Player, ActiveBuffs::default());
        let holder = app.world_mut().spawn(holder).id();
        for (buff_instance_id, name) in [(100, "Near"), (102, "Third")] {
            app.world_mut().write_message(LinkAdd {
                ref_skill_id: 5,
                buff_instance_id,
                partner: buff_instance_id + 1,
                partner_name: name.to_string(),
            });
        }
        app.update();
        let partners = |app: &App| {
            let buffs = app.world().get::<ActiveBuffs>(holder).unwrap().0.iter();
            Vec::from_iter(buffs.map(|b| b.partner.as_ref().unwrap().name.clone()))
        };
        assert_eq!(partners(&app), ["Near", "Third"]);
        app.world_mut().write_message(BuffRemove {
            buff_instance_ids: vec![100],
        });
        app.update();
        assert_eq!(partners(&app), ["Third"]);
    }

    /// The circle of an aura is around its caster alone, as it begins and to who sees them
    /// later. Whom it reaches has what that does to them.
    #[test]
    fn the_circle_of_an_aura_is_around_its_caster() {
        let mut app = app_holding(None);
        app.init_asset::<SroResource>().init_asset::<JMXVEFF>();
        let mut tables = app
            .world_mut()
            .resource_mut::<crate::plugins::textdata::Tables>();
        let rows = [(5, test_skill(5, "efta 5"))];
        tables.skill_data = crate::plugins::textdata::ClientSkillData::from_rows(rows);
        tables.skill_effects = ClientSkillEffects::from_emissions(&[
            ["0", "ACT_OS", "begins.efp", "none"],
            ["0", "ACT_OL", "circle.efp", "none"],
            ["0", "ACT_S", "reached.efp", "none"],
        ]);
        let [bard, friend] = [(7, 1), (8, 2)].map(|(uid, holder)| {
            app.world_mut().write_message(BuffAdd {
                unique_id: uid,
                ref_skill_id: 5,
                buff_instance_id: 100 + uid,
                skill_fields: vec![holder].into(),
            });
            app.world_mut().spawn(NetworkId(uid)).id()
        });
        let seen_later = app.world_mut().spawn(RemoteBuffs(vec![ActiveBuff {
            ref_skill_id: 5,
            buff_instance_id: 100,
            holder: Some(1),
        }]));
        let seen_later = seen_later.id();
        app.update();
        let shown = |on: Entity| {
            let effects = app.world().get::<Children>(on).unwrap().iter();
            let effect = |of| app.world().get::<DelayedEffect>(of).unwrap().handle.path();
            let names = effects.map(|of| effect(of).unwrap().to_string());
            Vec::from_iter(names.map(|name| name.rsplit(['/', '\\']).next().unwrap().to_owned()))
        };
        assert_eq!(shown(bard), ["begins.efp", "circle.efp"]);
        assert_eq!(shown(friend), ["reached.efp"]);
        assert_eq!(shown(seen_later), ["circle.efp"]);
    }

    /// Who hides is heard as it begins, with the sound that another sheet has for it. Who
    /// comes into view hidden is not.
    #[test]
    fn a_buff_is_heard_as_it_begins() {
        let mut app = app_holding(None);
        app.init_resource::<Time>().add_message::<WorldSound>();
        let mut hides = vec!["0".to_string(); 119];
        (hides[1], hides[5]) = ("5".to_string(), "HIDE".to_string());
        let rows = [(5, test_row(hides))];
        let sound = "\tPLAYER\tSND_ACTIVATE\tHIDE\t-\t-\t-\t0\tskill\\\thide.wav\t50\t";
        let mut tables = app
            .world_mut()
            .resource_mut::<crate::plugins::textdata::Tables>();
        tables.skill_data = crate::plugins::textdata::ClientSkillData::from_rows(rows);
        let shows = ["HIDE", "ACT_S", "none", "none"];
        tables.skill_effects = ClientSkillEffects::from_emissions(&[shows]);
        tables.effect_sounds =
            ClientEffectSounds::from_table(EffectSoundTable::parse(sound).unwrap());
        let rogue = app.world_mut().spawn(NetworkId(7)).id();
        app.world_mut().spawn(RemoteBuffs(vec![ActiveBuff {
            ref_skill_id: 5,
            buff_instance_id: 100,
            holder: None,
        }]));
        app.world_mut().write_message(BuffAdd {
            unique_id: 7,
            ref_skill_id: 5,
            buff_instance_id: 101,
            skill_fields: Default::default(),
        });
        app.update();
        let world = app.world_mut();
        world.run_system_once(play_delayed_sounds).unwrap();
        let mut sounds = world.resource_mut::<Messages<WorldSound>>();
        let heard = sounds.drain().map(|heard| (heard.emitter, heard.volume));
        assert_eq!(Vec::from_iter(heard), [(rogue, 0.5)]);
    }

    /// Who comes into view with a buff running loses it by the instance its
    /// spawn record named.
    #[test]
    fn a_buff_of_the_spawn_record_ends_by_its_instance() {
        let mut app = app_holding(None);
        app.world_mut()
            .resource_mut::<crate::plugins::textdata::Tables>()
            .skill_data = levels([5]);
        let buff = ActiveBuff {
            ref_skill_id: 5,
            buff_instance_id: CAPTURED_INSTANCE,
            holder: None,
        };
        let holder = app.world_mut().spawn(RemoteBuffs(vec![buff])).id();
        app.update();
        assert_eq!(app.world().get::<ActiveBuffs>(holder).unwrap().0.len(), 1);

        app.world_mut().write_message(BuffRemove {
            buff_instance_ids: vec![CAPTURED_INSTANCE],
        });
        app.update();
        assert!(app.world().get::<ActiveBuffs>(holder).unwrap().0.is_empty());
    }

    /// A pet comes up with its potion in the spawn record, and the time that is left of it comes
    /// along: a run before the buff is there. One that no buff takes is forgotten then.
    #[test]
    fn the_time_of_a_buff_in_a_spawn_record_comes_before_it() {
        let mut app = app_holding(None);
        app.world_mut()
            .resource_mut::<crate::plugins::textdata::Tables>()
            .skill_data = levels([5]);
        let runs = |app: &mut App, waits: u32| {
            app.world_mut().write_message(BuffRemainTime::Entity {
                unique_id: 7,
                buff_instance_id: CAPTURED_INSTANCE,
                remaining_ms: 90_000,
            });
            for _ in 0..waits {
                app.update();
            }
            let buff = ActiveBuff {
                ref_skill_id: 5,
                buff_instance_id: CAPTURED_INSTANCE,
                holder: None,
            };
            let pet = app.world_mut().spawn(RemoteBuffs(vec![buff])).id();
            app.update();
            let buffs = app.world().get::<ActiveBuffs>(pet).unwrap();
            let seconds = buffs.0[0].timer.duration().as_secs();
            app.world_mut().despawn(pet);
            seconds
        };
        assert_eq!(runs(&mut app, 1), 90);
        assert_ne!(runs(&mut app, 2), 90);
    }

    /// Why [`buff_timer_secs`] clamps: a zero-length Timer divides by zero in
    /// `fraction_remaining()`, and the board would multiply NaN into a gauge
    /// width. Asserted through the value the board reads, not the clamp.
    #[test]
    fn a_zero_remaining_time_still_gives_the_gauge_a_number() {
        let timer = Timer::from_seconds(buff_timer_secs(0), TimerMode::Once);
        assert!(
            timer.fraction_remaining().is_finite(),
            "a NaN fraction paints a NaN gauge width"
        );
    }
}
