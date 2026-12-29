//! The trials of quests: the NPC sends the character into a copy of a world, where it
//! fights against a strong monster and those that come to help that one.
//!
//! Idea: the clock of a trial starts when the character is there, and once a second it
//! says what happens next. When the strong one is dead or the time is up, the goal is
//! reached and the copy closes, which brings everybody back ([`crate::features::travel`]).
//!
//! In the original who dies in the second half passes all the same
//! [F OpenVSRO, e404152d5]. The NPCs say that the test is over for who dies, and here it
//! is.

use std::collections::BTreeMap;
use std::f32::consts::TAU;

use packets::agent::quest::QuestNotice;

use super::talk::{matter_with, Matter};
use super::{journal, news, quest};
use crate::features::travel::api as travel;
use crate::layer::Layer;
use crate::nest::Tactics;
use crate::outfit::worn_suit;
use crate::quests::{Foe, Quest, Trial};
use crate::registrar::Registrar;
use crate::tick::{self, Stage, STEPS_PER_SECOND};
use crate::world::World;
use crate::{sight, talk};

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

/// How far a foe sees, which goes for the character from where it comes up.
const SIGHT: f32 = 250.0;

/// The trials that go on, by their copies.
#[derive(Default)]
struct Trials(BTreeMap<Layer, Run>);

struct Run {
    quest: u32,
    /// How many seconds it has been going on, once the character is there.
    clock: Option<u32>,
    foe: Option<u32>,
    /// The second it ends, once the character is dead.
    ends: Option<u32>,
}

/// The world of `trial`, if the user's data has it.
pub(super) fn place(world: &World, trial: &Trial) -> Option<u16> {
    let mut worlds = world.refdata().worlds.iter();
    let of = worlds.find(|(_, of)| of.name == trial.world && of.start.is_some());
    of.map(|(id, _)| *id)
}

/// The character `uid` goes into the trial of the quest `id`, each time into another copy.
/// It cannot go there from another copy, nor to some in a job suit.
pub(super) fn enter(world: &mut World, uid: u32, id: u32) {
    let trial = match matter_with(world, uid, id) {
        Some((quest, Matter::Running)) => quest.trial().map(|(_, trial)| trial.clone()),
        _ => None,
    };
    talk::dismiss(world, uid);
    let (Some(trial), Some(player)) = (trial, world.player(uid)) else {
        return;
    };
    let suit = worn_suit(world.refdata(), &player.character);
    if let Some(text) = trial.suit.clone().filter(|_| suit.is_some()) {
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

/// The client of the character `uid` has loaded where it is. If that is a trial, it starts.
fn entered(world: &mut World, uid: u32) {
    let layer = world.player(uid).map(|p| p.character.position.layer);
    let trials = &mut world.state_mut::<Trials>().0;
    if let Some(run) = layer.and_then(|layer| trials.get_mut(&layer)) {
        run.clock.get_or_insert(0);
    }
}

/// The strong monster of a trial is dead before the character.
fn killed(world: &mut World, _: u32, monster: u32) {
    let trials = &world.state::<Trials>().0;
    let mut won = trials
        .iter()
        .filter(|(_, run)| run.foe == Some(monster) && run.ends.is_none());
    if let Some(layer) = won.next().map(|(layer, _)| *layer) {
        pass(world, layer);
    }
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
    let trial = quest(world, id).and_then(Quest::trial);
    let trial = trial.expect("they went there for it").1.clone();
    let dead = |uid: &u32| world.player(*uid).is_some_and(|player| player.dead);
    if there.iter().all(dead) {
        tell(world, &there, &trial.lost);
        return note(world, layer, |run| run.ends = Some(now + FAREWELL));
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
        pass(world, layer);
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
    for session in there.iter().filter_map(|uid| world.session_of(*uid)).collect::<Vec<_>>() {
        world.send(session, QuestNotice { text: text.to_owned() }.into());
    }
}

/// The clients of the characters `there` are told how many `seconds` they have left for
/// the quest `id`.
fn time_left(world: &mut World, there: &[u32], id: u32, seconds: u32) {
    for uid in there {
        let told = quest(world, id).map(|quest| news::clock(quest, seconds / 60));
        if let Some((session, told)) = world.session_of(*uid).zip(told) {
            world.send(session, told);
        }
    }
}

/// `foe` comes up in the copy `layer` and goes for whoever is there.
fn come_up(world: &mut World, layer: Layer, foe: &Foe) -> u32 {
    let chance = world.chance();
    let (angle, share) = (chance.f32() * TAU, chance.f32());
    let [least, most] = foe.away;
    let away = least + (most - least) * share;
    let place = foe.place.in_layer(layer);
    let (Ok(up) | Err(up)) = world.refdata().ground.beside(place, angle, away);
    let uid = world.place_monster(foe.model, up).expect("a foe has a row");
    let monster = world.monster_mut(uid).expect("it was just placed");
    monster.tactics = Tactics {
        chase: f32::INFINITY,
        sight: SIGHT,
        aggressive: true,
        ..Tactics::default()
    };
    sight::monster_returned(world, uid);
    world.appeared(uid);
    uid
}

/// Everybody who is in the copy `layer` for its trial has passed it, and it closes.
fn pass(world: &mut World, layer: Layer) {
    let Some(run) = world.state_mut::<Trials>().0.remove(&layer) else {
        return;
    };
    for uid in there(world, layer, run.quest) {
        journal::advance(world, uid, run.quest, |quest, deeds| {
            deeds.extend(quest.trial().map(|(goal, _)| (goal, 1)));
        });
    }
    travel::close(world, layer);
}
