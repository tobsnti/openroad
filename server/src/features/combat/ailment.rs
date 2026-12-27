//! The states a hit brings ([`Ailment`]) onto a monster or a character on foot. Each
//! landed hit draws for each state in the imbue's row, then for each in the
//! attack's own; [`KINDS`] says what a state does. A monster keeps off its share
//! of the strength; a character will by what it wears, whose options are not read
//! yet. A state runs until its strength is used up, and only a stronger one of its
//! kind takes its place [F OpenVSRO, e404152d5].
//!
//! What a state takes off the values of a character is a part of its [`Boosts`], so
//! whoever reckons with them has it already.

use std::collections::BTreeMap;

use packets::agent::ingame::{
    Ailment, AilmentDamage, EntityHwanSpeedUpdate, EntitySpeedUpdate, StateBoard, StateSlot,
    BARS_SOURCE_AILMENT,
};
use packets::Packet;
use sro_textdata::nest::RefObjChar;

use super::attack::{break_off, lost, tell_hp};
use super::damage::comes_up;
use super::{blow, target};
use crate::boosts::{Boosts, Value};
use crate::features::movement::api::{halt, update_speeds};
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::tick::{steps, Stage, STEPS_PER_SECOND};
use crate::values;
use crate::walk::in_world;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Ailments>();
    r.timer(Stage::Combat, step);
    r.boosts(weakened);
    r.dimension("restraint", |world, uid| {
        if still(world, uid) {
            MOTION_FROZEN
        } else {
            0
        }
    });
    r.look(|world, uid, shown| {
        let Some(state) = &mut shown.state else {
            return;
        };
        if still(world, uid) {
            state.motion_state = MOTION_FROZEN;
        }
        if slowed(world, uid) {
            state.hwan_speed = 100.0 / SLOWED;
        }
    });
    r.on_leave(|world, uid| {
        let ailments = world.state_mut::<Ailments>();
        ailments.counters.retain(|(by, _), _| *by != uid);
        ailments.of.remove(&uid);
        ailments.still.remove(&uid);
    });
}

/// The motion of who is frozen or thaws, by its number in 0x3015 and in the dimension
/// `restraint` of `server/data/msgfilter.tsv`.
const MOTION_FROZEN: u8 = 10;

/// A state and the parameter of a skill row that brings it. The parameter's
/// arguments are its strength, its chance in percent, and a third for what the
/// state does.
struct Kind {
    key: &'static str,
    ailment: Ailment,
    /// What a monster keeps off of its strength, in percent.
    resist: fn(&RefObjChar) -> u32,
    /// How long it lasts for each point of its strength, in ms.
    point_ms: u32,
    /// Which of the `points` of a pill are against it ([`cure`]).
    pill: usize,
    effect: Effect,
}

/// What a state does to who has it.
enum Effect {
    /// It takes HP off it every [`TICK`]: by its third argument, and the MAR and the HP
    /// of who has it.
    Takes(fn(u32, f32, u32) -> u32),
    /// It stands still, also while it thaws ([`THAW`]).
    Freezes,
    /// It goes at the [`SLOWED`] pace, and what it does lasts that much longer.
    Slows,
    /// It has less of its parry, by the third argument in percent.
    Shocks,
}

const SLOWED: f32 = 0.5;

/// The captured fires, of strength 30 and 54 on a monster whose row keeps 40
/// percent off, burned 14.3 and 25.5 s, but burn 13.5 and 24.0 s here: only 36
/// percent were kept off there, and why is not known [U]. A poison takes its
/// argument, but never the last HP. Only fires were captured.
static KINDS: [Kind; 5] = [
    Kind {
        key: "fz",
        ailment: Ailment::Freezing,
        resist: |monster| monster.freezing,
        point_ms: 97,
        pill: 0,
        effect: Effect::Freezes,
    },
    Kind {
        key: "fb",
        ailment: Ailment::Frostbite,
        resist: |monster| monster.frostbite,
        point_ms: 250,
        pill: 1,
        effect: Effect::Slows,
    },
    Kind {
        key: "es",
        ailment: Ailment::ElectricShock,
        resist: |monster| monster.shock,
        point_ms: 500,
        pill: 3,
        effect: Effect::Shocks,
    },
    Kind {
        key: "bu",
        ailment: Ailment::Burn,
        resist: |monster| monster.burn,
        point_ms: 750,
        pill: 2,
        effect: Effect::Takes(|level, absorption, _| burn(level, absorption)),
    },
    Kind {
        key: "ps",
        ailment: Ailment::Poison,
        resist: |monster| monster.poison,
        point_ms: 1000,
        pill: 4,
        effect: Effect::Takes(|damage, _, hp| damage.min(hp - 1)),
    },
];

/// How often a state takes HP: every 2.07 to 2.13 s [V capture, peer vSRO], as
/// the original lets more than 2 s pass [F OpenVSRO, e404152d5].
const TICK: u64 = 21 * STEPS_PER_SECOND / 10;

/// How long who was frozen still stands when it is frozen no more: 1.5 s
/// [F OpenVSRO, e404152d5].
const THAW: u64 = 3 * STEPS_PER_SECOND / 2;

/// What a fire of `level` takes: the original's table of 140 levels, which this
/// formula gives exactly, less the MAR of who burns [F OpenVSRO, e404152d5].
fn burn(level: u32, absorption: f32) -> u32 {
    let level = f64::from(level);
    let growth = 1.02f64.powf(level - 1.0);
    let heat = ((level + 7.0) * (level + 100.0) / 100.0 * growth).round();
    (heat / (1.0 + f64::from(absorption) / 100.0)) as u32
}

#[derive(Default)]
struct Ailments {
    /// Who suffers, by its uid.
    of: BTreeMap<u32, Sufferer>,
    /// The step until which each character stands that was frozen.
    still: BTreeMap<u32, u64>,
    /// The counters of the draws ([`comes_up`]) by the character and the state:
    /// one for all its skills [F OpenVSRO, e404152d5].
    counters: BTreeMap<(u32, &'static str), i32>,
}

#[derive(Default)]
struct Sufferer {
    running: Vec<Running>,
    /// The mask that who sees it was told last.
    told: u32,
}

#[derive(Clone, Copy)]
struct Running {
    kind: &'static Kind,
    strength: u32,
    /// The third argument of its parameter.
    argument: u32,
    /// The character whose hit brought it.
    by: u32,
    ends: u64,
    /// The step it takes HP next.
    takes_at: u64,
}

/// Whether the row of `skill`, which deals no damage, has a state to bring and nothing that
/// is not read, so that nobody pays for a skill that does less than its row says.
pub(super) fn only_brings(refdata: &RefData, skill: u32) -> bool {
    let brings = |key| KINDS.iter().any(|kind| kind.key == key);
    let read = |key| brings(key) || matches!(key, "tant" | "efr" | "getv" | "reqi");
    let row = refdata.skill(skill);
    row.is_some_and(|row| {
        row.params().any(|(key, _)| brings(key)) && row.params().all(|(key, _)| read(key))
    })
}

/// `struck` hits of the character `by` landed on `uid`, with the states of `skill`. A
/// mount gets none.
pub(super) fn bring(world: &mut World, by: u32, uid: u32, skill: u32, struck: u32) {
    let (there, resists) = match world.monster(uid) {
        Some(monster) => (monster.hp > 0, Some(monster.data.resists)),
        None => (lives(world, uid) && !world.rides(uid), None),
    };
    if !there {
        return;
    }
    let boosts = world.boosts(uid);
    let row = world.refdata().skill(skill);
    let arguments = |kind: &'static Kind| {
        let arguments = row?.param(kind.key)?;
        let at = |n: usize| arguments.get(n).copied().unwrap_or(0);
        let strength = at(0) as u32;
        let strength = match &resists {
            Some(monster) => strength * (100 - (kind.resist)(monster).min(100)) / 100,
            None => boosts.weakened(strength, kind.ailment as usize),
        };
        Some((kind, strength, at(1) as i32, at(2) as u32))
    };
    let states: Vec<_> = KINDS.iter().filter_map(arguments).collect();
    let now = world.steps();
    let mut brought = false;
    for (kind, strength, chance, argument) in states {
        let draws = (by, kind.key);
        let counter = world.state::<Ailments>().counters.get(&draws);
        let mut counter = counter.copied().unwrap_or(chance);
        let mut up = false;
        for _ in 0..struck {
            up |= comes_up(&mut counter, chance, world.chance());
        }
        let ailments = world.state_mut::<Ailments>();
        ailments.counters.insert(draws, counter);
        if !up || strength == 0 {
            continue;
        }
        let running = &mut ailments.of.entry(uid).or_default().running;
        let same = |r: &Running| r.kind.key == kind.key;
        if running.iter().any(|r| same(r) && r.strength >= strength) {
            continue;
        }
        running.retain(|r| !same(r));
        let ends = now + steps(strength * kind.point_ms);
        running.push(Running {
            kind,
            strength,
            argument,
            by,
            ends,
            takes_at: now + 1,
        });
        brought = true;
        match kind.effect {
            Effect::Takes(_) => {}
            Effect::Freezes => freeze(world, uid, ends + THAW),
            Effect::Slows => set_pace(world, uid, SLOWED),
            Effect::Shocks => shocked(world, uid),
        }
    }
    if brought {
        tell_board(world, uid);
    }
}

/// The states of `uid`, at most so many of them as `most`, end as much sooner as so many
/// points of their strength last as there are against each in `points`, in the order of
/// the `Param1..5` of a pill. Chance says which, if it has more [F OpenVSRO, e404152d5].
pub(super) fn cure(world: &mut World, uid: u32, points: [u32; 5], most: usize) {
    let now = world.steps();
    let running = world.state::<Ailments>().of.get(&uid);
    let mut cured: Vec<usize> = (0..running.map_or(0, |s| s.running.len())).collect();
    if cured.len() > most {
        world.chance().shuffle(&mut cured);
        cured.truncate(most);
    }
    let Ailments { of, still, .. } = world.state_mut();
    let Some(sufferer) = of.get_mut(&uid) else {
        return;
    };
    for n in cured {
        let r = &mut sufferer.running[n];
        let sooner = steps(points[r.kind.pill] * r.kind.point_ms);
        r.ends = r.ends.saturating_sub(sooner).max(now);
        if matches!(r.kind.effect, Effect::Freezes) {
            still.insert(uid, r.ends + THAW);
        }
    }
    // Of those that end now, [`step`] tells.
    if sufferer.running.iter().all(|r| r.ends > now) {
        tell_board(world, uid);
    }
}

/// Whether the character `uid` is in the game and lives.
fn lives(world: &World, uid: u32) -> bool {
    world.player(uid).is_some_and(|player| !player.dead)
}

/// `uid` stands still until the step `until`. A character breaks off what it does.
fn freeze(world: &mut World, uid: u32, until: u64) {
    if let Some(monster) = world.monster_mut(uid) {
        monster.still_until = until;
        world.halt_monster(uid);
        return;
    }
    break_off(world, uid);
    halt(world, uid);
    let still = &mut world.state_mut::<Ailments>().still;
    still.insert(uid, until);
}

/// `uid` goes and acts at `pace` of its usual speed, also on the way it is on, and who
/// sees it is told (0x30D0, 0x3200) [F OpenVSRO, e404152d5].
fn set_pace(world: &mut World, uid: u32, pace: f32) {
    let observers = world.observers(uid);
    if let Some(monster) = world.monster_mut(uid) {
        if let Some(walk) = &mut monster.walk {
            walk.from = in_world(monster.position);
            walk.speed *= pace / monster.pace;
            walk.steps = 0;
        }
        monster.pace = pace;
        let (walk_speed, run_speed) = monster.speeds();
        let speeds = EntitySpeedUpdate {
            unique_id: uid,
            walk_speed,
            run_speed,
        };
        world.broadcast(&observers, Packet::EntitySpeedUpdate(speeds));
    } else {
        update_speeds(world, uid);
    }
    let acts = EntityHwanSpeedUpdate {
        unique_id: uid,
        hwan_speed: 100.0 / pace,
    };
    world.broadcast(&observers, Packet::EntityHwanSpeedUpdate(acts));
}

/// A shock on `uid` came or went: a character is told its values.
fn shocked(world: &mut World, uid: u32) {
    if world.player(uid).is_some() {
        values::tell(world, uid);
    }
}

fn running(world: &World, uid: u32) -> impl Iterator<Item = &Running> {
    let suffers = world.state::<Ailments>().of.get(&uid);
    suffers.into_iter().flat_map(|s| &s.running)
}

/// Whether `uid` is frozen: it does nothing then. While it thaws it only stands
/// [F OpenVSRO, e404152d5].
pub(super) fn frozen(world: &World, uid: u32) -> bool {
    running(world, uid).any(|r| matches!(r.kind.effect, Effect::Freezes))
}

/// Whether the character `uid` stands still, frozen or thawing.
pub(super) fn still(world: &World, uid: u32) -> bool {
    world.state::<Ailments>().still.contains_key(&uid)
}

fn slowed(world: &World, uid: u32) -> bool {
    running(world, uid).any(|r| matches!(r.kind.effect, Effect::Slows))
}

/// How many steps the character `uid` needs for what takes `ms`.
pub(super) fn steps_of(world: &World, uid: u32, ms: u32) -> u64 {
    let pace = if slowed(world, uid) { SLOWED } else { 1.0 };
    steps((ms as f32 / pace) as u32)
}

/// What the states of the character `uid` take off its values [F OpenVSRO, e404152d5].
fn weakened(world: &World, uid: u32) -> Boosts {
    let loses = |r: &Running| match r.kind.effect {
        Effect::Slows => Boosts::losing(Value::Speed, ((1.0 - SLOWED) * 100.0) as u32),
        Effect::Shocks => Boosts::losing(Value::Parry, r.argument),
        Effect::Takes(_) | Effect::Freezes => Boosts::default(),
    };
    running(world, uid).map(loses).sum()
}

/// The part of its parry that monster `uid` has: under a shock, less the
/// shock's third argument, in percent [F OpenVSRO, e404152d5].
pub(super) fn parry_left(world: &World, uid: u32) -> f32 {
    let shock = running(world, uid).find(|r| matches!(r.kind.effect, Effect::Shocks));
    shock.map_or(1.0, |r| 1.0 - r.argument.min(100) as f32 / 100.0)
}

/// The mask of the states of `uid`, for who is told it now, and whether it is another
/// than the last time.
pub(super) fn news(world: &mut World, uid: u32) -> (u32, bool) {
    let Some(sufferer) = world.state_mut::<Ailments>().of.get_mut(&uid) else {
        return (0, false);
    };
    let running = sufferer.running.iter();
    let mask = running.fold(0, |mask, r| mask | r.kind.ailment.bit());
    let before = std::mem::replace(&mut sufferer.told, mask);
    (mask, before != mask)
}

/// The character `uid` is told its states, how long they last and how strong they are
/// (0x30D2) [F OpenVSRO, e404152d5].
fn tell_board(world: &mut World, uid: u32) {
    let Some(session) = world.session_of(uid) else {
        return;
    };
    let now = world.steps();
    let tenths = |steps: u64| steps * 10 / STEPS_PER_SECOND;
    let slots = running(world, uid).map(|r| StateSlot {
        index: r.kind.ailment.bit().trailing_zeros() as u8,
        lasts: r.strength * r.kind.point_ms / 100,
        elapsed: tenths(steps(r.strength * r.kind.point_ms) - (r.ends - now)) as u16,
        strength: r.strength as u16,
    });
    let board = StateBoard {
        slots: slots.collect(),
    };
    world.send(session, Packet::StateBoard(board));
}

/// The states of all end or take HP. Those of a character end when it dies, and its client
/// has an empty board from the death then; a dead monster is told of no more.
fn step(world: &mut World) {
    let now = world.steps();
    let ailments = world.state_mut::<Ailments>();
    ailments.still.retain(|_, until| *until > now);
    for uid in ailments.of.keys().copied().collect::<Vec<_>>() {
        let monster = world.monster(uid).map(|m| m.hp > 0);
        if monster == Some(false) || (monster.is_none() && world.player(uid).is_none()) {
            world.state_mut::<Ailments>().of.remove(&uid);
            continue;
        }
        let lives = monster.is_some() || lives(world, uid);
        let of = &mut world.state_mut::<Ailments>().of;
        let running = &mut of.get_mut(&uid).expect("it suffers").running;
        let ends = |r: &mut Running| r.ends <= now || !lives;
        let ended: Vec<_> = running.extract_if(.., ends).collect();
        let over = running.is_empty();
        let mut taking = Vec::new();
        for r in running.iter_mut().filter(|r| r.takes_at <= now) {
            r.takes_at = now + TICK;
            taking.push(*r);
        }
        for r in &ended {
            match r.kind.effect {
                Effect::Slows => set_pace(world, uid, 1.0),
                Effect::Shocks => shocked(world, uid),
                Effect::Takes(_) | Effect::Freezes => {}
            }
        }
        if !ended.is_empty() {
            tell_hp(world, uid, 0);
            if lives {
                tell_board(world, uid);
            }
        }
        if over {
            world.state_mut::<Ailments>().of.remove(&uid);
        }
        for state in taking {
            take(world, uid, &state);
        }
    }
}

/// `uid`, if it still lives, loses what `state` takes, which counts for the character that
/// brought it as a hit does, and is told to it and to a character that loses it (0x3058).
/// While that one is dead or gone, only the kill counts for it [F OpenVSRO, e404152d5].
fn take(world: &mut World, uid: u32, state: &Running) {
    let Effect::Takes(takes) = state.kind.effect else {
        return;
    };
    let on_character = world.player(uid).is_some();
    let absorption = match world.monster(uid) {
        Some(monster) => monster.data.mag_absorption,
        None => values::now(world, uid).mag_absorption,
    };
    let hp = target::own_hp(world, uid);
    if *hp == 0 {
        return;
    }
    let damage = takes(state.argument, absorption, *hp);
    if damage == 0 {
        return;
    }
    *hp = hp.saturating_sub(damage);
    let lives = *hp > 0;
    let counts = !lives || world.player(state.by).is_some_and(|p| !p.dead);
    let number = AilmentDamage {
        unique_id: uid,
        damage,
    };
    let told = [counts.then_some(state.by), on_character.then_some(uid)];
    let told = told.into_iter().flatten();
    let told: Vec<_> = told.filter_map(|uid| world.session_of(uid)).collect();
    world.broadcast(&told, Packet::AilmentDamage(number));
    if on_character {
        blow::bled(world, uid, true, BARS_SOURCE_AILMENT);
    } else if counts {
        lost(world, state.by, uid, damage, BARS_SOURCE_AILMENT);
    } else {
        tell_hp(world, uid, BARS_SOURCE_AILMENT);
    }
}

#[cfg(test)]
mod tests {
    use super::burn;

    /// The fires of SKILL_CH_FIRE_GIGONGTA_A_01 and _A_07, whose levels are 1 and
    /// 13, on monster 1956 with MAR 20, and the second one on 1943 with MAR 10
    /// [V capture, peer vSRO].
    #[test]
    fn a_fire_takes_what_the_capture_shows() {
        let taken = [burn(1, 20.0), burn(13, 20.0), burn(13, 10.0)];
        assert_eq!(taken, [6, 24, 26]);
    }
}
