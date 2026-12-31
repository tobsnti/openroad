//! Whom a character struck in the last twenty seconds though it was no foe. As long as there is
//! anyone it is an assaulter: whoever kills it is no murderer, and those it struck may strike
//! back like foes [F OpenVSRO, e404152d5].

use std::collections::BTreeMap;

use packets::agent::murder::Mark;

use super::marked;
use crate::registrar::Registrar;
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Quarrels>();
    r.on_strike(struck);
    r.on_regain(|world, uid, _| forget(world, uid));
    r.on_leave(forget);
    r.timer(Stage::Timers, tend);
}

const LASTS: u64 = 20 * STEPS_PER_SECOND;

/// By the unique id of who struck, the step each quarrel ends, by the unique id of the other.
#[derive(Default)]
struct Quarrels(BTreeMap<u32, BTreeMap<u32, u64>>);

/// Whether the character `uid` has any.
pub(super) fn has(world: &World, uid: u32) -> bool {
    world.state::<Quarrels>().0.contains_key(&uid)
}

/// Whether the character `uid` has one with the character `other`.
pub(super) fn with(world: &World, uid: u32, other: u32) -> bool {
    let own = world.state::<Quarrels>().0.get(&uid);
    own.is_some_and(|own| own.contains_key(&other))
}

/// The character `by` struck the character `uid`: who is neither a foe nor a murderer has not
/// earned it. An assaulter has a quarrel with everybody that strikes it.
fn struck(world: &mut World, by: u32, uid: u32, _: u32) {
    let mark = world.guilt(uid).mark;
    if mark == Mark::Assaulter {
        begin(world, uid, by);
    }
    if mark != Mark::Murderer && !world.foes(by, uid) {
        begin(world, by, uid);
    }
}

fn begin(world: &mut World, uid: u32, other: u32) {
    let ends = world.steps() + LASTS;
    marked(world, uid, |world| {
        let quarrels = &mut world.state_mut::<Quarrels>().0;
        quarrels.entry(uid).or_default().insert(other, ends);
    });
}

/// The character `uid` stood up from its death or is about to leave: nobody has a quarrel with
/// it any more, nor it with anybody.
fn forget(world: &mut World, uid: u32) {
    let quarrels = world.state::<Quarrels>().0.iter();
    let others = quarrels.filter(|(_, own)| own.contains_key(&uid));
    let others: Vec<u32> = others.map(|(other, _)| *other).collect();
    for other in others.into_iter().chain([uid]) {
        end(world, other, |with, _| other == uid || with == uid);
    }
}

/// Ends the quarrels of the character `uid` that `over` names by the other's unique id and the
/// step they end.
fn end(world: &mut World, uid: u32, over: impl Fn(u32, u64) -> bool) {
    if !has(world, uid) {
        return;
    }
    marked(world, uid, |world| {
        let quarrels = &mut world.state_mut::<Quarrels>().0;
        if let Some(own) = quarrels.get_mut(&uid) {
            own.retain(|with, ends| !over(*with, *ends));
            if own.is_empty() {
                quarrels.remove(&uid);
            }
        }
    });
}

/// Each second: the quarrels that are over end, and those between two of one party.
fn tend(world: &mut World) {
    let now = world.steps();
    if !fires(now, STEPS_PER_SECOND) {
        return;
    }
    let all: Vec<u32> = world.state::<Quarrels>().0.keys().copied().collect();
    for uid in all {
        let comrades = world.comrades(uid);
        end(world, uid, |with, ends| {
            ends <= now || comrades.contains(&with)
        });
    }
}
