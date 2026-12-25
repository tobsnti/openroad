//! The states a hit brings onto a monster ([`Ailment`]). Each landed hit under an
//! imbue draws for each state of the imbue's row; [`KINDS`] says what a state
//! does. One runs until its strength is used up, and only a stronger one of its
//! kind takes its place [F OpenVSRO, e404152d5].

use std::collections::BTreeMap;

use packets::agent::ingame::{Ailment, AilmentDamage, BARS_SOURCE_AILMENT};
use packets::Packet;

use super::attack::{lost, tell_hp};
use super::damage::comes_up;
use crate::monster::Monster;
use crate::registrar::Registrar;
use crate::tick::{steps, Stage, STEPS_PER_SECOND};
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
    /// How long it lasts for each point of its strength, in ms.
    point_ms: u32,
    /// The HP it takes off a monster every [`TICK`], by its third argument.
    takes: fn(u32, &Monster) -> u32,
}

/// The two strengths of the captured fires, 30 and 54, make 22.5 and 40.5 s
/// here, but they burned 14.3 and 25.5 s: what weakened them is not known [U].
/// A poison takes its argument, but never the last HP; none was captured.
static KINDS: [Kind; 2] = [
    Kind {
        key: "bu",
        ailment: Ailment::Burn,
        point_ms: 750,
        takes: |level, monster| burn(level, monster.data.mag_absorption),
    },
    Kind {
        key: "ps",
        ailment: Ailment::Poison,
        point_ms: 1000,
        takes: |damage, monster| damage.min(monster.hp - 1),
    },
];

/// How often a state takes HP: every 2.07 to 2.13 s [V capture, peer vSRO], as
/// the original lets more than 2 s pass [F OpenVSRO, e404152d5].
const TICK: u64 = 21 * STEPS_PER_SECOND / 10;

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
    if world.monster(uid).is_none_or(|m| m.hp == 0) {
        return;
    }
    let row = world.refdata().skill(skill);
    let arguments = |kind: &'static Kind| {
        let arguments = row?.param(kind.key)?;
        let at = |n: usize| arguments.get(n).copied().unwrap_or(0);
        Some((kind, at(0) as u32, at(1) as i32, at(2) as u32))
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
        if !up {
            continue;
        }
        let running = &mut ailments.of.entry(uid).or_default().running;
        let same = |r: &Running| r.kind.key == kind.key;
        if running.iter().any(|r| same(r) && r.strength >= strength) {
            continue;
        }
        running.retain(|r| !same(r));
        running.push(Running {
            kind,
            strength,
            argument,
            by,
            ends: now + steps(strength * kind.point_ms),
            takes_at: now + 1,
        });
    }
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
        let before = running.len();
        running.retain(|r| now < r.ends);
        let (ended, over) = (running.len() < before, running.is_empty());
        let mut taking = Vec::new();
        for r in running.iter_mut().filter(|r| r.takes_at <= now) {
            r.takes_at = now + TICK;
            taking.push(*r);
        }
        if ended {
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
    let Some(monster) = world.monster_mut(uid).filter(|m| m.hp > 0) else {
        return;
    };
    let damage = (state.kind.takes)(state.argument, monster);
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
