//! The states a hit brings onto a monster ([`Ailment`]). Each landed hit draws
//! for each state in the imbue's row, then for each in the attack's own;
//! [`KINDS`] says what a state does. The monster keeps off its share of the
//! strength. A state runs until its strength is used up, and only a stronger one
//! of its kind takes its place [F OpenVSRO, e404152d5].

use std::collections::BTreeMap;

use packets::agent::ingame::{
    Ailment, AilmentDamage, EntityHwanSpeedUpdate, EntitySpeedUpdate, BARS_SOURCE_AILMENT,
};
use packets::Packet;
use sro_textdata::nest::RefObjChar;

use super::attack::{lost, tell_hp};
use super::damage::comes_up;
use crate::monster::Monster;
use crate::registrar::Registrar;
use crate::tick::{steps, Stage, STEPS_PER_SECOND};
use crate::walk::in_world;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Ailments>();
    r.timer(Stage::Combat, step);
    r.on_leave(|world, uid| {
        let counters = &mut world.state_mut::<Ailments>().counters;
        counters.retain(|(by, _), _| *by != uid);
    });
}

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
    effect: Effect,
}

/// What a state does to a monster.
enum Effect {
    /// It takes this much HP off it every [`TICK`], by its third argument.
    Takes(fn(u32, &Monster) -> u32),
    /// The monster stands still, also while it thaws ([`THAW`]).
    Freezes,
    /// The monster goes half as fast, and what it does lasts twice as long.
    Slows,
    /// The monster has less of its parry ([`parry_left`]).
    Shocks,
}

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
        effect: Effect::Freezes,
    },
    Kind {
        key: "fb",
        ailment: Ailment::Frostbite,
        resist: |monster| monster.frostbite,
        point_ms: 250,
        effect: Effect::Slows,
    },
    Kind {
        key: "es",
        ailment: Ailment::ElectricShock,
        resist: |monster| monster.shock,
        point_ms: 500,
        effect: Effect::Shocks,
    },
    Kind {
        key: "bu",
        ailment: Ailment::Burn,
        resist: |monster| monster.burn,
        point_ms: 750,
        effect: Effect::Takes(|level, monster| burn(level, monster.data.mag_absorption)),
    },
    Kind {
        key: "ps",
        ailment: Ailment::Poison,
        resist: |monster| monster.poison,
        point_ms: 1000,
        effect: Effect::Takes(|damage, monster| damage.min(monster.hp - 1)),
    },
];

/// How often a state takes HP: every 2.07 to 2.13 s [V capture, peer vSRO], as
/// the original lets more than 2 s pass [F OpenVSRO, e404152d5].
const TICK: u64 = 21 * STEPS_PER_SECOND / 10;

/// How long a monster still stands when it is frozen no more: 1.5 s
/// [F OpenVSRO, e404152d5].
const THAW: u64 = 3 * STEPS_PER_SECOND / 2;

/// What a fire of `level` takes: the original's table of 140 levels, which this
/// formula gives exactly, less the monster's MAR [F OpenVSRO, e404152d5].
fn burn(level: u32, absorption: f32) -> u32 {
    let level = f64::from(level);
    let growth = 1.02f64.powf(level - 1.0);
    let heat = ((level + 7.0) * (level + 100.0) / 100.0 * growth).round();
    (heat / (1.0 + f64::from(absorption) / 100.0)) as u32
}

#[derive(Default)]
struct Ailments {
    /// The monsters that suffer, by their uid.
    of: BTreeMap<u32, Sufferer>,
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

/// `struck` hits of the character `by` landed on monster `uid`, with the states
/// of `skill`.
pub(super) fn bring(world: &mut World, by: u32, uid: u32, skill: u32, struck: u32) {
    let Some(monster) = world.monster(uid).filter(|m| m.hp > 0) else {
        return;
    };
    let resists = monster.data.resists;
    let row = world.refdata().skill(skill);
    let arguments = |kind: &'static Kind| {
        let arguments = row?.param(kind.key)?;
        let at = |n: usize| arguments.get(n).copied().unwrap_or(0);
        let comes_through = 100 - (kind.resist)(&resists).min(100);
        let strength = at(0) as u32 * comes_through / 100;
        Some((kind, strength, at(1) as i32, at(2) as u32))
    };
    let states: Vec<_> = KINDS.iter().filter_map(arguments).collect();
    let now = world.steps();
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
        match kind.effect {
            Effect::Takes(_) | Effect::Shocks => {}
            Effect::Freezes => {
                world.halt_monster(uid);
                let monster = world.monster_mut(uid).expect("it was hit");
                monster.still_until = ends + THAW;
            }
            Effect::Slows => set_pace(world, uid, 0.5),
        }
    }
}

/// Monster `uid` goes and acts at `pace` of its usual speed, also on the way it
/// is on, and who sees it is told (0x30D0, 0x3200) [F OpenVSRO, e404152d5].
fn set_pace(world: &mut World, uid: u32, pace: f32) {
    let monster = world.monster_mut(uid).expect("it suffers");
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
    let acts = EntityHwanSpeedUpdate {
        unique_id: uid,
        hwan_speed: 100.0 / pace,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::EntitySpeedUpdate(speeds));
    world.broadcast(&observers, Packet::EntityHwanSpeedUpdate(acts));
}

/// The part of its parry that monster `uid` has: under a shock, less the
/// shock's third argument, in percent [F OpenVSRO, e404152d5].
pub(super) fn parry_left(world: &World, uid: u32) -> f32 {
    let suffers = world.state::<Ailments>().of.get(&uid);
    let mut running = suffers.into_iter().flat_map(|s| &s.running);
    let shock = running.find(|r| matches!(r.kind.effect, Effect::Shocks));
    shock.map_or(1.0, |r| 1.0 - r.argument.min(100) as f32 / 100.0)
}

/// The mask of the states of monster `uid`, for who is told it now, and whether
/// it is another than the last time.
pub(super) fn news(world: &mut World, uid: u32) -> (u32, bool) {
    let Some(sufferer) = world.state_mut::<Ailments>().of.get_mut(&uid) else {
        return (0, false);
    };
    let running = sufferer.running.iter();
    let mask = running.fold(0, |mask, r| mask | r.kind.ailment.bit());
    let before = std::mem::replace(&mut sufferer.told, mask);
    (mask, before != mask)
}

/// The states of every monster end or take HP.
fn step(world: &mut World) {
    let suffering = world.state::<Ailments>().of.keys().copied();
    for uid in suffering.collect::<Vec<_>>() {
        if world.monster(uid).is_none_or(|m| m.hp == 0) {
            world.state_mut::<Ailments>().of.remove(&uid);
            continue;
        }
        let now = world.steps();
        let of = &mut world.state_mut::<Ailments>().of;
        let running = &mut of.get_mut(&uid).expect("it suffers").running;
        let ended: Vec<_> = running.extract_if(.., |r| r.ends <= now).collect();
        let over = running.is_empty();
        let mut taking = Vec::new();
        for r in running.iter_mut().filter(|r| r.takes_at <= now) {
            r.takes_at = now + TICK;
            taking.push(*r);
        }
        if ended.iter().any(|r| matches!(r.kind.effect, Effect::Slows)) {
            set_pace(world, uid, 1.0);
        }
        if !ended.is_empty() {
            tell_hp(world, uid, 0);
        }
        if over {
            world.state_mut::<Ailments>().of.remove(&uid);
        }
        for state in taking {
            take(world, uid, &state);
        }
    }
}

/// Monster `uid`, if it still lives, loses what `state` takes, which counts for
/// the character that brought it as a hit does, and is told to it (0x3058).
/// While that one is dead or gone, only the kill counts for it [F OpenVSRO,
/// e404152d5].
fn take(world: &mut World, uid: u32, state: &Running) {
    let Effect::Takes(takes) = state.kind.effect else {
        return;
    };
    let Some(monster) = world.monster_mut(uid).filter(|m| m.hp > 0) else {
        return;
    };
    let damage = takes(state.argument, monster);
    if damage == 0 {
        return;
    }
    monster.hp = monster.hp.saturating_sub(damage);
    let lives = monster.hp > 0;
    if lives && world.player(state.by).is_none_or(|p| p.dead) {
        return tell_hp(world, uid, BARS_SOURCE_AILMENT);
    }
    if let Some(session) = world.session_of(state.by) {
        let number = AilmentDamage {
            unique_id: uid,
            damage,
        };
        world.send(session, Packet::AilmentDamage(number));
    }
    lost(world, state.by, uid, damage, BARS_SOURCE_AILMENT);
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
