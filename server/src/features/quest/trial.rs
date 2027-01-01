//! The trials of quests: the NPC sends the character into a copy of a world, where it
//! fights against a strong monster and those that come to help that one.
//!
//! Idea: the clock of a trial starts when the character is there, and once a second it
//! says what happens next. When the strong one is dead or the time is up, the goal is
//! reached and the copy closes, which brings everybody back ([`crate::features::travel`]).
//! If the strong one is a ghost, a scene comes first, and only who is in Berserk can win.
//!
//! In the original who dies in the second half passes all the same
//! [F OpenVSRO, e404152d5]. The NPCs say that the test is over for who dies, and here it
//! is.

use std::collections::BTreeMap;

use packets::agent::ingame::BODY_STATE_BERSERK;
use packets::agent::quest::QuestNotice;

use super::foe::come_up;
use super::gather::hand_in;
use super::talk::{matter_with, Matter};
use super::visit::hand_over;
use super::{journal, quest};
use crate::features::combat::api::play_scene;
use crate::features::travel::api as travel;
use crate::layer::Layer;
use crate::outfit::worn_suit;
use crate::quests::{Quest, Trial};
use crate::registrar::Registrar;
use crate::talk;
use crate::tick::{self, Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Trials>();
    r.on_enter(entered);
    r.on_kill(killed);
    r.on_close(|world, layer| {
        world.state_mut::<Trials>().0.remove(&layer);
    });
    r.timer(Stage::Timers, tick);
}

/// How many milliseconds a copy is there after everybody left it.
const EMPTY: u32 = 60_000;

/// How many seconds after its death a character is brought back.
const FAREWELL: u32 = 15;

/// How many seconds after the death of a ghost everybody is brought back
/// [F OpenVSRO, e404152d5].
const FADES: u32 = 10;

/// The trials that go on, by their copies.
#[derive(Default)]
struct Trials(BTreeMap<Layer, Run>);

struct Run {
    quest: u32,
    /// How many seconds it has been going on, once the character is there.
    clock: Option<u32>,
    foe: Option<u32>,
    /// The second it closes, once the fight is over.
    ends: Option<u32>,
}

/// The trial of the quest `id`, which somebody went into.
fn of(world: &World, id: u32) -> Trial {
    let trial = quest(world, id).and_then(Quest::trial);
    trial.expect("they went there for it").1.clone()
}

/// For how many milliseconds a monster stands still in a snare that the character `uid` laid with
/// `skill`, if an NPC handed that over for a trial which the character has not passed yet.
pub(super) fn stands(world: &World, uid: u32, skill: u32) -> Option<u32> {
    let refdata = world.refdata();
    journal::open(world, uid).find_map(|(_, goal)| {
        let trial = goal.trial()?;
        let mut items = trial.supply.things.iter();
        let lays = items.any(|(item, _)| refdata.skill_of_item(*item) == Some(skill));
        (lays && trial.stands > 0).then_some(trial.stands)
    })
}

/// The world of `trial`, if the user's data has it.
pub(super) fn place(world: &World, trial: &Trial) -> Option<u16> {
    let mut worlds = world.refdata().worlds.iter();
    let of = worlds.find(|(_, of)| of.name == trial.world && of.start.is_some());
    of.map(|(id, _)| *id)
}

/// The character `uid` goes into the trial of the quest `id`, each time into another copy.
/// It cannot go there from another copy, nor to some in a job suit or with a transport
/// [F OpenVSRO, e404152d5].
pub(super) fn enter(world: &mut World, uid: u32, id: u32) {
    let trial = match matter_with(world, uid, id) {
        Some((quest, Matter::Running(_))) => quest.trial().map(|(_, trial)| trial.clone()),
        _ => None,
    };
    talk::dismiss(world, uid);
    let (Some(trial), Some(player)) = (trial, world.player(uid)) else {
        return;
    };
    let suit = worn_suit(world.refdata(), &player.character).and(trial.suit.clone());
    let cargo = world.cargo(uid).and(trial.cargo.clone());
    if let Some(text) = suit.or(cargo) {
        return world.send(player.session, QuestNotice { text }.into());
    }
    if player.character.position.layer != Layer::SHARED {
        return;
    }
    let copy = place(world, &trial).and_then(|of| travel::open(world, of, trial.open, EMPTY));
    let Some(layer) = copy else {
        return;
    };
    let run = Run {
        quest: id,
        clock: None,
        foe: None,
        ends: None,
    };
    world.state_mut::<Trials>().0.insert(layer, run);
    let there = travel::way_in(world, layer).expect("its world says it");
    travel::start_teleport(world, uid, there);
}

/// The client of the character `uid` has loaded where it is. If that is a trial, it starts,
/// maybe with a scene.
fn entered(world: &mut World, uid: u32) {
    let layer = world.player(uid).map(|p| p.character.position.layer);
    let trials = &mut world.state_mut::<Trials>().0;
    let run = layer.and_then(|layer| trials.get_mut(&layer));
    let Some(run) = run.filter(|run| run.clock.is_none()) else {
        return;
    };
    run.clock = Some(0);
    let id = run.quest;
    let trial = of(world, id);
    if let Some(scene) = &trial.scene {
        play_scene(world, uid, scene, trial.waits);
    }
}

/// The character `killer` killed the strong monster of a trial before it died itself. If that
/// was a ghost, the trial is only passed in Berserk [F OpenVSRO, e404152d5].
fn killed(world: &mut World, killer: u32, monster: u32) {
    let trials = &world.state::<Trials>().0;
    let mut won = trials
        .iter()
        .filter(|(_, run)| run.foe == Some(monster) && run.ends.is_none());
    let Some((layer, run)) = won.next() else {
        return;
    };
    let (layer, id, now) = (*layer, run.quest, run.clock.unwrap_or_default());
    let calm = of(world, id).calm;
    let lingers = if calm.is_some() { FADES } else { 0 };
    match calm.filter(|_| world.body_state(killer) != BODY_STATE_BERSERK) {
        Some(calm) => tell(world, &[killer], &calm),
        None => pass(world, layer, id),
    }
    over(world, layer, id, now + lingers);
}

/// Once a second, each trial goes on.
fn tick(world: &mut World) {
    if !tick::fires(world.steps(), STEPS_PER_SECOND) {
        return;
    }
    let trials = &mut world.state_mut::<Trials>().0;
    let mut now = Vec::new();
    for (layer, run) in trials {
        if let Some(clock) = &mut run.clock {
            *clock += 1;
            now.push((*layer, *clock));
        }
    }
    for (layer, now) in now {
        go_on(world, layer, now);
    }
}

/// What the second `now` brings in the trial of the copy `layer`.
fn go_on(world: &mut World, layer: Layer, now: u32) {
    let run = &world.state::<Trials>().0[&layer];
    let (id, ends) = (run.quest, run.ends);
    let there = there(world, layer, id);
    if there.is_empty() || ends.is_some_and(|ends| now >= ends) {
        return travel::close(world, layer);
    }
    if ends.is_some() {
        return;
    }
    let trial = of(world, id);
    let dead = |uid: &u32| world.player(*uid).is_some_and(|player| player.dead);
    if let Some(lost) = trial.lost.filter(|_| there.iter().all(dead)) {
        tell(world, &there, &lost);
        return over(world, layer, id, now + FAREWELL);
    }
    let half = trial.waits + trial.lasts / 2;
    if now == trial.waits {
        let foe = come_up(world, layer, &trial.foe);
        note(world, layer, |run| run.foe = Some(foe));
        time_left(world, &there, id, trial.lasts);
    }
    if let Some((helper, every)) = &trial.helper {
        let since = now.checked_sub(trial.waits).filter(|_| now < half);
        if since.is_some_and(|since| since.checked_rem(*every).unwrap_or(since) == 0) {
            come_up(world, layer, helper);
        }
    }
    if now == half {
        tell(world, &there, &trial.half);
        time_left(world, &there, id, trial.lasts / 2);
    }
    if now == trial.waits + trial.lasts {
        if trial.calm.is_none() {
            pass(world, layer, id);
        }
        over(world, layer, id, now);
    }
}

fn note(world: &mut World, layer: Layer, change: impl Fn(&mut Run)) {
    world.state_mut::<Trials>().0.get_mut(&layer).map(change);
}

/// The characters in the copy `layer` that took the quest `id`.
fn there(world: &World, layer: Layer, id: u32) -> Vec<u32> {
    let mut there = world.characters_in(layer);
    there.retain(|uid| journal::state(world, *uid, id).is_some());
    there
}

/// The clients of the characters `there` show `text`.
fn tell(world: &mut World, there: &[u32], text: &str) {
    for uid in there {
        if let Some(session) = world.session_of(*uid) {
            let text = text.to_owned();
            world.send(session, QuestNotice { text }.into());
        }
    }
}

/// The clients of the characters `there` are told how many `seconds` they have left for
/// the quest `id`.
fn time_left(world: &mut World, there: &[u32], id: u32, seconds: u32) {
    for uid in there {
        journal::time_left(world, *uid, id, Some(seconds / 60));
    }
}

/// Everybody who is in the copy `layer` for the quest `id` has passed its trial.
fn pass(world: &mut World, layer: Layer, id: u32) {
    let trial = of(world, id);
    let takes: Vec<u32> = trial.supply.things.iter().map(|(item, _)| *item).collect();
    for uid in there(world, layer, id) {
        if !trial.gives.is_empty() {
            hand_in(world, uid, &takes);
            hand_over(world, uid, &trial.gives);
        }
        journal::advance(world, uid, id, |quest, deeds| {
            deeds.extend(quest.trial().map(|(goal, _)| (goal, 1)));
        });
    }
}

/// The fight in the copy `layer` for the quest `id` is over, and it closes in the second
/// `ends`.
fn over(world: &mut World, layer: Layer, id: u32, ends: u32) {
    note(world, layer, |run| run.ends = Some(ends));
    for uid in there(world, layer, id) {
        journal::time_left(world, uid, id, None);
    }
}
