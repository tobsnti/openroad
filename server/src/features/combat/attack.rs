//! Attacking a monster or a character (0x7074). As on the vSRO server, the server runs the
//! swings: one request starts an attack, and the server swings at the target
//! until it dies or the client cancels (47 swings for one request)
//! [V capture, peer vSRO]. A swing lasts its basic attack's
//! Action_ActionDuration and three steps more, and the next one starts when it
//! ends (the median time between two swings is that duration plus 94 to 118 ms,
//! for the fist, the sword and the spear) [V capture, peer vSRO]. Staffs, wands
//! and crossbows have an Action_CastingTime too, which comes on top [F OpenVSRO,
//! e404152d5]. A request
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
//! A cast whose target dies, hides or leaves before the hits land comes to nothing (0xB071 `02`),
//! and so does one whose caster is stunned or without its weapon or MP by then; it costs no MP
//! [F OpenVSRO, e404152d5]. The original ends the attack with it, here that ends when the cast
//! would have.
//!
//! A buff takes its turn among a character's attacks and runs once its casting
//! time has passed; what it does is [`buff`]'s. One for someone else goes the
//! same way as an attack: its caster walks into reach first.
//!
//! The attacker first walks into reach, and strikes only what it sees. What a
//! hit deals is [`damage`]'s, and what a monster does about it is its own
//! business: it is told of its hurt ([`Registrar::on_hurt`]).

use std::collections::{BTreeMap, HashMap};
use std::mem;

use packets::agent::ingame::{
    ActionCommand, ActionKind, ActionTarget, DamageContent, EntityBarsUpdate, EntityStateUpdate,
    HitPosition, ObjectActionRequest, ObjectActionResponse, ObjectActionUpdate, PerEntityDamage,
    SkillEnd, BARS_FLAG_BAD_STATUS, BARS_FLAG_HP, BARS_FLAG_MP, BARS_SOURCE_BAD_STATUS,
    BARS_SOURCE_DAMAGE, BODY_STATE_BERSERK, BODY_STATE_STEALTH, LIFE_STATE_DEAD, STATE_KIND_LIFE,
};
use packets::Packet;

use super::ailment;
use super::batter;
use super::blow::{self, Shares, Toll};
use super::curse;
use super::damage::{self, Dice};
use super::death;
use super::falcon;
use super::knockdown;
use super::leap;
use super::stance;
use super::target;
use super::wall;
use super::wear;
use crate::boosts::{Imbue, Value};
use crate::casting;
use crate::features::buff::api as buff;
use crate::features::movement::api::{approach, halt};
use crate::ground::GAP;
use crate::refdata::{self, Area, AttackSkill, Buff, Cast, Shape};
use crate::registrar::{Phases, Registrar};
use crate::sight;
use crate::store::Position;
use crate::tick::Stage;
use crate::values::{weapon, weapon_threat};
use crate::walk::{ahead, apart, distance, in_world, on_one_floor, short_of, span, Point};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Fighters>();
    r.handle(request, Phases::GAME);
    r.refusal::<ObjectActionRequest>(|world, uid| casting::failed(actions(world, uid)));
    r.dimension("cast", |world, uid| u8::from(casts(world, uid)));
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
    /// The step until which its last cast bars the next ([`locked`]).
    locked_until: u64,
    /// Each skill's counters.
    dice: HashMap<u32, Dice>,
}

impl Fighter {
    /// Whether a new request waits: behind a swing or a cast, but it takes the
    /// place of an attack that is on its way to its target, as the original
    /// has it [F OpenVSRO, e404152d5] (`01 01` again, 98 times)
    /// [V capture, peer vSRO].
    fn swings(&self) -> bool {
        self.attack.is_some_and(|a| a.swing_ends.is_some())
    }
}

/// A character's attack on a monster, or its cast of a buff.
#[derive(Clone, Copy)]
struct Attack {
    /// The monster, or the character a buff is for ([`Buff::targeted`]); `None`
    /// for any other buff and for an attack around the caster.
    target: Option<u32>,
    /// Where on the ground it is cast at, which only leaps ask for ([`leap`]).
    place: Option<HitPosition>,
    /// The skill it casts, `None` for the weapon's basic attack.
    skill: Option<u32>,
    /// Whether it was asked for in stealth ([`refdata::Passives::ambush`]). If it casts no
    /// skill, only its first swing comes out of that [F OpenVSRO, e404152d5].
    from_stealth: bool,
    /// Whether it passed the checks of its start ([`refusal_at_start`]).
    started: bool,
    /// The step its running swing or cast ends; `None` before the first.
    swing_ends: Option<u64>,
    /// A cast's hits still to land, or its buff still to run: its instance and
    /// the step they do.
    hits_at: Option<(u32, u64)>,
    /// The imbue its running swing or cast began under.
    imbue: Option<Imbue>,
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

/// Whether `uid` is in the middle of a cast: its hits are still to land, or a
/// step of its chain is still to come. A swing is none, and a stone counts as one who casts
/// [F OpenVSRO, e404152d5].
pub(crate) fn casts(world: &World, uid: u32) -> bool {
    if buff::petrified(world, uid) {
        return true;
    }
    let fighter = world.state::<Fighters>().0.get(&uid);
    let Some(attack) = fighter.and_then(|f| f.attack) else {
        return false;
    };
    let skill = attack.skill.filter(|_| attack.swing_ends.is_some());
    let skill = skill.and_then(|id| resolve(world, uid, Some(id)));
    attack.hits_at.is_some() || skill.is_some_and(|skill| skill.chain.is_some())
}

/// Character `uid` does no more what its client asked for, which is not told but for the cast
/// that is [`cut`].
pub(crate) fn stop(world: &mut World, uid: u32) {
    cut(world, uid);
    let f = fighter(world, uid);
    (f.attack, f.queued, f.pickup) = (None, None, None);
}

/// The cast of `uid` whose hits are still to land, if it is at one, comes to nothing
/// ([`casting::fizzle`]) and costs no MP.
fn cut(world: &mut World, uid: u32) {
    let attack = fighter(world, uid).attack.as_mut();
    let Some((instance, _)) = attack.and_then(|attack| attack.hits_at.take()) else {
        return;
    };
    casting::fizzle(world, uid, instance);
}

/// What the client of `uid` that cancels is answered. The request that waits is
/// dropped alone (`02 01`), and a skill runs to its end (`03 01 04 40`)
/// [F OpenVSRO, e404152d5]; anything else ends ([`stop`]): with `02 00`, twice
/// while a swing runs (4 of 4 cancels during a swing, 3 of 3 outside one)
/// [V capture, peer vSRO].
fn cancel(world: &mut World, uid: u32) -> Vec<Packet> {
    let ended = |queue_len| Packet::ObjectActionResponse(ObjectActionResponse::Ended { queue_len });
    let f = fighter(world, uid);
    let swings = f.swings();
    if swings && (f.queued.take().is_some() || f.pickup.take().is_some()) {
        return vec![ended(1)];
    }
    if swings && f.attack.is_some_and(|a| a.skill.is_some()) {
        return vec![casting::failed(1)];
    }
    stop(world, uid);
    vec![ended(0); 1 + usize::from(swings)]
}

/// Character `uid`, in the game, breaks off what it does, if it does anything,
/// and its client is told (`02 00`), as when it sits down [F OpenVSRO,
/// e404152d5].
pub(crate) fn break_off(world: &mut World, uid: u32) {
    let f = fighter(world, uid);
    if f.attack.is_none() && f.queued.is_none() && f.pickup.is_none() {
        return;
    }
    stop(world, uid);
    if let Some(session) = world.session_of(uid) {
        let ended = ObjectActionResponse::Ended { queue_len: 0 };
        world.send(session, Packet::ObjectActionResponse(ended));
    }
}

/// The pause after a swing's duration (100 ms, see the module).
const SWING_PAUSE: u64 = 3;

/// The radius of a character's body, 4 in the row of every player model.
pub(super) const CHARACTER_RADIUS: f32 = 4.0;

/// The `unknown` word of every captured basic-attack swing [V capture, peer
/// vSRO: 4754 of 4754]; its meaning is open [U]. The captured casts of SMASH
/// and of the chain carry it too (9 of 9), and so do a monster's blows (47 of
/// 47).
pub(super) const SWING_WORD: u16 = 0x3002;

/// Why an attack is refused whose target is dead or gone when it starts (0xB070
/// `02 <code>`) [V capture, peer vSRO].
pub(super) const NO_TARGET: u16 = 0x3006;
const IN_A_FIGHT: u16 = 0x3028;
/// Who goes about as a monster has the blow of that one ([`refdata::RefData::blow_of`]) and no skill
/// [F OpenVSRO, e404152d5].
const AS_A_MONSTER: u16 = 0x3030;

/// Something stands between the two [V capture, peer vSRO].
const OBSTACLE: u16 = 0x3010;

/// Why an attack and any skill of who is frozen or stunned is refused [F OpenVSRO,
/// e404152d5]. That who lies gets the same reason is [S].
pub(super) const FROZEN: u16 = 0x3009;

/// 0x7074. Attacking a monster with the basic attack or a learned attack
/// skill is answered `01 01` and runs, or waits as `01 02` behind a swing or a
/// cast ([`Fighter::swings`]); a skill may be refused first
/// ([`casting::refusal`]), and either when it starts ([`refusal_at_start`]).
/// Picking up an item is answered the same way, even one that is not there
/// (115 of 115) [V capture, peer vSRO], and run by who asks for the
/// [`pickers`]; a buff is cast by [`start_buff`]. What a cancel does is
/// [`cancel`]'s. In the saddle an attack and any skill are refused [F OpenVSRO,
/// 3fd41c714]. Other actions are not handled yet.
///
/// A buff ends as soon as its caster asks for that, and an attack goes on. In
/// the original that is an action of its own, which waits behind a swing, ends
/// the attack and is answered `02` when done [F OpenVSRO, e404152d5]; but who
/// drops a buff does not mean to stop fighting (ADR-0009).
fn request(
    world: &mut World,
    session: SessionId,
    request: ObjectActionRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    world.stir(uid);
    let answers = match request {
        ObjectActionRequest::Execute(
            ActionCommand::Attack(_) | ActionCommand::CastSkill { .. },
        ) if world.rides(uid) => {
            vec![casting::failed(actions(world, uid))]
        }
        ObjectActionRequest::Execute(ActionCommand::Attack(target)) => {
            start(world, session, uid, target, None)?
        }
        ObjectActionRequest::Execute(ActionCommand::CastSkill {
            ref_skill_id,
            target,
        }) => start(world, session, uid, target, Some(ref_skill_id))?,
        ObjectActionRequest::Execute(ActionCommand::CancelBuff {
            ref_skill_id,
            instance,
        }) => {
            let queue_len = actions(world, uid);
            let started = ObjectActionResponse::Started { queue_len };
            world.send(session, Packet::ObjectActionResponse(started));
            buff::cancel(world, uid, ref_skill_id, instance.0);
            Vec::new()
        }
        ObjectActionRequest::Execute(ActionCommand::Pickup(ActionTarget::Entity {
            unique_id: item,
        })) => {
            let f = fighter(world, uid);
            f.pickup = Some(item);
            f.queued = None;
            let queue_len = if f.swings() {
                2
            } else {
                f.attack = None;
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
/// the basic attack, or to cast the buff `skill` ([`start_buff`]). A skill that
/// needs no target drops the one it is asked for with, and an attack then hits
/// around `uid` [F OpenVSRO, e404152d5]. One that needs a target and has none is taken all
/// the same ([`lacks_target`]). While `uid` is frozen or a stone all are refused.
fn start(
    world: &mut World,
    session: SessionId,
    uid: u32,
    at: ActionTarget,
    skill: Option<u32>,
) -> Result<Vec<Packet>, Reason> {
    let (mut target, place) = match at {
        ActionTarget::None => (None, None),
        ActionTarget::Entity { unique_id } => (Some(unique_id), None),
        ActionTarget::Ground { place } => (None, Some(place)),
    };
    let down = ailment::helpless(world, uid) || knockdown::lies(world, uid);
    if down || buff::petrified(world, uid) {
        return Ok(casting::refused(FROZEN, actions(world, uid)).into());
    }
    if skill.is_some() && world.goes_as(uid).is_some() {
        return Ok(casting::refused(AS_A_MONSTER, actions(world, uid)).into());
    }
    if let Some(buff) = skill.and_then(|id| buff::learned(world, uid, id)) {
        return start_buff(world, session, uid, target, &buff);
    }
    // Only monsters, characters and their companions are attacked: a target the
    // client knows that is something else is not handled. One it does not know, or
    // no longer, is taken and refused when the attack starts.
    target = target.map(|t| world.rider(t));
    let fights = |t| {
        let is_creature = world.monster(t).is_some() || world.player(t).is_some();
        is_creature || world.companion(t).is_some()
    };
    if target.is_some_and(|t| world.knows(session, t) && !fights(t)) {
        return Err(Reason::NotHandled);
    }
    if let Some(id) = skill {
        let c = &world
            .player(uid)
            .expect("a character in the game has a player")
            .character;
        let learned = c.skills.contains(&id);
        let skill = learned.then(|| resolve(world, uid, Some(id)));
        let Some(skill) = skill.flatten() else {
            return Err(Reason::NotHandled);
        };
        // A leap goes to a place: whom it is asked for instead is refused when it starts.
        target = target.filter(|_| skill.targeted || skill.leaps.is_some());
        if let Some(error) = casting::refusal(world, uid, &skill.cast) {
            return Ok(casting::refused(error, actions(world, uid)).into());
        }
    }
    Ok(vec![queue(world, uid, target, place, skill)])
}

/// The answers to `uid`'s request to cast `buff`, for `target` if it is
/// [`Buff::targeted`], which may be refused first ([`buff::refusal`]). One that
/// runs at once is cast here, and `uid` goes on with what it does: the answer
/// counts the attack running and the request waiting (`01 00` 12 times, `01 01` 5
/// times, `01 02` once) [V capture, peer vSRO]. Any other takes its turn
/// ([`queue`]).
fn start_buff(
    world: &mut World,
    session: SessionId,
    uid: u32,
    target: Option<u32>,
    buff: &Buff,
) -> Result<Vec<Packet>, Reason> {
    let target = target.filter(|_| buff.targeted);
    let queue_len = actions(world, uid);
    if let Some(error) = buff_refusal(world, uid, buff) {
        return Ok(casting::refused(error, queue_len).into());
    }
    if !buff.at_once {
        return Ok(vec![queue(world, uid, target, None, Some(buff.cast.skill))]);
    }
    let started = ObjectActionResponse::Started { queue_len };
    world.send(session, Packet::ObjectActionResponse(started));
    let instance = buff::begin(world, uid, buff, None);
    buff::finish(world, uid, buff, instance, Some(uid));
    Ok(Vec::new())
}

/// `uid` is to attack `target` with `skill`, to leap to `place` or to cast the buff
/// `skill`, now or once its running swing or cast ends; what its client is told.
fn queue(
    world: &mut World,
    uid: u32,
    target: Option<u32>,
    place: Option<HitPosition>,
    skill: Option<u32>,
) -> Packet {
    let from_stealth = world.body_state(uid) == BODY_STATE_STEALTH;
    let f = fighter(world, uid);
    f.pickup = None;
    let attack = Attack {
        target,
        place,
        skill,
        from_stealth,
        started: false,
        swing_ends: None,
        hits_at: None,
        imbue: None,
    };
    let queue_len = if f.swings() {
        f.queued = Some(attack);
        2
    } else {
        f.attack = Some(attack);
        1
    };
    Packet::ObjectActionResponse(ObjectActionResponse::Started { queue_len })
}

/// Whether `uid`, which is no monster, can do nothing now: it is [`numb`] or a stone.
pub(crate) fn held(world: &World, uid: u32) -> bool {
    numb(world, uid) || buff::petrified(world, uid)
}

/// Whether `uid`, which is no monster, is frozen, thaws, is stunned or was thrown.
pub(super) fn numb(world: &World, uid: u32) -> bool {
    ailment::still(world, uid) || knockdown::thrown(world, uid).is_some()
}

/// Each step: every attack whose swing has ended swings again, walks on into
/// reach, takes up the waiting request, or ends with its target's death; a
/// cast lands its hits when they are due, and casts its chain's next step. What a
/// character asks for while it thaws waits until it has; the original lets it strike
/// before it can walk [F OpenVSRO, e404152d5].
fn step(world: &mut World) {
    let fighters = world.state::<Fighters>().0.iter();
    let attackers = fighters.filter(|(_, f)| f.attack.is_some());
    let attackers = attackers.map(|(uid, _)| *uid);
    let attackers: Vec<u32> = attackers.filter(|uid| !held(world, *uid)).collect();
    for uid in attackers {
        attack(world, uid);
    }
}

/// The characters whose turn it is to pick an item up, each with the item. One
/// whose swing still runs or who is [`held`] is not among them.
pub(crate) fn pickers(world: &World) -> Vec<(u32, u32)> {
    let fighters = world.state::<Fighters>().0.iter();
    let idle = fighters.filter(|(uid, f)| f.attack.is_none() && !held(world, **uid));
    idle.filter_map(|(uid, f)| Some((*uid, f.pickup?)))
        .collect()
}

/// The pickup of one of the [`pickers`] is over, which its client is told
/// (`02 00`).
pub(crate) fn picked(world: &mut World, uid: u32) {
    fighter(world, uid).pickup = None;
    let session = world.player(uid).expect("a picker is a player").session;
    let ended = ObjectActionResponse::Ended { queue_len: 0 };
    world.send(session, Packet::ObjectActionResponse(ended));
}

fn attack(world: &mut World, uid: u32) {
    let now = world.steps();
    let session = world.player(uid).expect("an attacker is a player").session;
    let Some(mut attack) = fighter(world, uid).attack else {
        return;
    };
    // The swing goes on to its end, as the next cast has to wait for that anyhow ([`locked`]).
    if attack.hits_at.is_some() && target_gone(world, uid, session, attack) {
        attack.hits_at = None;
        cut(world, uid);
    }
    if let Some((instance, _)) = attack.hits_at.filter(|&(_, at)| now >= at) {
        attack.hits_at = None;
        fighter(world, uid).attack = Some(attack);
        land(world, uid, attack, instance);
    }
    // A weapon that breaks ends the attack in the middle of the swing (2 of 2)
    // [V capture, peer vSRO]. This runs in every step of a swing, and to look the skill up
    // costs more than all the rest of the step.
    let broken = attack.started && casting::holds_broken_weapon(world, uid);
    let skill = broken.then(|| resolve(world, uid, attack.skill)).flatten();
    if skill.is_some_and(|skill| skill.cast.weapons.is_some()) {
        refuse(world, uid, casting::BROKEN_WEAPON);
        return;
    }
    if attack.swing_ends.is_some_and(|end| now < end) {
        return;
    }
    let ended = attack.swing_ends.is_some();
    let chain = attack.skill;
    let chain = chain.filter(|_| ended && aim(world, uid, attack).is_some());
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
    } else if ended {
        attack.from_stealth = false;
    }
    let starts = !attack.started;
    if starts {
        if lacks_target(world, uid, attack) {
            end(world, uid);
            return;
        }
        if let Some(error) = refusal_at_start(world, uid, session, attack) {
            refuse(world, uid, error);
            return;
        }
        attack.started = true;
    }
    let buff = buff_of(world, uid, attack);
    let skill = resolve(world, uid, attack.skill);
    // The last arrow may have gone with the swing before.
    if skill.is_some_and(|skill| casting::unloaded(world, uid, &skill.cast)) {
        refuse(world, uid, casting::NO_AMMO);
        return;
    }
    attack.swing_ends = None;
    fighter(world, uid).attack = Some(attack);
    let done = buff.map(|b| (b.cast, b.reach));
    let done = done.or(skill.map(|s| (s.cast, s.reach)));
    let target = aim(world, uid, attack);
    let there = target.is_some() || attack.target.is_none();
    let Some((takes, reach)) = done.filter(|_| there) else {
        end(world, uid);
        return;
    };
    let player = world.player(uid).expect("an attacker is a player");
    let (here, walking) = (player.character.position, player.walk.is_some());
    let chained = skill.is_some_and(|skill| skill.chain.is_some());
    let locked = !chained && locked(world, uid, &takes);
    if locked && attack.skill.is_some() {
        end(world, uid);
        return;
    }
    let reach = batter::reach(world, uid, attack.target, reach);
    let reach = world.boosts(uid).on(Value::Range, reach);
    // Between the centres, so past both bodies [F OpenVSRO, e404152d5].
    let far = target.map(|(at, bodies)| (at, reach + bodies));
    let far = far.filter(|&(at, reach)| distance(here, at) > reach);
    // A swing wants to see its target when it is asked for, however far that is
    // (refused at 124, 349 and 364 units) [V capture, peer vSRO], and whatever
    // strikes when it does. The original tries the later swings of an attack
    // again and again and refuses each [F OpenVSRO, e404152d5]; here it ends. A
    // heal wants to see its target too, a buff that runs does not [F OpenVSRO,
    // e404152d5].
    let looks = starts && attack.skill.is_none() || far.is_none() && !locked;
    let looks = looks && buff.is_none_or(|buff| !buff.runs());
    if looks && target.is_some_and(|(at, _)| !sees(world, uid, at)) {
        refuse(world, uid, OBSTACLE);
        return;
    }
    if let Some((at, reach)) = far {
        if starts || !walking {
            // A unit inside reach, wherever it was going before.
            approach(world, uid, at, reach - 1.0);
        }
        return;
    }
    if starts {
        halt(world, uid);
    }
    match (buff, skill) {
        _ if locked => {}
        (Some(buff), _) => cast_buff(world, uid, attack, &buff),
        (None, Some(skill)) => cast(world, uid, attack, skill),
        (None, None) => {}
    }
}

/// Whether the last cast of `uid` bars `cast`, which has no chain: one with a
/// duration bars the next that has one, and a reuse, for its casting time and
/// duration. A skill then ends without a word (`02 n`) [V original server], a
/// swing waits in reach [F OpenVSRO, 3fd41c714]. A swing or cast lasts at least
/// that long, so only a cancel lets it bite.
fn locked(world: &World, uid: u32, cast: &Cast) -> bool {
    let fighter = world.state::<Fighters>().0.get(&uid);
    let until = fighter.map_or(0, |f| f.locked_until);
    cast.duration_ms > 0 && cast.reuse_ms > 0 && world.steps() < until
}

/// Whether nothing stands between the character `uid` and `there`: it sees what
/// it could walk straight up to [F OpenVSRO, e404152d5], and nothing on another
/// floor.
pub(crate) fn sees(world: &World, uid: u32, there: Position) -> bool {
    let ground = &world.refdata().ground;
    let player = world.player(uid).expect("an attacker is a player");
    let here = ground.place(player.walk, player.character.position);
    // A way is tried a GAP further than it goes, and who stands at a wall has
    // one behind it.
    let to = short_of(in_world(here), in_world(there), GAP);
    on_one_floor(here, there) && ground.way(here, to).is_ok()
}

/// The buff that `attack` is the cast of, if it is one.
fn buff_of(world: &World, uid: u32, attack: Attack) -> Option<Buff> {
    buff::learned(world, uid, attack.skill?)
}

/// Where the target of `uid`'s `attack` is, and what the two bodies add to a reach, if it is
/// there, alive and one to be aimed at: one that `uid` may attack
/// ([`target::aim`]), or for a buff a character of its party, or any other that it does not
/// shun ([`World::shuns`], but a game master shuns nobody) unless it wants one of the party,
/// but `uid` only for a buff that goes on its caster. What raises the dead may be aimed at the
/// living too, for nothing. The hidden have to be found ([`buff::finds`]). What takes the
/// essence of a monster wants a dead one [F OpenVSRO, e404152d5].
fn aim(world: &World, uid: u32, attack: Attack) -> Option<(Position, f32)> {
    if buff::baited(world, uid).is_some_and(|by| attack.target != Some(by)) {
        return None;
    }
    let Some(buff) = buff_of(world, uid, attack) else {
        return target::aim(world, uid, attack.target?, attack.skill);
    };
    let target = attack.target.filter(|t| *t != uid || buff.on_caster)?;
    if buff.captures.is_some() {
        let dead = world.monster(target).filter(|monster| monster.hp == 0)?;
        return Some((dead.position, CHARACTER_RADIUS + dead.data.radius));
    }
    let friend = !buff.party_only && (world.is_gm(uid) || !world.shuns(uid, target));
    let theirs = friend || world.comrades(uid).contains(&target);
    let character = &world.player(target)?.character;
    let able = character.hp > 0 || buff.revives.is_some();
    let able = able && buff::finds(world, uid, target);
    (able && theirs).then_some((character.position, 2.0 * CHARACTER_RADIUS))
}

/// Whether `uid`'s `attack` needs a target, as every swing does, or a place to leap to, and has
/// none. The original takes such a request and ends it in the next step without a code
/// [F OpenVSRO, e404152d5].
fn lacks_target(world: &World, uid: u32, attack: Attack) -> bool {
    if attack.target.is_some() {
        return false;
    }
    let Some(id) = attack.skill else {
        return true;
    };
    if let Some(buff) = buff::learned(world, uid, id) {
        return buff.targeted;
    }
    let skill = resolve(world, uid, Some(id));
    skill.is_some_and(|skill| skill.targeted || skill.leaps.is_some() && attack.place.is_none())
}

/// Whether the target of `uid`'s `attack`, if that has one, is not there for it ([`aim`]). Where
/// the original wants it near, here the client of `uid` must know it.
fn target_gone(world: &World, uid: u32, session: SessionId, attack: Attack) -> bool {
    let known = |target| target == uid || world.knows(session, target);
    let there = |target| known(target) && aim(world, uid, attack).is_some();
    attack.target.is_some_and(|target| !there(target))
}

/// Why `uid` may not cast `buff` now, if it may not ([`buff::refusal`]): nobody hides in a
/// fight either [F OpenVSRO, e404152d5].
fn buff_refusal(world: &World, uid: u32, buff: &Buff) -> Option<u16> {
    let fights = buff.hides.is_some() && stance::fights(world, uid);
    let refusal = buff::refusal(world, uid, buff);
    refusal.or(fights.then_some(IN_A_FIGHT))
}

/// Why `uid`'s attack may not start, if it may not. The original checks an
/// attack when it starts, not only when it is asked for: a skill again as at
/// its request, a swing the same way ([`casting::refusal`]; it costs nothing, so
/// only a broken weapon bars it), then the target ([`target::barred`], [`target_gone`]), and
/// for a buff what runs on it ([`buff::barred`]) [F OpenVSRO, 3fd41c714]. All 38 refusals for
/// the target in the capture came after the request's `01 01`, or the `02 01` of one that
/// waited; 33 of the targets were gone before the request [V capture, peer vSRO].
fn refusal_at_start(world: &World, uid: u32, session: SessionId, attack: Attack) -> Option<u16> {
    if attack.skill.is_some() && world.goes_as(uid).is_some() {
        return Some(AS_A_MONSTER);
    }
    let buff = buff_of(world, uid, attack);
    let refusal = match &buff {
        Some(buff) => {
            // What strikes from the ground is an attack around `uid` too.
            let around = || target::barred(world, uid, None).filter(|_| buff.strikes());
            buff_refusal(world, uid, buff).or_else(around)
        }
        None => {
            let skill = resolve(world, uid, attack.skill);
            let refusal = skill.and_then(|skill| casting::refusal(world, uid, &skill.cast));
            refusal.or_else(|| match skill.and_then(|skill| skill.leaps) {
                Some(leap) => leap::refusal(world, uid, leap, attack.target, attack.place),
                None => target::barred(world, uid, attack.target),
            })
        }
    };
    let gone = target_gone(world, uid, session, attack);
    let refusal = refusal.or(gone.then_some(NO_TARGET));
    let barred = || match &buff {
        Some(buff) => buff::barred(world, uid, buff, attack.target?),
        None => {
            let (skill, target) = (resolve(world, uid, attack.skill)?, attack.target?);
            let refused = buff::refused(world, uid, &skill, target);
            refused.or_else(|| ailment::refused(world, skill.cast.skill, target))
        }
    };
    refusal.or_else(barred)
}

/// `uid`'s attack ends for `error` (0xB070 `02 <code>`).
fn refuse(world: &mut World, uid: u32, error: u16) {
    let session = world.player(uid).expect("an attacker is a player").session;
    let refused = ObjectActionUpdate::Failure { error };
    world.send(session, Packet::ObjectActionUpdate(refused));
    end(world, uid);
}

/// Ends `uid`'s attack, and the request waiting behind it takes its place,
/// to start in the next step; the client is told how many remain (`02 n`),
/// as the original does when its first command ends [F OpenVSRO, 3fd41c714].
fn end(world: &mut World, uid: u32) {
    cut(world, uid);
    let f = fighter(world, uid);
    f.attack = f.queued.take();
    let queue_len = u8::from(f.attack.is_some());
    let session = world.player(uid).expect("an attacker is a player").session;
    let ended = ObjectActionResponse::Ended { queue_len };
    world.send(session, Packet::ObjectActionResponse(ended));
}

/// What `uid` attacks with: the skill `skill`, or the basic attack of its weapon or of the
/// monster as which it goes about.
pub(super) fn resolve(world: &World, uid: u32, skill: Option<u32>) -> Option<AttackSkill> {
    let c = &world.player(uid)?.character;
    let (held, boosts, refdata) = (weapon(c), world.boosts(uid), world.refdata());
    let mut skill = match skill {
        Some(id) => {
            let skill = refdata.attack_skill(id, held, &boosts)?;
            let whole = !skill.harmless || skill.leaps.is_some();
            let whole = whole || skill.curse.is_some();
            let whole = whole || ailment::only_brings(refdata, id);
            whole.then_some(skill)?
        }
        None => match world.goes_as(uid) {
            Some(monster) => refdata.blow_of(monster)?,
            None => refdata.basic_attack(held, &boosts)?,
        },
    };
    let passives = skill.cast.passives;
    skill.reach += refdata.passive(&c.skills, passives.reach);
    if skill.taunt.weapon > 0 {
        skill.taunt.adds += weapon_threat(world, uid, skill.taunt.weapon);
    }
    if let Some(curse) = &mut skill.curse {
        let longer = refdata.passive(&c.skills, passives.lasts) / 100.0;
        curse.lasts_ms += (curse.lasts_ms as f32 * longer) as u32;
    }
    Some(skill)
}

/// `uid` swings or casts `skill` at its attack's target, and who sees both is
/// told (0xB070). Without a casting time its hits come along; with one they
/// land that long after ([`land`]). A swing ends after its duration and the
/// pause, a cast after its casting time and duration, and a skill cools down
/// from here ([`casting::cool`]). It is under the imbue that runs now, and a
/// chain's next step without one under that of the step before
/// [F OpenVSRO, e404152d5].
fn cast(world: &mut World, uid: u32, mut attack: Attack, skill: AttackSkill) {
    world.deed(uid);
    let now = world.steps();
    let instance = world.next_action();
    let chained = attack.imbue.filter(|_| attack.skill.is_some());
    attack.imbue = world.boosts(uid).imbue.or(chained);
    if let Some(target) = attack.target {
        falcon::shows(world, uid, target);
    }
    let mut tolls = Vec::new();
    let end = leap::end(world, uid, &skill, attack.target, attack.place);
    let leap = skill.leaps.zip(end);
    let mut kind = if leap.is_some() && skill.harmless {
        ActionKind::None
    } else if skill.cast.casting_ms == 0 {
        let kind;
        (kind, tolls) = struck(world, uid, attack, &skill);
        kind
    } else {
        attack.hits_at = Some((
            instance,
            now + ailment::steps_of(world, uid, skill.cast.casting_ms),
        ));
        ActionKind::None
    };
    if let Some((leap, to)) = leap {
        kind = leap::kind(leap, to, &kind);
    }
    let update = ObjectActionUpdate::Success {
        unknown: SWING_WORD,
        skill_id: skill.cast.skill,
        source: uid,
        instance,
        target: attack.target.map_or(0, |target| world.mover(target)),
        kind,
    };
    // Who does not see the target has to know where a leap ends too.
    let other = attack.target.filter(|_| leap.is_none());
    let told = seeing_both(world, uid, other);
    world.broadcast(&told, Packet::ObjectActionUpdate(update));
    if let Some((_, to)) = leap {
        sight::put(world, uid, to);
    }
    if skill.cast.casting_ms == 0 {
        complete(world, uid, attack, &skill, tolls);
    }
    let lasts = ailment::steps_of(world, uid, skill.cast.lasts_ms());
    let pause = if attack.skill.is_none() {
        SWING_PAUSE
    } else {
        0
    };
    attack.swing_ends = Some(now + lasts + pause);
    occupy(world, uid, attack, &skill.cast);
    if attack.skill.is_some() {
        casting::cool(world, uid, &skill.cast);
    }
}

/// The character `uid` stops and throws something at `target` that casts `skill` there at once,
/// whatever else it does. Whoever sees both is told (0xB070).
pub(crate) fn hurl(world: &mut World, uid: u32, skill: u32, target: u32) {
    let Some(skill) = resolve(world, uid, Some(skill)) else {
        return;
    };
    world.deed(uid);
    halt(world, uid);
    let (damage, tolls) = hits(world, uid, Some(target), &skill, None);
    let damage = Some(damage);
    let update = ObjectActionUpdate::Success {
        unknown: SWING_WORD,
        skill_id: skill.cast.skill,
        source: uid,
        instance: world.next_action(),
        target: world.mover(target),
        kind: ActionKind::Attack { damage },
    };
    let both = seeing_both(world, uid, Some(target));
    world.broadcast(&both, Packet::ObjectActionUpdate(update));
    landed(world, uid, &skill, tolls);
}

/// `uid` is busy with `attack`, which casts `cast` from here and so bars the
/// next ([`locked`]).
fn occupy(world: &mut World, uid: u32, attack: Attack, cast: &Cast) {
    let ends = world.steps() + ailment::steps_of(world, uid, cast.lasts_ms());
    let f = fighter(world, uid);
    if cast.duration_ms > 0 {
        f.locked_until = ends;
    }
    f.attack = Some(attack);
}

/// `uid` casts `buff`, which runs once its casting time has passed ([`land`]);
/// its duration later the cast ends.
fn cast_buff(world: &mut World, uid: u32, mut attack: Attack, buff: &Buff) {
    let now = world.steps();
    let instance = buff::begin(world, uid, buff, attack.target);
    attack.hits_at = Some((
        instance,
        now + ailment::steps_of(world, uid, buff.cast.casting_ms),
    ));
    attack.swing_ends = Some(now + ailment::steps_of(world, uid, buff.cast.lasts_ms()));
    occupy(world, uid, attack, &buff.cast);
}

/// The hits of a cast with a casting time land (0xB071 to who sees both), or its buff runs
/// ([`buff::finish`]), if `uid` is still able to cast it ([`casting::unable`]).
fn land(world: &mut World, uid: u32, attack: Attack, instance: u32) {
    if let Some(buff) = buff_of(world, uid, attack) {
        for on in buff::finish(world, uid, &buff, instance, attack.target) {
            if let Some(revival) = &buff.revives {
                death::offer(world, uid, on, revival);
            }
            if let Some(cure) = &buff.cures {
                ailment::cure(world, on, cure);
            }
        }
        return;
    }
    let able = |skill: &AttackSkill| casting::unable(world, uid, &skill.cast).is_none();
    let Some(skill) = resolve(world, uid, attack.skill).filter(able) else {
        return casting::fizzle(world, uid, instance);
    };
    let (kind, tolls) = struck(world, uid, attack, &skill);
    let end = SkillEnd::Success {
        instance,
        target: attack.target.map_or(0, |target| world.mover(target)),
        kind,
    };
    let both = seeing_both(world, uid, attack.target);
    world.broadcast(&both, Packet::SkillEnd(end));
    complete(world, uid, attack, &skill, tolls);
}

/// The [`hits`] of `uid`'s `attack` with `skill` as its frame tells them, and what they do;
/// a curse has none of its own.
fn struck(
    world: &mut World,
    uid: u32,
    attack: Attack,
    skill: &AttackSkill,
) -> (ActionKind, Vec<(u32, Toll)>) {
    if skill.curse.is_some() {
        return (ActionKind::None, Vec::new());
    }
    let mut skill = *skill;
    if attack.from_stealth {
        let learned = &world
            .player(uid)
            .expect("an attacker is a player")
            .character
            .skills;
        skill.ambush = world.refdata().passive(learned, skill.cast.passives.ambush);
    }
    let (damage, tolls) = hits(world, uid, attack.target, &skill, attack.imbue);
    let damage = Some(damage);
    (ActionKind::Attack { damage }, tolls)
}

/// After the frame of `uid`'s `attack` with `skill`: what its hits did ([`landed`]), the
/// curse comes on all it reaches ([`curse::lay`]), whom it threatens if it hits nobody ever,
/// and `uid` pays the MP of the skill once ([`casting::pay`]). A character that it baits is as
/// after a hit that dealt none, and has `uid` selected [F OpenVSRO, e404152d5].
fn complete(
    world: &mut World,
    uid: u32,
    attack: Attack,
    skill: &AttackSkill,
    tolls: Vec<(u32, Toll)>,
) {
    landed(world, uid, skill, tolls);
    let baits = skill.curse.is_some_and(|curse| curse.baits);
    for on in curse::lay(world, uid, attack.target, skill) {
        let baited = world.player(on).filter(|_| baits);
        if let Some(session) = baited.map(|player| player.session) {
            world.select(session, uid);
            blow::hurt(world, on, skill.cast.skill, Toll::plain(0), uid);
        } else if skill.harmless && world.monster(on).is_some() {
            stance::engage(world, uid);
            threaten(world, uid, on, skill.taunt.threat([0]));
        }
    }
    casting::pay(world, uid, &skill.cast);
}

/// Who sees both the character `uid` and `other`, if there is one; the client of a
/// character sees it.
pub(super) fn seeing_both(world: &World, uid: u32, other: Option<u32>) -> Vec<SessionId> {
    let own = other.and_then(|other| Some(world.player(other)?.session));
    let knows = |s: &SessionId| other.is_none_or(|other| world.knows(*s, other) || own == Some(*s));
    world.observers(uid).into_iter().filter(knows).collect()
}

/// Whom `skill` of `uid` hits on `target`, what share of its damage each takes,
/// in percent, and whether the hit only jumped there: the target, then who stands
/// in the skill's area ([`around`]), of whom the first takes less even without a
/// target, then who stands in that of `imbue`, which lightning's alone has. A
/// chain goes on only from one who is hit alone. The circle around a monster misses
/// its target too, once that is out of it [F OpenVSRO, e404152d5].
pub(super) fn reached(
    world: &World,
    uid: u32,
    target: Option<u32>,
    skill: &AttackSkill,
    imbue: Option<Imbue>,
) -> Vec<(u32, u32, bool)> {
    let circle = skill
        .area
        .filter(|area| area.shape == Shape::CircleAroundCaster && world.monster(uid).is_some());
    let target = target.filter(|target| {
        circle.is_none_or(|area| around(world, uid, None, &area, skill).contains(target))
    });
    let mut reached: Vec<_> = target.into_iter().map(|uid| (uid, 100, false)).collect();
    let jump = imbue.and_then(|imbue| refdata::area(world.refdata().skill(imbue.skill)?, 1));
    for (area, jumped) in [(skill.area, false), (jump, true)] {
        let alone = reached.len() == 1;
        let Some(area) = area.filter(|area| alone || area.shape != Shape::Chain) else {
            continue;
        };
        let first = reached.first().map(|(first, ..)| *first);
        let others = around(world, uid, first, &area, skill);
        let left = area.most.saturating_sub(reached.len());
        let mut share = 100;
        for other in others.into_iter().take(left) {
            share = share * area.share / 100;
            reached.push((other, share, jumped));
        }
    }
    reached
}

/// The same for `skill` of the character `uid` that lies at `centre`: the first that stand in its
/// area ([`target::near`]), of whom each takes all.
pub(super) fn reached_from(
    world: &World,
    uid: u32,
    skill: &AttackSkill,
    centre: Position,
) -> Vec<(u32, u32, bool)> {
    let Some(area) = skill.area else {
        return Vec::new();
    };
    let near = target::near(world, uid, skill.cast.skill, centre, area.radius);
    let first = near.take(area.most);
    first.map(|other| (other, 100, false)).collect()
}

/// Whom an attack of `uid` takes in ([`target::taken_in`]) in `area` ([`covers`]) of `skill`,
/// which it casts on `target`, nobody once that is dead, or [`AttackSkill::ahead`] as far as it
/// reaches. Another floor shelters them, a wall
/// does not: the original looks for one only on the way to the target, before the cast. A chain takes the nearest first. Otherwise the original goes
/// by the cells of its map [F OpenVSRO, e404152d5], this server by their uids, so where
/// more stand in the area than the skill hits, it may hit others.
fn around(
    world: &World,
    uid: u32,
    target: Option<u32>,
    area: &Area,
    skill: &AttackSkill,
) -> Vec<u32> {
    let used = Some(skill.cast.skill);
    let (from, _) = target::at(world, uid).expect("an attacker is there");
    let own = blow::radius(world, uid);
    let here = in_world(from);
    let centre = match target {
        Some(target) => target::aim(world, uid, target, used).map(|(at, _)| in_world(at)),
        None if skill.ahead => Some(ahead(here, from.heading, skill.reach)),
        None => Some(here),
    };
    let Some(centre) = centre else {
        return Vec::new();
    };
    let way = [here, centre];
    let around = target::known(world, uid, used).filter(|&(other, at, radius)| {
        Some(other) != target
            && on_one_floor(from, at)
            && covers(area, skill.reach, way, in_world(at), [own, radius])
            // Asked last: it goes through the party of `uid`.
            && target::taken_in(world, uid, other)
    });
    let mut around: Vec<_> = around.collect();
    if area.shape == Shape::Chain {
        let far = |at: Position| apart(way[1], in_world(at));
        around.sort_by(|(_, a, _), (_, b, _)| far(*a).total_cmp(&far(*b)));
    }
    around.into_iter().map(|(other, ..)| other).collect()
}

/// Whether `area` takes in a body at `at` that measures `radius`, for a skill of one that
/// measures `own`, reaches `reach` far and is cast from the first point at the second. A
/// circle counts the height and the bodies, a chain the height alone. A line is
/// measured on the ground and by nothing but the distance to it, so it takes in
/// who stands behind the caster too [F OpenVSRO, e404152d5].
fn covers(
    area: &Area,
    reach: f32,
    [from, to]: [Point; 2],
    at: Point,
    [own, radius]: [f32; 2],
) -> bool {
    let bodies = own + radius;
    let (length, reach) = match area.shape {
        Shape::Circle => return apart(to, at) <= area.radius + bodies,
        Shape::CircleAroundCaster => return apart(from, at) <= area.radius + bodies,
        Shape::Chain => return apart(to, at) <= area.radius,
        Shape::Line => (span(from, to), reach),
        Shape::LineToTarget => (apart(from, to), apart(from, to)),
    };
    let off = span(from, at);
    let along = ((to.x - from.x) * (at.x - from.x) + (to.z - from.z) * (at.z - from.z)) / length;
    let beside = off.powi(2) - along.powi(2);
    off <= reach + bodies && beside < (area.radius + radius).powi(2)
}

/// The hits of `uid` with `skill` on `target` and the others in its area
/// ([`reached`]), and what they do to each ([`strike`]), under the imbue that runs or
/// else `imbue`, the one the cast began under [F OpenVSRO, e404152d5].
pub(super) fn hits(
    world: &mut World,
    uid: u32,
    target: Option<u32>,
    skill: &AttackSkill,
    imbue: Option<Imbue>,
) -> (DamageContent, Vec<(u32, Toll)>) {
    let imbue = world.boosts(uid).imbue.or(imbue);
    let imbue = imbue.filter(|_| skill.imbued > 0);
    let reached = reached(world, uid, target, skill, imbue);
    hits_on(world, uid, reached, skill, imbue)
}

/// The same on those `reached`.
pub(super) fn hits_on(
    world: &mut World,
    uid: u32,
    reached: Vec<(u32, u32, bool)>,
    skill: &AttackSkill,
    imbue: Option<Imbue>,
) -> (DamageContent, Vec<(u32, Toll)>) {
    let (mut entities, mut tolls) = (Vec::new(), Vec::new());
    for (target, share, jumped) in reached {
        let (told, toll) = strike(world, uid, target, share, jumped, skill, imbue);
        entities.extend(told);
        tolls.push((target, toll));
    }
    let instance_count = skill.hits;
    let damage = DamageContent {
        instance_count,
        entities,
    };
    (damage, tolls)
}

/// The hits of `uid` with `skill` on `target`, which takes `share` percent of
/// their damage ([`damage::roll`], [`batter::hits`]), as they are told ([`wall::told`]), and their [`Toll`],
/// under `imbue`. Of a hit that `jumped` there, it takes only what is magical
/// [F OpenVSRO, e404152d5].
fn strike(
    world: &mut World,
    uid: u32,
    target: u32,
    share: u32,
    jumped: bool,
    skill: &AttackSkill,
    imbue: Option<Imbue>,
) -> (impl Iterator<Item = PerEntityDamage>, Toll) {
    let player = world.player(uid).expect("an attacker is a player");
    let berserk = world.body_state(uid) == BODY_STATE_BERSERK;
    let boosts = world.boosts(uid);
    let part = |skill: &AttackSkill| {
        let hitter = damage::hitter(&player.character, &boosts, berserk, skill, world.refdata());
        (hitter, target::guard(world, target, skill))
    };
    let own = part(skill);
    if let Some(force) = batter::force(world, uid, target, own.0.attack) {
        let shares = Shares::of(world, target, skill);
        let had = *target::hp(world, target);
        let mut hp = had;
        let (hits, dealt) = batter::hits(force, skill.hits, &mut hp, world.chance());
        *target::hp(world, target) = hp;
        let toll = Toll::new(dealt, &hits, shares, skill, had);
        return (wall::told(world.mover(target), hits, None), toll);
    }
    let mut parts = vec![own];
    parts.extend(imbue.map(|imbue| part(&damage::imbued(skill, imbue))));
    if jumped && !skill.magical {
        parts[0].0.class = 0.0;
    }
    if !jumped {
        parts[0].1.falls = knockdown::fall(world, uid, target, skill.cast.skill);
    }
    parts[0].1.returns = target::returns(world, uid, target);
    let lying = knockdown::taken(world, uid, target, Some(skill.cast.skill)).unwrap_or(0);
    let ailing = ailment::taken(world, target, skill.cast.skill);
    for (_, guard) in &mut parts {
        guard.taken *= (lying * ailing) as f32 / 10_000.0;
    }
    let mut shares = Shares::of(world, target, skill);
    let had = *target::hp(world, target);
    let mut hp = had;
    let dice = fighter(world, uid).dice.get(&skill.cast.skill).copied();
    let mut dice = dice.unwrap_or_default();
    let walled = wall::takes(world, target, skill, &mut parts, &mut dice);
    let (hits, dealt, back) = damage::roll(
        &parts[0],
        parts.get(1),
        skill,
        |amount| shares.kept((amount * share / 100).max(1)),
        &mut hp,
        &mut dice,
        world.chance(),
    );
    fighter(world, uid).dice.insert(skill.cast.skill, dice);
    *target::hp(world, target) = hp;
    let mut toll = Toll::new(dealt, &hits, shares, skill, had);
    toll.back = back;
    let struck = toll.counted.struck;
    if walled.is_none() || dealt > 0 {
        let magical = skill.magical || parts.len() > 1;
        ailment::rouse(world, target, dealt > 0 && magical);
    }
    let imbue = imbue.map(|imbue| imbue.skill);
    let mut drawn = 0;
    for skill in imbue.into_iter().chain([skill.cast.skill]) {
        let walled = walled.as_ref();
        if !walled.is_some_and(|walled| walled.keeps_off(world.refdata(), skill)) {
            drawn |= ailment::bring(world, uid, target, skill, struck);
        }
    }
    let hits = damage::with_states(hits, drawn);
    knockdown::throw(world, target, parts[0].1.falls, &hits);
    (wall::told(world.mover(target), hits, walled), toll)
}

/// `source` changed the HP of `uid`, or a state came or went. Who has that monster
/// selected is told its HP and its states (0x3057), as is that character itself, but
/// that it has no state only when it changes [F OpenVSRO, e404152d5]. Of a companion its
/// owner is told, and nobody else, and of a mount its rider, with MP 0 [F OpenVSRO,
/// 3fd41c714]. Who sees it is told the states when they changed, and both when it dies in
/// one (2 of 2) [V capture, peer vSRO].
pub(crate) fn tell_hp(world: &mut World, uid: u32, source: u16) {
    let hp = *target::own_hp(world, uid);
    let (mask, levels, changed) = ailment::news(world, uid);
    let source = if changed {
        source | BARS_SOURCE_BAD_STATUS
    } else {
        source
    };
    let bars = |flag| EntityBarsUpdate {
        unique_id: uid,
        source,
        flag,
        hp: (flag & BARS_FLAG_HP != 0).then_some(hp),
        mp: (flag & BARS_FLAG_MP != 0).then_some(0),
        unknown16: None,
        bad_status: (flag & BARS_FLAG_BAD_STATUS != 0).then_some(mask),
        bad_status_levels: levels.clone(),
    };
    let ridden = world.ridden(uid);
    let sits = ridden.map_or(uid, |(rider, _)| rider);
    let both = if world.player(uid).is_some() && mask == 0 && !changed {
        bars(BARS_FLAG_HP)
    } else if ridden.is_some() {
        bars(BARS_FLAG_HP | BARS_FLAG_MP | BARS_FLAG_BAD_STATUS)
    } else {
        bars(BARS_FLAG_HP | BARS_FLAG_BAD_STATUS)
    };
    let own = world.session_of(world.master(sits));
    let told = own.map_or_else(|| world.selecting(uid), |own| vec![own]);
    world.broadcast(&told, Packet::EntityBarsUpdate(both.clone()));
    let observers = world.observers(sits);
    if changed {
        let states = bars(BARS_FLAG_BAD_STATUS);
        world.broadcast(&observers, Packet::EntityBarsUpdate(states));
    } else if hp == 0 && mask != 0 {
        world.broadcast(&observers, Packet::EntityBarsUpdate(both));
    }
}

/// After `uid`'s hits, with what they did to each target: `uid`'s weapon may lose a point,
/// it is in a fight if there are any, who holds a link to it may get a part of them
/// ([`buff::feed`]), and the damage is told, for a monster by [`lost`] and
/// for a character by [`blow::hurt`]. In the end it takes what they give back of it.
pub(super) fn landed(world: &mut World, uid: u32, skill: &AttackSkill, tolls: Vec<(u32, Toll)>) {
    wear::weapon(
        world,
        uid,
        tolls.iter().map(|(_, toll)| toll.counted.struck).sum(),
    );
    if !tolls.is_empty() {
        stance::engage(world, uid);
        world.stir(uid);
    }
    blow::drain(world, uid, &tolls);
    let mut given = Vec::new();
    for (target, mut toll) in tolls {
        given.push((target, mem::take(&mut toll.back)));
        ailment::answer(world, target, uid, &toll);
        buff::feed(world, uid, toll.took);
        if skill.harmless {
            // It tells the states, which else go with what a hit took.
            let struck = world.mover(target);
            tell_hp(world, struck, BARS_SOURCE_DAMAGE);
        }
        if world.monster(target).is_none() {
            blow::hurt(world, target, skill.cast.skill, toll, uid);
        } else if skill.harmless {
            threaten(world, uid, target, toll.threat);
        } else if toll.dealt > 0 {
            lost(world, uid, target, &toll, BARS_SOURCE_DAMAGE);
        }
    }
    for (target, back) in given {
        blow::give_back(world, uid, skill.cast.skill, &back, target);
    }
}

/// Monster `uid` lost what `toll` dealt by `source`, which counts for the character `by`,
/// or whose companion that is, and is threatened with it, by a burn too, unlike in the
/// original [F OpenVSRO, e404152d5]. What another monster deals it counts for who confused that
/// ([`ailment::confused`]), if somebody did. Who has the monster selected is told its HP
/// ([`tell_hp`]), who sees it its death (0x30BF) if it died of it, and the modules either
/// way. A structure is threatened by nobody, and does not die: what becomes of it says
/// [`World::structure_struck`], which is told of the death of a guard too. Nobody else gains by
/// that one.
pub(super) fn lost(world: &mut World, by: u32, uid: u32, toll: &Toll, source: u16) {
    tell_hp(world, uid, source);
    let master = match world.monster(by) {
        Some(_) => ailment::confused(world, by).map_or(0, |(_, by)| by),
        None => world.master(by),
    };
    let monster = world.monster_mut(uid).expect("it is there to lose HP");
    monster.hurt(master, toll.dealt);
    if monster.structure.is_some() {
        return world.structure_struck(master, uid, toll.dealt);
    }
    if monster.hp > 0 {
        return threaten(world, by, uid, toll.threat);
    }
    monster.walk = None;
    let killer = if monster.guard.is_none() {
        master
    } else {
        world.structure_struck(master, uid, toll.dealt);
        let guard = world.monster_mut(uid).expect("its body lies there");
        guard.hurt_by.clear();
        0
    };
    let dead = EntityStateUpdate {
        unique_id: uid,
        kind: STATE_KIND_LIFE,
        value: LIFE_STATE_DEAD,
        unk_u8_00: None,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::EntityStateUpdate(dead));
    world.killed(killer, uid);
}

/// The character or companion `by` threatens monster `uid`, for whom [`buff::threats`] says.
fn threaten(world: &mut World, by: u32, uid: u32, threat: u32) {
    for (by, part) in buff::threats(world, by, threat) {
        world.hurt(by, uid, part);
    }
}

/// Monster `uid` dies at once. With `by` it is of a hit of that character with
/// the damage of the monster's full HP, so the kill is its own besides whoever
/// hurt it before. Without, nobody gains by it. Whether it was there and alive.
pub(crate) fn slay(world: &mut World, by: Option<u32>, uid: u32) -> bool {
    let monster = world.monster_mut(uid);
    let Some(monster) = monster.filter(|monster| monster.hp > 0) else {
        return false;
    };
    monster.hp = 0;
    if by.is_none() {
        monster.hurt_by.clear();
    }
    let damage = monster.data.max_hp;
    lost(
        world,
        by.unwrap_or(0),
        uid,
        &Toll::plain(damage),
        BARS_SOURCE_DAMAGE,
    );
    true
}
