//! The buffs a character casts with 0x7074 `01 04 <id> 00`, or `01 <uid>` at the
//! end for one on another, how long they run, and what they add to the values and
//! the hits of whom they are on meanwhile. What heals is cast the same way, but
//! works once and does not run.
//!
//! Idea: a cast is two steps, [`begin`] and [`finish`], with the casting time
//! between them. A buff that waits its turn is cast in the queue of the
//! caster's attacks, which calls both. One that runs at once, as an imbue does,
//! takes no place in that queue: it is cast while an attack runs, which goes on
//! [V capture, peer vSRO], and its two steps are one. The original ends such a
//! cast in its next 0.3 s round (0xB071 0 to 323 ms after the 0xB070); this
//! server sends all of it when asked, in the same order (ADR-0009).

use std::collections::BTreeMap;

use bytes::Bytes;
use packets::agent::character_data::ActiveBuff;
use packets::agent::ingame::{ActionKind, BuffAdd, BuffRemove, ObjectActionUpdate, SkillEnd};
use packets::Packet;

use super::scroll;
use super::whom::whom;
use crate::boosts::{Boosts, Value};
use crate::casting;
use crate::features::movement::api::update_speeds;
use crate::refdata::{Buff, Shape};
use crate::registrar::Registrar;
use crate::tick::{steps, Stage, STEPS_PER_SECOND};
use crate::values;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Running>();
    r.timer(Stage::Combat, step);
    r.boosts(|world, uid| running(world, uid).iter().map(|b| b.buff.boosts).sum());
    r.look(|world, uid, shown| {
        if let Some(state) = &mut shown.state {
            let shown = |b: &Active| ActiveBuff {
                ref_skill_id: b.buff.cast.skill,
                buff_instance_id: b.instance,
            };
            state.buffs = running(world, uid).iter().map(shown).collect();
        }
    });
    r.on_leave(|world, uid| {
        let running = world.state_mut::<Running>().0.remove(&uid);
        scroll::note(world, uid, &running.unwrap_or_default());
    });
}

/// The word of a buff's 0xB070 (37 of 37 casts of imbues) [V capture, peer vSRO],
/// and that of a heal's, which is an attack's [F OpenVSRO, e404152d5].
const BUFF_WORD: u16 = 0x3000;
const HEAL_WORD: u16 = 0x3002;

/// The 0x3057 source of the HP a skill gives [F OpenVSRO, e404152d5].
const SOURCE_HEAL: u16 = 0x40;

/// Why a buff is refused for one that runs ([`place`]) [V original server].
const HELD: u16 = 0x300C;

/// The buffs running on each character, by its uid. What a character casts does
/// not outlast a teleport or a logout; what a scroll gives does ([`scroll`])
/// [F OpenVSRO, e404152d5].
#[derive(Default)]
struct Running(BTreeMap<u32, Vec<Active>>);

/// A buff running on a character.
pub(super) struct Active {
    pub buff: Buff,
    /// The instance its 0xB0BD names, and its 0xB072 again.
    pub instance: u32,
    /// The step it started.
    since: u64,
    /// The HP and MP it gives each time, if it heals.
    gives: Option<(u32, u32)>,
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
        let every = steps(self.buff.heal?.every_ms?);
        let due = now > self.since && (now - self.since).is_multiple_of(every);
        self.gives.filter(|_| due && self.left_ms(now) > 0)
    }
}

pub(super) fn running(world: &World, uid: u32) -> &[Active] {
    let running = world.state::<Running>().0.get(&uid);
    running.map_or(&[], Vec::as_slice)
}

/// The buff `id`, if `uid` learned it.
pub(crate) fn learned(world: &World, uid: u32, id: u32) -> Option<Buff> {
    let c = &world.player(uid)?.character;
    let learned = c.skills.contains(&id);
    learned.then(|| world.refdata().buff(id)).flatten()
}

/// Why `uid` may not cast `buff` now, if it may not: as an attack skill
/// ([`casting::refusal`]), and then for the buffs that run ([`place`]), as the
/// original checks [V original server]. It does not ask whether someone else has
/// a place for it [F OpenVSRO, e404152d5].
pub(crate) fn refusal(world: &World, uid: u32, buff: &Buff) -> Option<u16> {
    let refusal = casting::refusal(world, uid, &buff.cast);
    let held = || place(running(world, uid), buff).err();
    refusal.or_else(|| held().filter(|_| !buff.targeted))
}

/// `uid` starts to cast `buff`, on `target` if it is [`Buff::targeted`]. It cools
/// down from here ([`casting::cool`]), and who knows `uid` is told (0xB070). The
/// instance of the cast, for [`finish`].
pub(crate) fn begin(world: &mut World, uid: u32, buff: &Buff, target: Option<u32>) -> u32 {
    let instance = world.next_action();
    let runs = buff.dura_ms.is_some();
    let update = ObjectActionUpdate::Success {
        unknown: if runs { BUFF_WORD } else { HEAL_WORD },
        skill_id: buff.cast.skill,
        source: uid,
        instance,
        target: target.unwrap_or(0),
        kind: ActionKind::None,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::ObjectActionUpdate(update));
    casting::cool(world, uid, &buff.cast);
    instance
}

/// The cast `instance` of `buff` ends, and `on` gets what it does ([`give`]).
/// Who knows `uid` is told of the end (0xB071; a heal's names whom it is on, and
/// one without a casting time has none [F OpenVSRO, e404152d5]), and `uid` pays
/// the MP ([`casting::pay`]).
///
/// It fails if `on` is nobody, because who it was for is gone, if `uid` is no
/// longer able to cast it ([`casting::unable`]) or if another buff holds its
/// place on `uid`, which who knows `uid` is told (0xB071 `02` without a code),
/// and `uid` pays nothing. On someone else it is lost if that place is held, and
/// paid for [F OpenVSRO, e404152d5]. The original checks the first two in every
/// round of the cast, and ends the buff that gives way when the cast begins. Of
/// the buffs cast here only FRENZYA_DAMAGE has both a casting time, 500 ms, and
/// one that gives way.
pub(crate) fn finish(world: &mut World, uid: u32, buff: &Buff, instance: u32, on: Option<u32>) {
    let observers = world.observers(uid);
    let able = casting::unable(world, uid, &buff.cast).is_none();
    let able = able && (buff.targeted || place(running(world, uid), buff).is_ok());
    let Some(on) = on.filter(|_| able) else {
        let failed = SkillEnd::Failure { error: 0, instance };
        world.broadcast(&observers, Packet::SkillEnd(failed));
        return;
    };
    let heals = buff.dura_ms.is_none();
    if !heals || buff.cast.casting_ms > 0 {
        let ended = SkillEnd::Success {
            instance,
            target: if heals && buff.targeted { on } else { 0 },
            kind: ActionKind::None,
        };
        world.broadcast(&observers, Packet::SkillEnd(ended));
    }
    for on in whom(world, uid, buff, on) {
        give(world, uid, buff, on);
    }
    casting::pay(world, uid, &buff.cast);
}

/// `buff` of the character `by` runs on `uid` from here, or heals it, with `share`
/// percent of its fixed HP and MP, if `uid` has a place for it. Who knows `uid` is
/// told of the buff of the next instance (0xB0BD, with nothing behind it: the rows
/// cast here name none of the fields that would add some; not of a chain [F OpenVSRO,
/// e404152d5]) and then of the end of the one it takes the place of (0xB072 0 to 2 ms
/// after the 0xB0BD of an imbue, 12 of 12) [V capture, peer vSRO].
fn give(world: &mut World, by: u32, buff: &Buff, (uid, share): (u32, u32)) {
    let Ok(replaced) = place(running(world, uid), buff) else {
        return;
    };
    let observers = world.observers(uid);
    let runs = buff.dura_ms.is_some();
    let instance = if runs { world.next_action() } else { 0 };
    let added = BuffAdd {
        unique_id: uid,
        ref_skill_id: buff.cast.skill,
        buff_instance_id: instance,
        skill_fields: Bytes::new(),
    };
    if buff.area.is_none_or(|area| area.shape != Shape::Chain) {
        world.broadcast(&observers, Packet::BuffAdd(added));
    }
    let gives = buff.heal.map(|heal| {
        let of_weapon = heal
            .of_weapon
            .map(|part| values::weapon_heal(world, by, part));
        let [hp, mp] = [0, 1].map(|n| heal.fixed[n] * share / 100 + of_weapon[n]);
        (hp, mp)
    });
    if runs {
        let mut buff = *buff;
        if let Some(percent) = buff.most_defense {
            // With the one it replaces, which ends after this [F OpenVSRO, e404152d5].
            let v = values::now(world, uid);
            let most = [v.phy_defense, v.mag_defense].map(|has| has * percent as f32 / 100.0);
            buff.boosts.limit_defenses(most.map(f32::trunc));
        }
        let active = Active {
            buff,
            instance,
            since: world.steps(),
            gives,
        };
        let running = world.state_mut::<Running>();
        running.0.entry(uid).or_default().push(active);
    }
    match replaced {
        // The buffs of a group add to the same values, so telling them once,
        // when the old one is gone, tells of both.
        Some(old) => end(world, uid, |b| b.instance == old),
        None => changed(world, uid, &buff.boosts),
    }
    let Some((hp, mp)) = gives else {
        return;
    };
    values::heal(world, uid, (hp, mp), SOURCE_HEAL);
    if buff.heal.is_some_and(|heal| heal.minded) {
        world.healed(by, uid, hp + mp);
    }
}

/// Whether `buff` may join the buffs `running` [V original server]: one of its
/// GroupID that is not [`Buff::kept`] refuses it if of a higher level, or else
/// gives way to it; any other must leave it its places. The instance of the
/// buff it takes the place of, or the refusal.
fn place(running: &[Active], buff: &Buff) -> Result<Option<u32>, u16> {
    let same = |b: &&Active| b.buff.group_id == buff.group_id && !b.buff.kept;
    let held = running.iter().flat_map(|b| b.buff.places);
    match running.iter().find(same) {
        Some(b) if b.buff.level > buff.level => Err(HELD),
        Some(b) => Ok(Some(b.instance)),
        None if { held }.any(|p| p != 0 && buff.places.contains(&p)) => Err(HELD),
        None => Ok(None),
    }
}

/// Each step: a buff that heals does so again when it is time. One ends once more
/// than its `'dura'` has passed since its 0xB0BD [V original server], or when its
/// caster no longer wears a whole piece of the gear it names
/// ([`casting::lost_gear`]), but not one that is [`Buff::targeted`] [F OpenVSRO,
/// e404152d5].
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
    let lost = |uid, b: &Buff| !b.targeted && casting::lost_gear(world, uid, &b.cast);
    let ends = |uid, b: &Active| over(b) || lost(uid, &b.buff);
    let ending = |(&uid, buffs): (&u32, &Vec<Active>)| {
        let ending = buffs.iter().filter(|b| ends(uid, b));
        (uid, ending.map(|b| b.instance).collect())
    };
    let ending: Vec<(u32, Vec<u32>)> = world.state::<Running>().0.iter().map(ending).collect();
    for (uid, ending) in ending {
        end(world, uid, |b| ending.contains(&b.instance));
    }
}

/// `uid` asks to end its buff of the skill `id` (0x7074 `01 05`).
pub(crate) fn cancel(world: &mut World, uid: u32, id: u32) {
    end(world, uid, |b| b.buff.cast.skill == id);
}

/// `uid` dies, and its buffs end but for those that are [`Buff::kept`]
/// [F OpenVSRO, e404152d5].
pub(crate) fn died(world: &mut World, uid: u32) {
    end(world, uid, |b| !b.buff.kept);
}

/// The buffs of `uid` that `ends` picks end, if any does, and who knows `uid` is
/// told of all in one 0xB072 [F OpenVSRO, e404152d5].
fn end(world: &mut World, uid: u32, ends: impl Fn(&Active) -> bool) {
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
}

/// Tells the speeds and the values of `uid` once a buff that adds `boosts` came
/// or went. The original leaves the 0x303D out for a buff that comes and changes
/// nothing the packet shows, but not when that buff goes
/// [F OpenVSRO, e404152d5]; here one rule holds for both (ADR-0009).
fn changed(world: &mut World, uid: u32, boosts: &Boosts) {
    if !boosts.changes_any() {
        return;
    }
    if boosts.changes(Value::Speed) {
        update_speeds(world, uid);
    }
    values::tell(world, uid);
}
