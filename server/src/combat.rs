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

use packets::agent::ingame::{
    ActionCommand, ActionKind, ActionTarget, DamageContent, DamageValue, EntityBarsUpdate,
    EntityStateUpdate, HitEffect, MovementResponse, ObjectActionRequest, ObjectActionResponse,
    ObjectActionUpdate, PerEntityDamage, SkillEnd, SkillPartDamage, BARS_FLAG_BAD_STATUS,
    BARS_FLAG_HP, BARS_FLAG_MP, BARS_SOURCE_DAMAGE, HIT_ARM_AVOIDED, LIFE_STATE_DEAD,
    STATE_KIND_LIFE,
};
use packets::Packet;

use crate::damage;
use crate::features::buff::api as buff;
use crate::monster;
use crate::movement::{in_region, in_world};
use crate::refdata::{AttackSkill, RefData};
use crate::registrar::{Phases, Registrar};
use crate::reward;
use crate::store::{Character, Position};
use crate::tick::STEPS_PER_SECOND;
use crate::values;
use crate::world::{Player, Point, Reason, SessionId, Walk, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(request, Phases::GAME);
    r.refusal::<ObjectActionRequest>(|world, uid| {
        let player = world.player(uid);
        failed(player.map_or(0, actions))
    });
}

/// A character's attack on a monster.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attack {
    pub target: u32,
    /// The skill it casts, `None` for the weapon's basic attack.
    pub skill: Option<u32>,
    /// Whether it passed the checks of its start ([`refusal_at_start`]).
    pub started: bool,
    /// The step its running swing or cast ends; `None` before the first.
    pub swing_ends: Option<u64>,
    /// A cast's hits still to land: its instance and the step they land.
    pub hits_at: Option<(u32, u64)>,
}

/// The inventory slot of the weapon, where the vSRO server's 0x3013 lists it
/// (24 characters with a weapon, all in slot 6) [V capture, peer vSRO].
pub(crate) const WEAPON_SLOT: u8 = 6;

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

/// Why a skill is refused (0xB070 `02 <code>`) [V original server], and an
/// attack whose target is dead or gone when it starts [V capture, peer vSRO].
const NO_MP: u16 = 0x3004;
const COOLING: u16 = 0x3005;
const NO_TARGET: u16 = 0x3006;
const WRONG_WEAPON: u16 = 0x300D;

/// The 0xB074 code that comes with a request refused on arrival [V original
/// server]; the vSRO server sent it with 57 of 57 for cooldown or MP
/// [V capture, peer vSRO].
const REFUSED: u16 = 0x4004;

/// The 0x3057 source of a skill's MP cost (28 of 28 near a cast)
/// [V capture, peer vSRO]; `packets` names none for it yet.
const SOURCE_COST: u16 = 0x04;

/// 0x7074. Attacking a monster with the basic attack or a learned attack
/// skill is answered `01 01` and runs, or waits as `01 02` behind a running
/// attack; a skill may be refused first ([`refusal`]), and either when it
/// starts ([`refusal_at_start`]).
/// Picking up an item on the ground the client knows is answered the same way
/// and runs in [`crate::ground`]; a learned imbue is cast by [`buff::cast`]. A
/// cancel ends either with `02 00`, twice while a swing runs (4 of 4 cancels
/// during a swing, 3 of 3 outside one) [V capture, peer vSRO]. Other actions
/// are not handled yet.
fn request(
    world: &mut World,
    session: SessionId,
    request: ObjectActionRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let now = world.steps();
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
        }) => return buff::cast(world, session, uid, ref_skill_id),
        ObjectActionRequest::Execute(ActionCommand::Pickup(ActionTarget::Entity {
            unique_id: item,
        })) => {
            if world.ground_item(item).is_none() || !world.knows(session, item) {
                return Err(Reason::NotHandled);
            }
            let player = world
                .player_mut(uid)
                .expect("a character in the game has a player");
            player.pickup = Some(item);
            let queue_len = if player.attack.is_some() {
                player.queued = None;
                2
            } else {
                1
            };
            vec![Packet::ObjectActionResponse(
                ObjectActionResponse::Started { queue_len },
            )]
        }
        ObjectActionRequest::Cancel => {
            let player = world
                .player_mut(uid)
                .expect("a character in the game has a player");
            let swinging = player
                .attack
                .take()
                .and_then(|a| a.swing_ends)
                .is_some_and(|end| now < end);
            (player.queued, player.pickup) = (None, None);
            let ended = Packet::ObjectActionResponse(ObjectActionResponse::Ended { queue_len: 0 });
            vec![ended; 1 + usize::from(swinging)]
        }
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
        if let Some(error) = refusal(world, uid, &cast) {
            let player = world.player(uid).expect("checked above");
            return Ok(refused(error, actions(player)).into());
        }
    }
    let player = world
        .player_mut(uid)
        .expect("a character in the game has a player");
    player.pickup = None;
    let attack = Attack {
        target,
        skill,
        started: false,
        swing_ends: None,
        hits_at: None,
    };
    let queue_len = if player.attack.is_some() {
        player.queued = Some(attack);
        2
    } else {
        player.attack = Some(attack);
        1
    };
    Ok(vec![Packet::ObjectActionResponse(
        ObjectActionResponse::Started { queue_len },
    )])
}

/// How many actions of `player` run or wait.
pub(crate) fn actions(player: &Player) -> u8 {
    u8::from(player.attack.is_some()) + u8::from(player.queued.is_some())
}

/// The refusal of a skill for `error` (0xB070 `02 <code>`), with the 0xB074
/// that tells how many actions still run or wait (`queue_len`).
pub(crate) fn refused(error: u16, queue_len: u8) -> [Packet; 2] {
    let update = ObjectActionUpdate::Failure { error };
    [Packet::ObjectActionUpdate(update), failed(queue_len)]
}

/// 0xB074 for a request refused on arrival.
fn failed(queue_len: u8) -> Packet {
    Packet::ObjectActionResponse(ObjectActionResponse::Failed {
        queue_len,
        error: REFUSED,
    })
}

/// Why `uid` may not cast `skill` now, if it may not, in the order the
/// original checks [V original server]: the skill or its group cools down
/// ([`Cooling`]), unless its Action_ReuseDelay is 0; the weapon it holds is
/// not one the skill names (ReqCast_Weapon1 and 2, bare hands type 1); or
/// the MP falls short of its cost ([`cost`]). Between the cooldown and the
/// weapon the original checks the states that bar a cast; none of them
/// exists here yet.
pub(crate) fn refusal(world: &World, uid: u32, skill: &AttackSkill) -> Option<u16> {
    let player = world.player(uid)?;
    let c = &player.character;
    let kind = world.refdata().weapon_kind(weapon(c));
    let named = |(a, b): (u8, u8)| kind.is_some_and(|k| k == a || k == b);
    let cooling = player.cooldowns.get(&Cooling::of(skill));
    if skill.reuse_ms > 0 && cooling.is_some_and(|&from| world.steps() < from) {
        Some(COOLING)
    } else if !skill.weapons.is_none_or(named) {
        Some(WRONG_WEAPON)
    } else if c.mp < cost(c, skill, world.refdata()) {
        Some(NO_MP)
    } else {
        None
    }
}

/// The MP `c` pays for `skill`: its Consume_MP, less for a light armour set
/// ([`values::mp_percent`]). The original adds a share of the maximum MP
/// (Consume_MPRatio) [V original server]; that share is 0 in all 30,661 rows
/// of the user's skilldata, so it is left out.
fn cost(c: &Character, skill: &AttackSkill, refdata: &RefData) -> u32 {
    skill.mp * values::mp_percent(&c.equipment, refdata) / 100
}

/// What a cast cools down: the group of its skill, when it has one, or else
/// the skill. A skill of a group is checked by the group's cooldown alone,
/// which every cast of a skill of the group sets [V original server]. In the
/// user's data SMASH A and D share group 2, and PIERCE A has 17.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cooling {
    Group(u8),
    Skill(u32),
}

impl Cooling {
    fn of(skill: &AttackSkill) -> Self {
        match skill.group {
            0 => Cooling::Skill(skill.skill),
            group => Cooling::Group(group),
        }
    }
}

/// How long `skill` cools down from its 0xB070, in ms: its
/// Action_ReuseDelay, and for a skill with an action at least its casting
/// time and duration, which the original scales by the attack speed, 100
/// for a player [V original server]; when it takes other values is open
/// [U]. The vSRO server refused SMASH until 5.86 s after its cast and took it
/// from 5.98 s, where the user's data says 3 s; the original adds nothing to
/// the delay, so that server's data presumably holds about 6 s [S].
fn cooldown(skill: &AttackSkill) -> u32 {
    match skill.duration_ms {
        0 => skill.reuse_ms,
        _ => skill.reuse_ms.max(skill.casting_ms + skill.duration_ms),
    }
}

/// `skill`, cast at step `now`, starts to cool down ([`cooldown`]).
pub(crate) fn cool(player: &mut Player, skill: &AttackSkill, now: u64) {
    let from = now + steps(cooldown(skill));
    player.cooldowns.insert(Cooling::of(skill), from);
}

/// Each step: every attack whose swing has ended swings again, walks on into
/// reach, takes up the waiting request, or ends with its target's death; a
/// cast lands its hits when they are due, and casts its chain's next step.
pub(crate) fn step(world: &mut World) {
    let attackers: Vec<u32> = world
        .players()
        .filter(|(_, p)| p.attack.is_some())
        .map(|(uid, _)| uid)
        .collect();
    for uid in attackers {
        attack(world, uid);
    }
}

fn attack(world: &mut World, uid: u32) {
    let now = world.steps();
    let player = world.player_mut(uid).expect("an attacker is a player");
    let (session, Some(mut attack)) = (player.session, player.attack) else {
        return;
    };
    if let Some((instance, _)) = attack.hits_at.filter(|&(_, at)| now >= at) {
        attack.hits_at = None;
        player.attack = Some(attack);
        land(world, uid, attack, instance);
    }
    if attack.swing_ends.is_some_and(|end| now < end) {
        return;
    }
    let ended = attack.swing_ends.is_some();
    let alive = world.monster(attack.target).is_some_and(|m| m.hp > 0);
    let chain = attack.skill.filter(|_| ended && alive);
    let chain = chain.and_then(|id| resolve(world, uid, Some(id))?.chain);
    let player = world.player_mut(uid).expect("an attacker is a player");
    if let Some(next) = chain {
        attack.skill = Some(next);
    } else if ended && player.pickup.is_some() {
        // A pickup that waited behind the swing takes over (`02 01`); the
        // character goes for the item in `ground::step`.
        player.attack = None;
        let started = ObjectActionResponse::Ended { queue_len: 1 };
        world.send(session, Packet::ObjectActionResponse(started));
        return;
    } else if let Some(next) = player.queued.take_if(|_| ended) {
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
    world
        .player_mut(uid)
        .expect("an attacker is a player")
        .attack = Some(attack);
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
    let locked = locked && now < player.locked_until;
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
        approach(world, uid, ground(here), ground(at), reach - 1.0);
    }
}

/// Why `uid`'s attack may not start, if it may not. The original checks an
/// attack when it starts, not only when it is asked for: a skill again as at
/// its request ([`refusal`]), then the target, which must be there and alive
/// [F OpenVSRO, 3fd41c714]; where the original also wants it near, here the
/// client must know it. All 38 refusals for the target in the capture came
/// after the request's `01 01`, or the `02 01` of one that waited; 33 of the
/// targets were gone before the request [V capture, peer vSRO].
fn refusal_at_start(world: &World, uid: u32, session: SessionId, attack: Attack) -> Option<u16> {
    let skill = attack.skill.and_then(|id| resolve(world, uid, Some(id)));
    if let Some(error) = skill.and_then(|skill| refusal(world, uid, &skill)) {
        return Some(error);
    }
    let alive = world.monster(attack.target).is_some_and(|m| m.hp > 0);
    (!alive || !world.knows(session, attack.target)).then_some(NO_TARGET)
}

/// Ends `uid`'s attack, and the request waiting behind it takes its place,
/// to start in the next step; the client is told how many remain (`02 n`),
/// as the original does when its first command ends [F OpenVSRO, 3fd41c714].
fn end(world: &mut World, uid: u32) {
    let player = world.player_mut(uid).expect("an attacker is a player");
    player.attack = player.queued.take();
    let queue_len = u8::from(player.attack.is_some());
    let session = player.session;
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

/// The weapon `c` holds, `None` for bare hands.
fn weapon(c: &Character) -> Option<u32> {
    let mut worn = c.equipment.iter();
    worn.find(|item| item.slot == WEAPON_SLOT)
        .map(|item| item.ref_id)
}

/// A position in world coordinates.
pub(crate) fn ground(p: Position) -> Point {
    in_world(
        p.region,
        Point {
            x: p.x,
            y: p.y,
            z: p.z,
        },
    )
}

/// The distance between two positions on the ground, across regions.
pub(crate) fn distance(a: Position, b: Position) -> f32 {
    let (a, b) = (ground(a), ground(b));
    (b.x - a.x).hypot(b.z - a.z)
}

/// Walks character `uid` straight toward `there` until it is `short` units
/// from it; the clients that know it are told where, as for a requested walk.
pub(crate) fn approach(world: &mut World, uid: u32, here: Point, there: Point, short: f32) {
    let (dx, dz) = (there.x - here.x, there.z - here.z);
    let share = 1.0 - short / dx.hypot(dz);
    let to = Point {
        x: here.x + dx * share,
        y: there.y,
        z: here.z + dz * share,
    };
    let player = world.player_mut(uid).expect("an attacker is a player");
    player.walk = Some(Walk {
        from: here,
        to,
        steps: 0,
    });
    let (region, local) = in_region(to);
    let told = MovementResponse {
        unique_id: uid,
        has_destination: true,
        region,
        x: local.x.round() as i32,
        y: local.y.round() as i32,
        z: local.z.round() as i32,
        angle: 0,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::MovementResponse(told));
}

/// How many steps `ms` lasts, rounded up.
fn steps(ms: u32) -> u64 {
    (u64::from(ms) * STEPS_PER_SECOND).div_ceil(1000)
}

/// `uid` swings or casts `skill` at its attack's target, and who sees both is
/// told (0xB070). Without a casting time its hits come along; with one they
/// land that long after ([`land`]). A swing ends after its duration and the
/// pause, a cast after its casting time and duration, and a skill cools down
/// from here ([`cooldown`]); either bars the next for its casting time and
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
    let player = world.player_mut(uid).expect("an attacker is a player");
    let lasts = match attack.skill {
        None => steps(skill.duration_ms) + SWING_PAUSE,
        Some(_) => steps(skill.casting_ms + skill.duration_ms),
    };
    attack.swing_ends = Some(now + lasts);
    if skill.duration_ms > 0 {
        player.locked_until = now + steps(skill.casting_ms + skill.duration_ms);
    }
    if attack.skill.is_some() {
        cool(player, &skill, now);
    }
    player.attack = Some(attack);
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
    let saved = player.criticals.get(&skill.skill).copied();
    let mut counter = saved.unwrap_or(hitter.critical);
    let mut blocks = player.blocks.get(&skill.skill).copied();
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
    let player = world.player_mut(uid).expect("an attacker is a player");
    player.criticals.insert(skill.skill, counter);
    if let Some(blocks) = blocks {
        player.blocks.insert(skill.skill, blocks);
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
/// `skill` ([`pay`]). The original sends 0x3057 only when the monster's HP,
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
    pay(world, uid, skill);
}

/// `uid` pays the MP of `skill` ([`cost`]) as its hits land, and its client
/// alone is told what is left (0x3057): a client that saw 7 imbues of
/// another character was told nothing of their MP [V capture, peer vSRO].
pub(crate) fn pay(world: &mut World, uid: u32, skill: &AttackSkill) {
    let c = &world
        .player(uid)
        .expect("an attacker is a player")
        .character;
    let mp = cost(c, skill, world.refdata());
    if mp == 0 {
        return;
    }
    let player = world.player_mut(uid).expect("an attacker is a player");
    player.character.mp = player.character.mp.saturating_sub(mp);
    let bars = EntityBarsUpdate {
        unique_id: uid,
        source: SOURCE_COST,
        flag: BARS_FLAG_MP,
        hp: None,
        mp: Some(player.character.mp),
        unknown16: None,
        bad_status: None,
        bad_status_levels: Vec::new(),
    };
    let session = player.session;
    world.send(session, Packet::EntityBarsUpdate(bars));
}
