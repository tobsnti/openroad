//! The buffs a character casts with 0x7074 `01 04 <id> 00`, or `01 <uid>` at the
//! end for one on another, how long they run, and what they add to the values and
//! the hits of whom they are on meanwhile. What heals or calms monsters is cast the
//! same way, but works once and does not run.
//!
//! Idea: a cast is two steps, [`begin`] and [`finish`], with the casting time
//! between them. A buff that waits its turn is cast in the queue of the
//! caster's attacks, which calls both. One that runs at once, as an imbue does,
//! takes no place in that queue: it is cast while an attack runs, which goes on
//! [V capture, peer vSRO], and its two steps are one. The original ends such a
//! cast in its next 0.3 s round (0xB071 0 to 323 ms after the 0xB070); this
//! server sends all of it when asked, in the same order (ADR-0009).

use std::collections::BTreeMap;

use packets::agent::character_data::ActiveBuff;
use packets::agent::entity_spawn::SpawnedEntity;
use packets::agent::ingame::{
    ActionKind, BuffAdd, BuffRemove, LinkAdd, ObjectActionUpdate, SkillEnd,
};
use packets::Packet;

use super::whom::{hp_left, whom};
use super::{disguise, ground, hidden, music, scroll, trace, wall};
use crate::boosts::{Boosts, Value};
use crate::casting;
use crate::features::movement::api::update_speeds;
use crate::refdata::{Buff, Falcon, Feed, Heal, Shape};
use crate::registrar::Registrar;
use crate::sight::shown_name;
use crate::spirit;
use crate::tick::{steps, Stage, STEPS_PER_SECOND};
use crate::values;
use crate::walk::air_distance;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Running>();
    r.timer(Stage::Combat, step);
    r.boosts(|world, uid| on(world, uid).map(|b| b.buff.boosts).sum());
    r.look(look);
    r.monster_look(look);
    r.on_unlearn(|world, uid, skill| {
        end(world, uid, |b| b.of.is_none() && b.buff.cast.skill == skill);
    });
    r.on_leave(|world, uid| {
        leave_less(world, uid, |_| true);
        let running = world.state_mut::<Running>().0.remove(&uid);
        scroll::note(world, uid, &running.unwrap_or_default());
    });
}

/// The 0x3057 source of the HP a skill gives [F OpenVSRO, e404152d5].
pub(crate) const SOURCE_HEAL: u16 = 0x40;

/// That of what a buff takes as it ends ([`leave_less`]) [F OpenVSRO, e404152d5].
const NO_SOURCE: u16 = 0;

/// Why a buff is refused for one that runs ([`place`]) [V original server].
pub(super) const HELD: u16 = 0x300C;

/// Why a link is refused to who holds as many as they may [F OpenVSRO, e404152d5].
pub(super) const TOO_MANY: u16 = 0x3029;

/// Why who is of too high a level is not raised [F OpenVSRO, e404152d5].
const TOO_HIGH: u16 = 0x3012;

/// The buffs running on each character or monster, by its uid. What a character casts does
/// not outlast a teleport or a logout; what a scroll gives does ([`scroll`])
/// [F OpenVSRO, e404152d5].
#[derive(Default)]
struct Running(BTreeMap<u32, Vec<Active>>);

/// A buff running on a character.
#[derive(Clone, Copy)]
pub(super) struct Active {
    pub buff: Buff,
    /// Who gave it.
    pub by: u32,
    /// The instance its 0xB0BD names, and its 0xB072 again.
    pub instance: u32,
    /// The step it started.
    pub since: u64,
    /// The HP and MP it gives each time, if it heals and is no aura ([`spread`]).
    gives: Option<(u32, u32)>,
    /// Whose aura or link it is, if it came from another, and the instance it has there, or
    /// the object on the ground it came from ([`ground`]).
    pub of: Option<(u32, u32)>,
    /// Whom its caster tied to them with it. This end of a link only says that it runs:
    /// it holds no place, adds nothing, and is shown to nobody who comes later
    /// [F OpenVSRO, e404152d5].
    pub to: Option<u32>,
    /// What it still takes, if it is a wall ([`wall`]).
    pub left: Option<u32>,
}

impl Active {
    /// How long it still runs at the step `now`, in ms.
    pub fn left_ms(&self, now: u64) -> u32 {
        let ran = (now - self.since) * 1000 / STEPS_PER_SECOND;
        let ran = u32::try_from(ran).unwrap_or(u32::MAX);
        self.buff.dura_ms.map_or(0, |ms| ms.saturating_sub(ran))
    }

    /// What it gives again at the step `now` (`'puls'`), but not when it ends.
    fn gives_again(&self, now: u64) -> Option<(u32, u32)> {
        self.gives.filter(|_| self.heals_again(now))
    }

    fn heals_again(&self, now: u64) -> bool {
        let every = self.buff.heal.and_then(|heal| heal.every_ms).map(steps);
        let due = |every| now > self.since && (now - self.since).is_multiple_of(every);
        every.is_some_and(due) && self.left_ms(now) > 0
    }
}

pub(super) fn running(world: &World, uid: u32) -> &[Active] {
    let running = world.state::<Running>().0.get(&uid);
    running.map_or(&[], Vec::as_slice)
}

fn look(world: &World, uid: u32, shown: &mut SpawnedEntity) {
    if let Some(state) = &mut shown.state {
        let shown = |b: &Active| ActiveBuff {
            ref_skill_id: b.buff.cast.skill,
            buff_instance_id: b.instance,
            holder: holder(&b.buff, b.of),
        };
        state.buffs.extend(on(world, uid).map(shown));
    }
}

/// The buffs that are on `uid`: all that run there but for its ends of links.
pub(super) fn on(world: &World, uid: u32) -> impl Iterator<Item = &Active> {
    running(world, uid).iter().filter(|b| b.to.is_none())
}

/// All that runs, each with whom it runs on.
pub(super) fn all(world: &World) -> impl Iterator<Item = (u32, &Active)> {
    let running = world.state::<Running>().0.iter();
    running.flat_map(|(uid, buffs)| buffs.iter().map(|b| (*uid, b)))
}

/// The buff `id` as `uid` casts it, if they learned it or their devil's spirit lends it. One for
/// a target whose row names no range reaches as far as their weapon [F OpenVSRO, e404152d5].
pub(crate) fn learned(world: &World, uid: u32, id: u32) -> Option<Buff> {
    let (c, refdata) = (&world.player(uid)?.character, world.refdata());
    let learned = refdata.learned_buff(&c.skills, id);
    let lent = || refdata.learned_buff(spirit::skills(c, refdata), id);
    let mut buff = learned.or_else(lent)?;
    if buff.targeted && buff.reach == 0.0 {
        buff.reach = refdata.reach(values::weapon(c), &world.boosts(uid));
    }
    Some(buff)
}

/// Why `uid` may not cast `buff` now, if it may not: as an attack skill
/// ([`casting::refusal`]), one that hides ([`hidden::refusal`]) or makes it look like somebody
/// else ([`disguise::refusal`]), a dance without a song
/// ([`music::refusal`]), a wall behind another ([`wall::refusal`]), and then for the buffs
/// that run ([`place`]), as the original checks [V original server]. One for a target is
/// [`barred`] later.
pub(crate) fn refusal(world: &World, uid: u32, buff: &Buff) -> Option<u16> {
    let refusal = casting::refusal(world, uid, &buff.cast);
    let refusal = refusal.or_else(|| hidden::refusal(world, uid, buff));
    let refusal = refusal.or_else(|| disguise::refusal(world, uid, buff));
    let refusal = refusal.or_else(|| music::refusal(world, uid, buff));
    let refusal = refusal.or_else(|| wall::refusal(world, uid, buff));
    let held = || tied(world, uid, buff, None).or(place(world, uid, buff).err());
    refusal.or_else(|| held().filter(|_| !buff.targeted))
}

/// Why `uid` may not start to cast `buff` on `target`, if it may not: it does not raise
/// one of their level, it is not to look like them ([`disguise::barred`]), it gets no essence of
/// that monster ([`disguise::keeps_its`]), no link may tie the
/// two ([`tied`]), or the buffs that run there leave it no place ([`place`])
/// [F OpenVSRO, e404152d5].
pub(crate) fn barred(world: &World, uid: u32, buff: &Buff, target: u32) -> Option<u16> {
    if let Some(capture) = &buff.captures {
        return disguise::keeps_its(world, capture, target);
    }
    let level = world.player(target)?.character.level;
    if buff.revives.is_some_and(|r| level > r.most_level) {
        return Some(TOO_HIGH);
    }
    if buff.masks.is_some() {
        return disguise::barred(world, buff, target).or_else(|| place(world, uid, buff).err());
    }
    let tied = tied(world, uid, buff, Some(target));
    tied.or_else(|| place(world, target, buff).err())
}

/// Why `uid` may not hold one end of the link `buff`, to `target` or to what that lays, if it
/// may not: another link of its kind runs from `uid`, or this one runs to them already or to
/// as many as it may ([`Link`](crate::refdata::Link)) [F OpenVSRO, e404152d5].
pub(super) fn tied(world: &World, uid: u32, buff: &Buff, target: Option<u32>) -> Option<u16> {
    let link = buff.link?;
    let ends = running(world, uid).iter();
    let ends = ends.filter_map(|b| Some((b.buff.link?.kind, b.buff.cast.skill, b.to?)));
    let (same, others): (Vec<_>, Vec<_>) = ends.partition(|end| end.1 == buff.cast.skill);
    let other = link.kind != 0 && others.iter().any(|end| end.0 == link.kind);
    if other || same.iter().any(|end| Some(end.2) == target) {
        return Some(HELD);
    }
    (link.most != 0 && same.len() >= link.most as usize).then_some(TOO_MANY)
}

/// `uid` starts to cast `buff`, on `target` if it is [`Buff::targeted`]. It cools
/// down from here ([`casting::cool`]), and who knows `uid` is told (0xB070). The
/// instance of the cast, for [`finish`].
pub(crate) fn begin(world: &mut World, uid: u32, buff: &Buff, target: Option<u32>) -> u32 {
    music::begins(world, uid, buff);
    world.deed(uid);
    casting::cool(world, uid, &buff.cast);
    announce(world, uid, buff, target)
}

/// Monster `by` casts `buff` on the character `on`, at once.
pub(crate) fn bestow(world: &mut World, by: u32, buff: &Buff, on: u32) {
    announce(world, by, buff, Some(on));
    give(world, by, buff, (on, 100), None);
}

/// The character `uid` has `buff` from here, as if it cast that on itself, whatever else it does.
/// Nothing cools down.
pub(crate) fn take_on(world: &mut World, uid: u32, buff: &Buff) {
    let instance = announce(world, uid, buff, None);
    finish(world, uid, buff, instance, Some(uid));
}

/// Who knows `uid` is told that it casts `buff`, and the instance of the cast, for [`finish`].
pub(super) fn announce(world: &mut World, uid: u32, buff: &Buff, target: Option<u32>) -> u32 {
    let instance = world.next_action();
    let update = ObjectActionUpdate::Success {
        unknown: buff.word(),
        skill_id: buff.cast.skill,
        source: uid,
        instance,
        target: target.unwrap_or(0),
        kind: ActionKind::None,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::ObjectActionUpdate(update));
    instance
}

/// The cast `instance` of `buff` ends, and `on`, or else `uid` itself, gets what it does
/// ([`give`]).
/// Who knows `uid` is told of the end (0xB071; a heal's names whom it is on, and
/// one without a casting time has none [F OpenVSRO, e404152d5]), and `uid` pays
/// the MP ([`casting::pay`]).
///
/// It fails ([`casting::fizzle`]) if `uid` is no longer able to cast it
/// ([`casting::unable`]) or if another buff holds its place on `uid`, which pays
/// nothing then. On someone else it is lost if that place is held by now, and paid
/// for [F OpenVSRO, e404152d5]. The original checks the first in every round of the
/// cast, and ends the buff that gives way when the cast begins. Of the buffs cast
/// here only FRENZYA_DAMAGE has both a casting time, 500 ms, and one that gives way.
///
/// The monsters that it calms feel less threatened by whom it was cast on ([`Buff::calms`]),
/// and it is seen on each of them. Whom it was on, for what else it does to them
/// ([`Buff::revives`], [`Buff::cures`]).
pub(crate) fn finish(
    world: &mut World,
    uid: u32,
    buff: &Buff,
    instance: u32,
    on: Option<u32>,
) -> Vec<u32> {
    let able = casting::unable(world, uid, &buff.cast).is_none();
    let able = able && (buff.targeted || place(world, uid, buff).is_ok());
    if !able {
        casting::fizzle(world, uid, instance);
        return Vec::new();
    }
    let target = on.unwrap_or(uid);
    let heals = !buff.runs();
    if !heals || buff.cast.casting_ms > 0 {
        let ended = SkillEnd::Success {
            instance,
            target: if heals && buff.targeted { target } else { 0 },
            kind: ActionKind::None,
        };
        let observers = world.observers(uid);
        world.broadcast(&observers, Packet::SkillEnd(ended));
    }
    if let Some(capture) = &buff.captures {
        disguise::capture(world, uid, target, capture);
        casting::pay(world, uid, &buff.cast);
        return Vec::new();
    }
    let looks = buff.masks.filter(|_| buff.targeted);
    let looks = looks.and_then(|_| disguise::looks_of(world, target));
    let on = match buff.aura || buff.lies {
        true => vec![(uid, 100)],
        false => whom(world, uid, buff, target),
    };
    match buff.lies {
        true => ground::lay(world, uid, buff),
        false => on.iter().for_each(|on| give(world, uid, buff, *on, None)),
    }
    if let Some(looks) = looks {
        disguise::begins(world, uid, looks);
    }
    if let Some(calm) = &buff.calms {
        let less = calm.fixed + values::weapon_magic(world, uid, calm.of_weapon);
        for (monster, _) in &on {
            world.calmed(target, *monster, less);
        }
    }
    casting::pay(world, uid, &buff.cast);
    on.into_iter().map(|(uid, _)| uid).collect()
}

/// `buff` of the character `by` runs on `uid` from here, or heals it, with `share`
/// percent of its fixed HP and MP, if `uid` has a place for it. What goes on from the
/// instance `aura` of `by` heals nobody by itself ([`spread`]). Who knows `uid` is told
/// of the buff of the next instance (0xB0BD with its [`holder`]; not of a chain, nor of
/// what raises the dead on the living [F OpenVSRO, e404152d5]) and then of the end of the
/// one it takes the place of (0xB072 0 to 2 ms after the 0xB0BD of an imbue, 12 of 12)
/// [V capture, peer vSRO]. The HP that a monster gets from it are the fight's to give.
pub(crate) fn give(
    world: &mut World,
    by: u32,
    buff: &Buff,
    (uid, share): (u32, u32),
    aura: Option<u32>,
) {
    let Ok(replaced) = place(world, uid, buff) else {
        return;
    };
    let observers = world.observers(uid);
    let runs = buff.runs();
    let instance = if runs { world.next_action() } else { 0 };
    let link = buff.link.map(|_| world.next_action());
    let of = aura.or(link).map(|instance| (by, instance));
    let longer = buff.longer_ms.map(u32::to_le_bytes);
    let baits = buff.curse.is_some_and(|curse| curse.baits);
    let bait = baits.then_some(by.to_le_bytes());
    let numbers = [longer, bait].into_iter().flatten().flatten();
    let fields = holder(buff, of).into_iter();
    let added = BuffAdd {
        unique_id: uid,
        ref_skill_id: buff.cast.skill,
        buff_instance_id: instance,
        skill_fields: fields.chain(numbers).collect(),
    };
    let chain = buff.area.is_some_and(|area| area.shape == Shape::Chain);
    let idle = buff.revives.is_some() && !world.player(uid).is_some_and(|p| p.dead);
    if !chain && !idle {
        world.broadcast(&observers, Packet::BuffAdd(added));
    }
    let heals = aura.is_none() && world.player(uid).is_some();
    let heal = buff.heal.filter(|_| heals);
    let gives = heal.map(|heal| amounts(world, by, uid, &heal, share));
    let buff = &fitted(world, uid, *buff);
    if runs {
        let active = Active {
            buff: *buff,
            by,
            instance,
            since: world.steps(),
            gives: gives.filter(|_| !buff.aura),
            of,
            to: None,
            left: buff.wall.map(|wall| wall.holds),
        };
        let running = world.state_mut::<Running>();
        running.0.entry(uid).or_default().push(active);
    }
    match replaced {
        // The buffs of a group add to the same values, so telling them once,
        // when the old one is gone, tells of both.
        Some(old) => {
            // An aura that gives way ends for all, or two would take turns.
            let gone = running(world, uid).iter().find(|b| b.instance == old);
            if let Some((by, aura)) = gone.and_then(|b| b.of) {
                end(world, by, |b| b.instance == aura);
            }
            end(world, uid, |b| b.instance == old);
        }
        None => {
            changed(world, uid, &buff.boosts);
            if buff.hides.is_some() {
                hidden::begins(world, uid);
            }
        }
    }
    if let (Some(heal), Some(gives)) = (heal, gives) {
        restore(world, by, &heal, uid, gives);
    }
    if let Some(instance) = link {
        tie(world, by, buff, instance, uid);
    }
}

/// `buff` with what it adds to the values of `uid`, where that goes by what `uid` has as it
/// begins: with the one it replaces, which ends after this [F OpenVSRO, e404152d5].
fn fitted(world: &World, uid: u32, mut buff: Buff) -> Buff {
    if let Some(percent) = buff.most_defense {
        let v = values::now(world, uid);
        let values = [Value::PhyDefense, Value::MagDefense];
        let has = [v.phy_defense, v.mag_defense];
        buff.boosts.limit(values, percent, has);
    }
    if let Some(percent) = buff.most_stat {
        let c = &world.player(uid).expect("it gets it").character;
        let (strength, intellect) = values::stats(c, &world.boosts(uid));
        let values = [Value::Strength, Value::Intellect];
        let has = [strength, intellect].map(f32::from);
        buff.boosts.limit(values, percent, has);
    }
    if let Some(percents) = buff.of_shield {
        let defense = values::shield_defense(world, uid);
        let part = |percent| (defense * percent as f32 / 100.0).trunc();
        buff.boosts.trade(percents.map(part));
    }
    buff
}

/// `uid` holds its end of the link `buff` to `partner`, a character, a monster or what it laid
/// on the ground, from here, and is told so alone
/// (0xB0BE) [F OpenVSRO, e404152d5].
pub(super) fn tie(world: &mut World, uid: u32, buff: &Buff, instance: u32, partner: u32) {
    let end = Active {
        buff: *buff,
        by: uid,
        instance,
        since: world.steps(),
        gives: None,
        of: None,
        to: Some(partner),
        left: None,
    };
    let running = world.state_mut::<Running>();
    running.0.entry(uid).or_default().push(end);
    // Any other than a character is told without a name.
    let name = world.player(partner).map(|_| shown_name(world, partner));
    let told = LinkAdd {
        ref_skill_id: buff.cast.skill,
        buff_instance_id: instance,
        partner,
        partner_name: name.unwrap_or_default(),
    };
    let session = world.player(uid).expect("it is in the game").session;
    world.send(session, Packet::LinkAdd(told));
}

/// What tells of an aura whether it runs on its caster (1) or is `of` another (2), behind
/// its 0xB0BD and in what shows who carries it [F OpenVSRO, e404152d5].
fn holder(buff: &Buff, of: Option<(u32, u32)>) -> Option<u8> {
    buff.aura.then_some(if of.is_none() { 1 } else { 2 })
}

/// The HP and MP that `heal` of `by` gives `uid`: `share` percent of what is fixed of it,
/// with what the buffs on `by` make more of that, and its part of the maxima of `uid`.
fn amounts(world: &World, by: u32, uid: u32, heal: &Heal, share: u32) -> (u32, u32) {
    let of_weapon = heal.of_weapon.map(|part| match part {
        0 => 0,
        part => values::weapon_magic(world, by, part),
    });
    let max = world.player(uid).map_or((0, 0), |player| {
        values::maxima(&player.character, &world.boosts(uid))
    });
    let of_max = [max.0 * heal.of_max[0] / 100, max.1 * heal.of_max[1] / 100];
    let boosts = world.boosts(by);
    let grown = [Value::HealHp, Value::HealMp].map(|value| boosts.on(value, 100.0) as u32);
    let [hp, mp] =
        [0, 1].map(|n| heal.fixed[n] * share / 100 * grown[n] / 100 + of_weapon[n] + of_max[n]);
    (hp, mp)
}

/// `heal` of the character `by` gives `uid` HP and MP.
fn restore(world: &mut World, by: u32, heal: &Heal, uid: u32, (hp, mp): (u32, u32)) {
    values::heal(world, uid, (hp, mp), SOURCE_HEAL);
    if heal.minded {
        for (by, part) in threats(world, by, hp + mp) {
            world.healed(by, uid, part);
        }
    }
}

/// Whether `buff` may join the buffs on `uid` [V original server]: one of its
/// GroupID, unless that is 0, that is not [`Buff::kept`] refuses it if of a higher
/// level, or else gives way to it; any other must leave it its places. The instance of
/// the buff it takes the place of, or the refusal.
pub(super) fn place(world: &World, uid: u32, buff: &Buff) -> Result<Option<u32>, u16> {
    let group = Some(buff.group_id).filter(|group| *group != 0);
    let same = |b: &&Active| Some(b.buff.group_id) == group && !b.buff.kept;
    let held = on(world, uid).flat_map(|b| b.buff.places);
    match on(world, uid).find(same) {
        Some(b) if b.buff.level > buff.level => Err(HELD),
        Some(b) => Ok(Some(b.instance)),
        None if { held }.any(|p| p != 0 && buff.places.contains(&p)) => Err(HELD),
        None => Ok(None),
    }
}

/// Each step: a buff that heals does so again when it is time. One ends once more
/// than its `'dura'` has passed since its 0xB0BD [V original server], or when its
/// caster no longer wears a whole piece of the gear it names
/// ([`casting::lost_gear`]), but not one that is [`Buff::targeted`], unless it is
/// their end of a link, and a wall ends when it is broken [F OpenVSRO, e404152d5].
fn step(world: &mut World) {
    let now = world.steps();
    let healing = world.state::<Running>().0.iter().flat_map(|(uid, buffs)| {
        let gives = buffs.iter().filter_map(|b| b.gives_again(now));
        gives.map(|gives| (*uid, gives))
    });
    for (uid, gives) in healing.collect::<Vec<_>>() {
        values::heal(world, uid, gives, SOURCE_HEAL);
    }
    let past = |b: &Active, ms| (now - b.since) * 1000 > u64::from(ms) * STEPS_PER_SECOND;
    let over = |b: &Active| b.buff.dura_ms.is_some_and(|ms| past(b, ms));
    let on_other = |b: &Active| b.buff.targeted || b.buff.reveals.is_some();
    let own = |b: &Active| b.to.is_some() || !on_other(b);
    let lost = |uid, b: &Active| own(b) && casting::lost_gear(world, uid, &b.buff.cast);
    let ends = |uid, b: &Active| over(b) || lost(uid, b) || b.left == Some(0);
    let ending = |(&uid, buffs): (&u32, &Vec<Active>)| {
        let ending = buffs.iter().filter(|b| ends(uid, b));
        let ending: Vec<u32> = ending.map(|b| b.instance).collect();
        (!ending.is_empty()).then_some((uid, ending))
    };
    let running = world.state::<Running>().0.iter();
    let ending: Vec<(u32, Vec<u32>)> = running.filter_map(ending).collect();
    for (uid, ending) in ending {
        end(world, uid, |b| ending.contains(&b.instance));
    }
    music::step(world);
    ground::step(world);
    spread(world);
    part(world);
    trace::step(world);
}

/// Each step: an end of a link ends once the other one is gone, that of its caster also
/// once the two are further apart than it reaches [F OpenVSRO, e404152d5].
fn part(world: &mut World) {
    let holds = |(uid, b): &(u32, &Active)| {
        let Some(link) = b.buff.link else {
            return true;
        };
        let has = |uid, end: &dyn Fn(&Active) -> bool| running(world, uid).iter().any(end);
        let laid = |uid| world.skill_object(uid).map(|object| object.position);
        let stands = |uid| world.player(uid).expect("it has it").character.position;
        let place = |uid| laid(uid).unwrap_or_else(|| stands(uid));
        match (b.of, b.to) {
            (Some((by, instance)), _) => has(by, &|b| b.instance == instance),
            (_, Some(to)) => {
                let there = |there: &Active| there.of == Some((*uid, b.instance));
                (laid(to).is_some() || has(to, &there))
                    && (link.range == 0.0 || air_distance(place(*uid), place(to)) <= link.range)
            }
            _ => true,
        }
    };
    let ending = all(world).filter(|end| !holds(end));
    let ending = ending.map(|(uid, b)| (uid, b.instance));
    for (uid, instance) in ending.collect::<Vec<_>>() {
        end(world, uid, |b| b.instance == instance);
    }
}

/// The percent of each hit on `uid` that its party takes for it ([`Buff::divides`]).
pub(crate) fn divides(world: &World, uid: u32) -> Option<u32> {
    on(world, uid).find_map(|b| b.buff.divides)
}

/// The falcon of `uid`, if it has one, and the instance of the buff that called it.
pub(crate) fn falcon(world: &World, uid: u32) -> Option<(Falcon, u32)> {
    on(world, uid).find_map(|b| Some((b.buff.falcon?, b.instance)))
}

/// Who takes a part of each hit on `uid`, a `magical` or a physical one, for a link to it
/// ([`Buff::takes`]), and how many percent.
pub(crate) fn taker(world: &World, uid: u32, magical: bool) -> Option<(u32, u32)> {
    let takes = |b: &Active| (b.of.map(|of| of.0), b.buff.takes[usize::from(magical)]);
    on(world, uid).find_map(|b| match takes(b) {
        (Some(by), percent @ 1..) => Some((by, percent)),
        _ => None,
    })
}

/// Whom the `threat` of `uid` counts for, and how much of it: first who holds a link to it
/// that draws a part ([`Buff::draws`]), then `uid`.
pub(crate) fn threats(world: &World, uid: u32, threat: u32) -> Vec<(u32, u32)> {
    let mut links = on(world, uid).filter_map(|b| Some((b.of?.0, b.buff.draws?)));
    let drawn = links
        .next()
        .map(|(by, percent)| (by, threat * percent / 100));
    let rest = threat - drawn.map_or(0, |(_, part)| part);
    drawn.into_iter().chain([(uid, rest)]).collect()
}

/// One of `uid`'s hits `took` so many HP: who holds a link to it that feeds them gets a part
/// of it ([`Buff::feeds`]), of which there are as many equal ones as such links
/// [F OpenVSRO, e404152d5].
pub(crate) fn feed(world: &mut World, uid: u32, took: u32) {
    let feeds = |b: &Active| Some((b.of?.0, b.buff.feeds?));
    let fed: Vec<(u32, Feed)> = on(world, uid).filter_map(feeds).collect();
    for (by, feed) in &fed {
        if world.player(*by).is_some_and(|player| !player.dead) {
            let part = took / fed.len() as u32;
            let given = feed.percent.map(|n| (part * n / 100).min(feed.most));
            values::heal(world, *by, given.into(), SOURCE_HEAL);
        }
    }
}

/// The skill on `uid` that may stun who hits it, and from less than how far away
/// ([`Buff::stuns_within`]).
pub(crate) fn stuns(world: &World, uid: u32) -> Option<(u32, f32)> {
    on(world, uid).find_map(|b| Some((b.buff.cast.skill, b.buff.stuns_within?)))
}

/// Each step: an aura goes on to who of the party is in its area, and ends for who is
/// not, or whose caster lost it. One that heals gives to who of them has the least of
/// their HP left; it starts on its caster alone, who so gets the first of it
/// [F OpenVSRO, e404152d5].
fn spread(world: &mut World) {
    let now = world.steps();
    let auras = all(world).filter(|(_, b)| b.buff.aura);
    let auras = auras.map(|(uid, b)| (uid, *b));
    let (own, others): (Vec<_>, Vec<_>) = auras.partition(|(_, b)| b.of.is_none());
    let near = |(by, b): (u32, Active)| {
        let near = whom(world, by, &b.buff, by).into_iter().map(|on| on.0);
        ((by, b.instance), (b, Vec::from_iter(near)))
    };
    let auras: BTreeMap<_, _> = own.into_iter().map(near).collect();
    for (uid, b) in others {
        let aura = b.of.and_then(|of| auras.get(&of));
        if !aura.is_some_and(|(_, near)| near.contains(&uid)) {
            end(world, uid, |other| other.instance == b.instance);
        }
    }
    for ((by, instance), (aura, near)) in auras {
        let mut own = running(world, by).iter();
        if !own.any(|b| b.instance == instance) {
            // It gave way to one before it here.
            continue;
        }
        let of = Some((by, instance));
        let has = |uid: &u32| *uid == by || running(world, *uid).iter().any(|b| b.of == of);
        let (on, new): (Vec<u32>, Vec<u32>) = near.into_iter().partition(has);
        if let Some(heal) = aura.buff.heal.filter(|_| aura.heals_again(now)) {
            let left = |uid: &u32| hp_left(world, *uid);
            let weakest = on.into_iter().min_by(|a, b| left(a).total_cmp(&left(b)));
            let weakest = weakest.unwrap_or(by);
            let gives = amounts(world, by, weakest, &heal, 100);
            restore(world, by, &heal, weakest, gives);
        }
        for uid in new {
            give(world, by, &aura.buff, (uid, 100), Some(instance));
        }
    }
}

/// The wall that runs on `uid` takes `amount`.
pub(crate) fn take(world: &mut World, uid: u32, amount: u32) {
    let running = world.state_mut::<Running>().0.get_mut(&uid);
    for b in running.into_iter().flatten() {
        b.left = b.left.map(|left| left.saturating_sub(amount));
    }
}

/// `uid` asks to end its buff of the skill `id` (0x7074 `01 05`), of its links that with
/// `instance`, whichever end of it that is, but not one that [`Buff::stays`], unless it gave
/// that itself [F OpenVSRO, e404152d5].
pub(crate) fn cancel(world: &mut World, uid: u32, id: u32, instance: Option<u32>) {
    let asked = |b: &Active| instance.is_none_or(|instance| instance == b.instance);
    let may_end = |b: &Active| !b.buff.stays || b.to.is_some();
    end(world, uid, |b| {
        b.buff.cast.skill == id && may_end(b) && asked(b)
    });
}

/// `uid` dies, and its buffs end but for those that are [`Buff::kept`] or
/// [`Buff::stays`], which no curse does then [F OpenVSRO, e404152d5].
pub(crate) fn died(world: &mut World, uid: u32) {
    let stays = |b: &Active| b.buff.stays && b.buff.curse.is_none();
    end(world, uid, |b| !b.buff.kept && !stays(b));
}

/// Monster or companion `uid` is gone, and all that ran on it.
pub(crate) fn forget(world: &mut World, uid: u32) {
    end(world, uid, |_| true);
    world.state_mut::<Running>().0.remove(&uid);
}

/// The buffs of `uid` that `ends` picks end, if any does, and who knows `uid` is
/// told of all in one 0xB072 [F OpenVSRO, e404152d5]. Before that it falls to what they leave
/// it ([`Buff::leaves`]).
pub(super) fn end(world: &mut World, uid: u32, ends: impl Fn(&Active) -> bool) {
    leave_less(world, uid, &ends);
    let Some(running) = world.state_mut::<Running>().0.get_mut(&uid) else {
        return;
    };
    let ended: Vec<Active> = running.extract_if(.., |b| ends(b)).collect();
    if ended.is_empty() {
        return;
    }
    scroll::forget(world, uid, &ended);
    let removed = BuffRemove {
        buff_instance_ids: ended.iter().map(|b| b.instance).collect(),
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::BuffRemove(removed));
    let boosts = ended.iter().map(|b| b.buff.boosts).sum();
    changed(world, uid, &boosts);
    if ended.iter().any(|b| b.buff.hides.is_some()) {
        hidden::tell(world, uid);
    }
    if ended.iter().any(|b| b.buff.masks.is_some()) {
        disguise::over(world, uid);
    }
}

/// `uid` keeps no more HP and MP than one of its buffs that `ends` picks leaves it
/// ([`Buff::leaves`]), of the maxima that it has with that buff [F OpenVSRO, e404152d5].
fn leave_less(world: &mut World, uid: u32, ends: impl Fn(&Active) -> bool) {
    let mut ended = running(world, uid).iter().filter(|b| ends(b));
    let leaves = ended.find_map(|b| b.buff.leaves);
    let (Some(leaves), Some(player)) = (leaves, world.player(uid)) else {
        return;
    };
    let c = &player.character;
    let (max_hp, max_mp) = values::maxima(c, &world.boosts(uid));
    let over = |has: u32, max: u32, percent: u32| has.saturating_sub(max * percent / 100);
    let over = (over(c.hp, max_hp, leaves[0]), over(c.mp, max_mp, leaves[1]));
    values::consume(world, uid, over, NO_SOURCE);
}

/// Tells the speeds and the values of `uid` once a buff that adds `boosts` came
/// or went. The original leaves the 0x303D out for a buff that comes and changes
/// nothing the packet shows, but not when that buff goes
/// [F OpenVSRO, e404152d5]; here one rule holds for both (ADR-0009).
fn changed(world: &mut World, uid: u32, boosts: &Boosts) {
    if !boosts.changes_any() || world.player(uid).is_none() {
        return;
    }
    if boosts.changes(Value::Speed) {
        update_speeds(world, uid);
    }
    values::tell(world, uid);
}
