//! Attacking a monster (0x7074). As on the vSRO server, the server runs the
//! swings: one request starts an attack, and the server swings at the target
//! until it dies or the client cancels (47 swings for one request)
//! [V capture, peer vSRO]. A swing lasts its basic attack's
//! Action_ActionDuration and three steps more, and the next one starts when it
//! ends (the median time between two swings is that duration plus 94 to 118 ms,
//! for the fist, the sword and the spear) [V capture, peer vSRO]. A request
//! while a swing runs waits behind it: 0xB074 `01 02`, then `02 01` when the
//! swing ends (`02 01` 1.07 to 1.57 s after the last sword swing, 65 times)
//! [V capture, peer vSRO].
//!
//! An attack skill is cast once. Its 0xB070 carries its hits if its
//! Action_CastingTime is 0; otherwise a 0xB071 brings them that long after,
//! and its MP goes with them [V original server]. A chain casts its next step
//! (Basic_ChainCode) itself when a step's duration has passed [V original
//! server]. The vSRO server cast SWORD_CHAIN_A_2S 67 to 80 ms after 1S, which
//! lasts 428 ms; the original's carry-over between steps and the pace it
//! checks at may explain that [U]. A cast ends after its casting time and
//! duration (`02 00` 1436 ms after a SMASH, which takes 1433), and no swing
//! follows that the client did not ask for (7 of 7 casts) [V capture, peer
//! vSRO].
//!
//! The attacker first walks into reach. The monster stands while it is
//! attacked and does not hit back yet (decision 0020, E4); what a hit deals is
//! [`damage`]'s.

use std::collections::{BTreeMap, HashMap};

use packets::agent::ingame::{
    ActionCommand, ActionKind, ActionTarget, DamageContent, DamageValue, EntityBarsUpdate,
    EntityStateUpdate, HitEffect, ObjectActionRequest, ObjectActionResponse, ObjectActionUpdate,
    PerEntityDamage, SkillEnd, SkillPartDamage, BARS_FLAG_BAD_STATUS, BARS_FLAG_HP,
    BARS_SOURCE_DAMAGE, HIT_ARM_AVOIDED, LIFE_STATE_DEAD, STATE_KIND_LIFE,
};
use packets::Packet;

use super::damage;
use crate::features::buff::api as buff;
use crate::features::monster::api as monster;
use crate::features::movement::api::{approach, fetch};
use crate::refdata::AttackSkill;
use crate::registrar::{Phases, Registrar};
use crate::tick::{steps, Stage};
use crate::values::weapon;
use crate::walk::distance;
use crate::world::{Reason, SessionId, World};
use crate::{casting, reward};

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Fighters>();
    r.handle(request, Phases::GAME);
    r.refusal::<ObjectActionRequest>(|world, uid| casting::failed(actions(world, uid)));
    r.timer(Stage::Combat, step);
    r.on_leave(|world, uid| {
        world.state_mut::<Fighters>().0.remove(&uid);
    });
}

/// What each character does at a request (0x7074), by its uid.
#[derive(Default)]
struct Fighters(BTreeMap<u32, Fighter>);

#[derive(Default)]
struct Fighter {
    attack: Option<Attack>,
    /// An attack request waiting behind the running swing or cast.
    queued: Option<Attack>,
    /// The item on the ground the character is to pick up; while it attacks,
    /// the pickup waits behind the running swing.
    pickup: Option<u32>,
    /// The step until which its last cast bars the next ([`attack`]).
    locked_until: u64,
    /// Each skill's critical counter in this session ([`damage::comes_up`]);
    /// that it starts anew with each session is [S].
    criticals: HashMap<u32, i32>,
    /// Each skill's block counter, kept as the critical counters are: started
    /// at the BR of the first monster with one that the skill hits [S].
    blocks: HashMap<u32, i32>,
}

/// A character's attack on a monster.
#[derive(Clone, Copy)]
struct Attack {
    target: u32,
    /// The skill it casts, `None` for the weapon's basic attack.
    skill: Option<u32>,
    /// Whether it passed the checks of its start ([`refusal_at_start`]).
    started: bool,
    /// The step its running swing or cast ends; `None` before the first.
    swing_ends: Option<u64>,
    /// A cast's hits still to land: its instance and the step they land.
    hits_at: Option<(u32, u64)>,
}

fn fighter(world: &mut World, uid: u32) -> &mut Fighter {
    world.state_mut::<Fighters>().0.entry(uid).or_default()
}

/// How many attacks of `uid` run or wait.
pub(crate) fn actions(world: &World, uid: u32) -> u8 {
    let fighter = world.state::<Fighters>().0.get(&uid);
    fighter.map_or(0, |f| {
        u8::from(f.attack.is_some()) + u8::from(f.queued.is_some())
    })
}

/// Character `uid` does no more what its client asked for, which is not told.
pub(crate) fn stop(world: &mut World, uid: u32) {
    let f = fighter(world, uid);
    (f.attack, f.queued, f.pickup) = (None, None, None);
}

/// [`stop`], and what the client that cancels is answered.
fn cancel(world: &mut World, uid: u32) -> Vec<Packet> {
    let now = world.steps();
    let swing_ends = fighter(world, uid).attack.and_then(|a| a.swing_ends);
    let swinging = swing_ends.is_some_and(|end| now < end);
    stop(world, uid);
    let ended = Packet::ObjectActionResponse(ObjectActionResponse::Ended { queue_len: 0 });
    vec![ended; 1 + usize::from(swinging)]
}

/// Character `uid`, in the game, breaks off what it does, if it does anything.
/// That its client is told so as if it had cancelled is [U].
pub(crate) fn break_off(world: &mut World, uid: u32) {
    let f = fighter(world, uid);
    if f.attack.is_none() && f.queued.is_none() && f.pickup.is_none() {
        return;
    }
    let answers = cancel(world, uid);
    if let Some(session) = world.session_of(uid) {
        for answer in answers {
            world.send(session, answer);
        }
    }
}

/// The pause after a swing's duration (100 ms, see the module).
const SWING_PAUSE: u64 = 3;

/// What reach adds for the two bodies: itemdata's reach is measured past them
/// (a sword reaches 6), positions are their centres [U]. vSRO attackers with a
/// sword stopped 16 to 19 units from where their target was last told to be
/// (p10 to p25 of 48 approaches).
const BODIES: f32 = 10.0;

/// The `unknown` word of every captured basic-attack swing [V capture, peer
/// vSRO: 4754 of 4754]; its meaning is open [U]. The captured casts of SMASH
/// and of the chain carry it too (9 of 9).
const SWING_WORD: u16 = 0x3002;

/// Why an attack is refused whose target is dead or gone when it starts (0xB070
/// `02 <code>`) [V capture, peer vSRO].
const NO_TARGET: u16 = 0x3006;

/// 0x7074. Attacking a monster with the basic attack or a learned attack
/// skill is answered `01 01` and runs, or waits as `01 02` behind a running
/// attack; a skill may be refused first ([`casting::refusal`]), and either
/// when it starts ([`refusal_at_start`]).
/// Picking up an item on the ground the client knows is answered the same way
/// and runs in [`fetch`]; a learned imbue is cast by [`buff::cast`]. A
/// cancel ends either with `02 00`, twice while a swing runs (4 of 4 cancels
/// during a swing, 3 of 3 outside one) [V capture, peer vSRO]. Other actions
/// are not handled yet.
fn request(
    world: &mut World,
    session: SessionId,
    request: ObjectActionRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answers = match request {
        ObjectActionRequest::Execute(ActionCommand::Attack(ActionTarget::Entity {
            unique_id: target,
        })) => start(world, session, uid, target, None)?,
        ObjectActionRequest::Execute(ActionCommand::CastSkill {
            ref_skill_id,
            target: ActionTarget::Entity { unique_id: target },
        }) => start(world, session, uid, target, Some(ref_skill_id))?,
        ObjectActionRequest::Execute(ActionCommand::CastSkill {
            ref_skill_id,
            target: ActionTarget::None,
        }) => {
            let queue_len = actions(world, uid);
            return buff::cast(world, session, uid, ref_skill_id, queue_len);
        }
        ObjectActionRequest::Execute(ActionCommand::Pickup(ActionTarget::Entity {
            unique_id: item,
        })) => {
            if world.ground_item(item).is_none() || !world.knows(session, item) {
                return Err(Reason::NotHandled);
            }
            let f = fighter(world, uid);
            f.pickup = Some(item);
            let queue_len = if f.attack.is_some() {
                f.queued = None;
                2
            } else {
                1
            };
            vec![Packet::ObjectActionResponse(
                ObjectActionResponse::Started { queue_len },
            )]
        }
        ObjectActionRequest::Cancel => cancel(world, uid),
        _ => return Err(Reason::NotHandled),
    };
    for answer in answers {
        world.send(session, answer);
    }
    Ok(())
}

/// The answers to `uid`'s request to attack `target` with `skill`, `None` for
/// the basic attack.
fn start(
    world: &mut World,
    session: SessionId,
    uid: u32,
    target: u32,
    skill: Option<u32>,
) -> Result<Vec<Packet>, Reason> {
    // Only monsters are attacked yet: a target the client knows that is
    // something else is not handled. One it does not know, or no longer, is
    // taken and refused when the attack starts.
    if world.knows(session, target) && world.monster(target).is_none() {
        return Err(Reason::NotHandled);
    }
    if let Some(id) = skill {
        let c = &world
            .player(uid)
            .expect("a character in the game has a player")
            .character;
        let learned = c.skills.contains(&id);
        let cast = learned.then(|| world.refdata().attack_skill(id, weapon(c)));
        let Some(cast) = cast.flatten() else {
            return Err(Reason::NotHandled);
        };
        if let Some(error) = casting::refusal(world, uid, &cast) {
            return Ok(casting::refused(error, actions(world, uid)).into());
        }
    }
    let f = fighter(world, uid);
    f.pickup = None;
    let attack = Attack {
        target,
        skill,
        started: false,
        swing_ends: None,
        hits_at: None,
    };
    let queue_len = if f.attack.is_some() {
        f.queued = Some(attack);
        2
    } else {
        f.attack = Some(attack);
        1
    };
    Ok(vec![Packet::ObjectActionResponse(
        ObjectActionResponse::Started { queue_len },
    )])
}

/// Each step: every attack whose swing has ended swings again, walks on into
/// reach, takes up the waiting request, or ends with its target's death; a
/// cast lands its hits when they are due, and casts its chain's next step. The
/// monster it is aimed at takes no wander step meanwhile. Then who is to pick
/// an item up and does not attack goes for it, until it has the item or the
/// item is gone (`02 00`).
fn step(world: &mut World) {
    let fighters = world.state::<Fighters>().0.iter();
    let attackers = fighters.filter(|(_, f)| f.attack.is_some());
    let attackers: Vec<u32> = attackers.map(|(uid, _)| *uid).collect();
    for uid in attackers {
        attack(world, uid);
        let next = world.steps() + 1;
        let target = fighter(world, uid).attack.map(|a| a.target);
        if let Some(monster) = target.and_then(|target| world.monster_mut(target)) {
            monster.rest_until = monster.rest_until.max(next);
        }
    }
    let fighters = world.state::<Fighters>().0.iter();
    let pickers = fighters.filter(|(_, f)| f.attack.is_none());
    let pickers = pickers.filter_map(|(uid, f)| Some((*uid, f.pickup?)));
    for (uid, item) in pickers.collect::<Vec<_>>() {
        if fetch(world, uid, item) {
            fighter(world, uid).pickup = None;
            let session = world.player(uid).expect("a picker is a player").session;
            let ended = ObjectActionResponse::Ended { queue_len: 0 };
            world.send(session, Packet::ObjectActionResponse(ended));
        }
    }
}

fn attack(world: &mut World, uid: u32) {
    let now = world.steps();
    let session = world.player(uid).expect("an attacker is a player").session;
    let Some(mut attack) = fighter(world, uid).attack else {
        return;
    };
    if let Some((instance, _)) = attack.hits_at.filter(|&(_, at)| now >= at) {
        attack.hits_at = None;
        fighter(world, uid).attack = Some(attack);
        land(world, uid, attack, instance);
    }
    if attack.swing_ends.is_some_and(|end| now < end) {
        return;
    }
    let ended = attack.swing_ends.is_some();
    let alive = world.monster(attack.target).is_some_and(|m| m.hp > 0);
    let chain = attack.skill.filter(|_| ended && alive);
    let chain = chain.and_then(|id| resolve(world, uid, Some(id))?.chain);
    let f = fighter(world, uid);
    if let Some(next) = chain {
        attack.skill = Some(next);
    } else if ended && f.pickup.is_some() {
        // A pickup that waited behind the swing takes over (`02 01`).
        f.attack = None;
        let started = ObjectActionResponse::Ended { queue_len: 1 };
        world.send(session, Packet::ObjectActionResponse(started));
        return;
    } else if let Some(next) = f.queued.take_if(|_| ended) {
        // A request that waited behind the swing starts now (`02 01`).
        let started = ObjectActionResponse::Ended { queue_len: 1 };
        world.send(session, Packet::ObjectActionResponse(started));
        attack = next;
    } else if ended && attack.skill.is_some() {
        end(world, uid);
        return;
    }
    if !attack.started {
        if let Some(error) = refusal_at_start(world, uid, session, attack) {
            let refused = ObjectActionUpdate::Failure { error };
            world.send(session, Packet::ObjectActionUpdate(refused));
            end(world, uid);
            return;
        }
        attack.started = true;
    }
    attack.swing_ends = None;
    fighter(world, uid).attack = Some(attack);
    let at = world
        .monster(attack.target)
        .filter(|m| m.hp > 0)
        .map(|m| m.position);
    let (Some(at), Some(skill)) = (at, resolve(world, uid, attack.skill)) else {
        end(world, uid);
        return;
    };
    let player = world.player(uid).expect("an attacker is a player");
    let (here, walking) = (player.character.position, player.walk.is_some());
    // The last cast bars an attack with a duration, a reuse and no chain for
    // its casting time and duration: a skill ends without a word (`02 n`)
    // [V original server], a swing waits in reach [F OpenVSRO, 3fd41c714].
    // A swing or cast lasts at least that long, so only a cancel lets it bite.
    let locked = skill.duration_ms > 0 && skill.reuse_ms > 0 && skill.chain.is_none();
    let locked = locked && now < fighter(world, uid).locked_until;
    if locked && attack.skill.is_some() {
        end(world, uid);
        return;
    }
    let reach = skill.reach + BODIES;
    if distance(here, at) <= reach {
        if !locked {
            cast(world, uid, attack, skill);
        }
    } else if !walking {
        // A unit inside reach.
        approach(world, uid, at, reach - 1.0);
    }
}

/// Why `uid`'s attack may not start, if it may not. The original checks an
/// attack when it starts, not only when it is asked for: a skill again as at
/// its request ([`casting::refusal`]), then the target, which must be there and alive
/// [F OpenVSRO, 3fd41c714]; where the original also wants it near, here the
/// client must know it. All 38 refusals for the target in the capture came
/// after the request's `01 01`, or the `02 01` of one that waited; 33 of the
/// targets were gone before the request [V capture, peer vSRO].
fn refusal_at_start(world: &World, uid: u32, session: SessionId, attack: Attack) -> Option<u16> {
    let skill = attack.skill.and_then(|id| resolve(world, uid, Some(id)));
    if let Some(error) = skill.and_then(|skill| casting::refusal(world, uid, &skill)) {
        return Some(error);
    }
    let alive = world.monster(attack.target).is_some_and(|m| m.hp > 0);
    (!alive || !world.knows(session, attack.target)).then_some(NO_TARGET)
}

/// Ends `uid`'s attack, and the request waiting behind it takes its place,
/// to start in the next step; the client is told how many remain (`02 n`),
/// as the original does when its first command ends [F OpenVSRO, 3fd41c714].
fn end(world: &mut World, uid: u32) {
    let f = fighter(world, uid);
    f.attack = f.queued.take();
    let queue_len = u8::from(f.attack.is_some());
    let session = world.player(uid).expect("an attacker is a player").session;
    let ended = ObjectActionResponse::Ended { queue_len };
    world.send(session, Packet::ObjectActionResponse(ended));
}

/// What `uid` attacks with: the skill `skill`, or its weapon's basic attack.
fn resolve(world: &World, uid: u32, skill: Option<u32>) -> Option<AttackSkill> {
    let held = weapon(&world.player(uid)?.character);
    match skill {
        Some(id) => world.refdata().attack_skill(id, held),
        None => world.refdata().basic_attack(held),
    }
}

/// `uid` swings or casts `skill` at its attack's target, and who sees both is
/// told (0xB070). Without a casting time its hits come along; with one they
/// land that long after ([`land`]). A swing ends after its duration and the
/// pause, a cast after its casting time and duration, and a skill cools down
/// from here ([`casting::cool`]); either bars the next for its casting time and
/// duration ([`attack`]).
fn cast(world: &mut World, uid: u32, mut attack: Attack, skill: AttackSkill) {
    let now = world.steps();
    let instance = world.next_action();
    let target = attack.target;
    let before = world.monster(target).map_or(0, |m| m.hp);
    let mut killed = false;
    let kind = if skill.casting_ms == 0 {
        let (damage, kills) = hits(world, uid, target, &skill);
        killed = kills;
        ActionKind::Attack {
            damage: Some(damage),
        }
    } else {
        attack.hits_at = Some((instance, now + steps(skill.casting_ms)));
        ActionKind::None
    };
    let update = ObjectActionUpdate::Success {
        unknown: SWING_WORD,
        skill_id: skill.skill,
        source: uid,
        instance,
        target,
        kind,
    };
    let both = seeing_both(world, uid, target);
    world.broadcast(&both, Packet::ObjectActionUpdate(update));
    if skill.casting_ms == 0 {
        landed(world, uid, target, &skill, before, killed);
    }
    let lasts = match attack.skill {
        None => steps(skill.duration_ms) + SWING_PAUSE,
        Some(_) => steps(skill.casting_ms + skill.duration_ms),
    };
    attack.swing_ends = Some(now + lasts);
    let f = fighter(world, uid);
    if skill.duration_ms > 0 {
        f.locked_until = now + steps(skill.casting_ms + skill.duration_ms);
    }
    f.attack = Some(attack);
    if attack.skill.is_some() {
        casting::cool(world, uid, &skill);
    }
}

/// The hits of a cast with a casting time land (0xB071 to who sees both), if
/// its target is still there.
fn land(world: &mut World, uid: u32, attack: Attack, instance: u32) {
    let target = attack.target;
    let skill = resolve(world, uid, attack.skill);
    let (Some(skill), Some(monster)) = (skill, world.monster(target)) else {
        return;
    };
    let before = monster.hp;
    let (damage, killed) = hits(world, uid, target, &skill);
    let end = SkillEnd::Success {
        instance,
        target,
        kind: ActionKind::Attack {
            damage: Some(damage),
        },
    };
    let both = seeing_both(world, uid, target);
    world.broadcast(&both, Packet::SkillEnd(end));
    landed(world, uid, target, &skill, before, killed);
}

/// Who sees both `uid` and `target`.
fn seeing_both(world: &World, uid: u32, target: u32) -> Vec<SessionId> {
    let observers = world.observers(uid).into_iter();
    observers.filter(|s| world.knows(*s, target)).collect()
}

/// The hits of `uid` with `skill` on `target`, and whether one killed it:
/// each is rolled ([`damage`]) and taken off the monster's HP, the hit that
/// kills is marked (0x80) and the hits after it land on nothing (arm 8) (57
/// of 57 two-hit swings that killed with the first) [V capture, peer vSRO].
/// A hit the monster blocks is arm 2 alone and takes nothing off [V original
/// server].
fn hits(world: &mut World, uid: u32, target: u32, skill: &AttackSkill) -> (DamageContent, bool) {
    let player = world.player(uid).expect("an attacker is a player");
    let hitter = damage::hitter(&player.character, skill, world.refdata());
    let f = fighter(world, uid);
    let saved = f.criticals.get(&skill.skill).copied();
    let mut counter = saved.unwrap_or(hitter.critical);
    let mut blocks = f.blocks.get(&skill.skill).copied();
    let ref_id = world.monster(target).map(|m| m.ref_id);
    let mob = ref_id.and_then(|id| world.refdata().monster(id));
    let mob = mob.expect("an attack hits a placed monster, which has its row");
    let mut hits = Vec::new();
    for _ in 0..skill.hits {
        if world.monster(target).is_some_and(|m| m.hp == 0) {
            let effect = HitEffect::NoPayload { arm: 8 };
            hits.push(SkillPartDamage {
                killing_blow: false,
                effect,
            });
            continue;
        }
        let critical = damage::comes_up(&mut counter, hitter.critical, world.chance());
        // The original draws the block after the critical, at the BR plus the
        // target's block from skills, over 1 plus a hundredth of one of the
        // attacker's blue options [V original server]; neither of those exists
        // here yet. Every attack here carries 'att', for which the original
        // never skips the draw [V original server].
        let block = mob.block;
        if block > 0 && damage::comes_up(blocks.get_or_insert(block), block, world.chance()) {
            hits.push(SkillPartDamage {
                killing_blow: false,
                effect: HitEffect::NoPayload {
                    arm: HIT_ARM_AVOIDED,
                },
            });
            continue;
        }
        let amount = damage::hit(&hitter, &mob, critical, world.chance());
        let monster = world
            .monster_mut(target)
            .expect("an attack hits a placed monster");
        monster.hp = monster.hp.saturating_sub(amount);
        monster.hurt(uid, amount);
        let kind = if critical {
            DamageValue::KIND_CRITICAL
        } else {
            DamageValue::KIND_NORMAL
        };
        let value = DamageValue { kind, amount };
        hits.push(SkillPartDamage {
            killing_blow: monster.hp == 0,
            effect: HitEffect::Damage { value, unknown: 0 },
        });
        if monster.hp == 0 {
            monster.walk = None;
        }
    }
    let f = fighter(world, uid);
    f.criticals.insert(skill.skill, counter);
    if let Some(blocks) = blocks {
        f.blocks.insert(skill.skill, blocks);
    }
    let killed = hits.iter().any(|hit| hit.killing_blow);
    let damage = DamageContent {
        instance_count: skill.hits,
        entities: vec![PerEntityDamage { target, hits }],
    };
    (damage, killed)
}

/// After `uid`'s hits on `target`, which had `before` HP: who has the
/// monster selected is told its HP (0x3057) if the hits changed it, who sees
/// it its death (0x30BF) if they `killed` it, and `uid` pays the MP of
/// `skill` ([`casting::pay`]). The original sends 0x3057 only when the monster's HP,
/// MP or state changed since the last one [V original server]; a monster here
/// has only HP so far.
fn landed(
    world: &mut World,
    uid: u32,
    target: u32,
    skill: &AttackSkill,
    before: u32,
    killed: bool,
) {
    let hp = world.monster(target).map_or(0, |m| m.hp);
    if hp != before {
        let bars = EntityBarsUpdate {
            unique_id: target,
            source: BARS_SOURCE_DAMAGE,
            flag: BARS_FLAG_HP | BARS_FLAG_BAD_STATUS,
            hp: Some(hp),
            mp: None,
            unknown16: None,
            bad_status: Some(0),
            bad_status_levels: Vec::new(),
        };
        let selecting = world.selecting(target);
        world.broadcast(&selecting, Packet::EntityBarsUpdate(bars));
    }
    if killed {
        monster::fell(world, target);
        let dead = EntityStateUpdate {
            unique_id: target,
            kind: STATE_KIND_LIFE,
            value: LIFE_STATE_DEAD,
            unk_u8_00: None,
        };
        let observers = world.observers(target);
        world.broadcast(&observers, Packet::EntityStateUpdate(dead));
        reward::killed(world, uid, target);
    }
    casting::pay(world, uid, skill);
}
