//! The trials of quests: the NPC sends the character into a copy of a world, where it
//! fights against a strong monster and those that come to help that one.
//!
//! Idea: the clock of a trial starts when the character is there, and once a second it
//! says what happens next. When the strong one is dead or the time is up, the goal is
//! reached and the copy closes, which brings everybody back ([`crate::features::travel`]).
//! If the strong one is a ghost, a scene comes first, and only who is in Berserk can win.
//! Without a strong one the scene is all there is.
//! Against a party ([`super::party`]) it speaks before the fight and after it, and the party has
//! lost when the time is up. It can have more than one foe, each after the death of the one before.
//! Somebody can go with the character, too ([`escort`]). A trial can lead to the next one, whose
//! quest is only there.
//!
//! In the original who dies in the second half passes all the same
//! [F OpenVSRO, e404152d5]. The NPCs say that the test is over for who dies, and here it
//! is.

mod escort;

use std::collections::BTreeMap;
use std::iter::once;

use packets::agent::ingame::BODY_STATE_BERSERK;
use packets::agent::quest::QuestNotice;

use super::abandon::give_up;
use super::foe::come_up;
use super::gather::hand_in;
use super::talk::{matter_with, Matter};
use super::visit::hand_over;
use super::{journal, party, quest, reward};
use crate::features::combat::api::{hold, play_scene};
use crate::features::travel::api as travel;
use crate::layer::Layer;
use crate::outfit::worn_suit;
use crate::quests::{Quest, Then, Trial};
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
    r.dimension("quest", |world, uid| u8::from(is_held(world, uid)));
}

/// How many milliseconds a copy is there after everybody left it.
pub(super) const EMPTY: u32 = 60_000;

/// How many seconds after its death a character is brought back.
const FAREWELL: u32 = 15;

/// How many seconds after the death of a ghost, or after a party has lost, everybody is brought
/// back [F OpenVSRO, e404152d5].
const FADES: u32 = 10;

/// How many seconds after the death of its foe a party is brought back [F OpenVSRO, e404152d5].
const RESTS: u32 = 60;

/// How many seconds after the foe of a party came up it speaks, and how many each thing that is
/// said before the fight takes [F OpenVSRO, e404152d5].
const SPEAKS: u32 = 2;
const SAID: u32 = 5;

/// How many seconds before the end a party, or who goes through a trial with somebody, is told that
/// the time is running out.
const LATE: [u32; 2] = [600, 300];

/// How many seconds who has to leave a party's trial has left, and what it reads
/// [F OpenVSRO, e404152d5].
const WARNED: u32 = 5;
const HAS_TO_GO: &str = "UIIT_MSG_QUEST_INS_CONDITION";

/// The trials that go on, by their copies.
#[derive(Default)]
struct Trials(BTreeMap<Layer, Run>);

struct Run {
    quest: u32,
    /// How many trials of the quest were before the one that goes on ([`Trial::next`]).
    others: usize,
    /// The second in which the time is up, if a trial before began it in this copy.
    until: Option<u32>,
    /// The second in which everybody goes into the copy of the next trial, if its foe is dead.
    moves: Option<u32>,
    /// How many seconds it has been going on, once the character is there.
    clock: Option<u32>,
    foe: Option<u32>,
    /// The second it closes, once the fight is over.
    ends: Option<u32>,
    /// Whether nobody in it can do anything, for the foe of a party speaks.
    still: bool,
    /// The second in which the way through it was over, if somebody goes with the character.
    arrived: Option<u32>,
    /// Who has to leave it, by its unique id, and in which second.
    leaves: BTreeMap<u32, u32>,
}

/// The trial of the quest `id` that comes after so many others, which somebody went into.
fn of(world: &World, id: u32, others: usize) -> Trial {
    let trial = quest(world, id).and_then(Quest::trial);
    let trial = trial.and_then(|(_, trial)| trial.after(others));
    trial.expect("they went there for it").clone()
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

/// The quest in whose trial the quest `id` begins, if it does ([`Then::Next`]).
pub(super) fn begun_by(world: &World, id: u32) -> Option<u32> {
    let leads = |(_, trial): (u8, &Trial)| trial.then == Then::Next(id);
    let mut quests = world.refdata().quests().iter();
    let before = quests.find(|quest| quest.trial().is_some_and(leads));
    before.map(|quest| quest.id)
}

/// The character `uid` is in the trial of the quest `here`, or in none. It gives up each other one
/// that began in a trial and that it has not passed.
fn give_up_others(world: &mut World, uid: u32, here: Option<u32>) {
    let open = journal::open(world, uid).filter_map(|(quest, goal)| {
        let lost = &goal.trial()?.lost;
        begun_by(world, quest.id)?;
        (Some(quest.id) != here).then(|| (quest.id, lost.clone()))
    });
    for (id, lost) in open.collect::<Vec<_>>() {
        give_up(world, uid, id);
        if let Some(lost) = lost {
            tell(world, &[uid], &lost);
        }
    }
}

/// Whether the user's data has the worlds of `trial` and of those that come after it.
pub(super) fn has_worlds(world: &World, trial: &Trial) -> bool {
    let mut trials = once(trial).chain(&trial.next);
    trials.all(|trial| place(world, trial).is_some())
}

/// The world of `trial`, if the user's data has it.
fn place(world: &World, trial: &Trial) -> Option<u16> {
    let mut worlds = world.refdata().worlds.iter();
    let of = worlds.find(|(_, of)| of.name == trial.world && of.start.is_some());
    of.map(|(id, _)| *id)
}

/// The character `uid` goes into the trial of the quest `id`, each time into another copy, maybe
/// with its party. It cannot go there from another copy, nor to some in a job suit or with a
/// transport [F OpenVSRO, e404152d5].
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
    let party = party::obstacle(world, uid, &trial).map(str::to_owned);
    let cargo = world.cargo(uid).and(trial.cargo.clone());
    if let Some(text) = suit.or(party).or(cargo) {
        return world.send(player.session, QuestNotice { text }.into());
    }
    if player.character.position.layer != Layer::SHARED {
        return;
    }
    if trial.party.is_some() {
        return party::set_out(world, uid, id);
    }
    if let Some(layer) = open(world, id, 0) {
        go_in(world, uid, layer);
    }
}

/// Opens a copy for the trial of the quest `id` that comes after so many `others`, if one is left.
pub(super) fn open(world: &mut World, id: u32, others: usize) -> Option<Layer> {
    let trial = of(world, id, others);
    let of = place(world, &trial)?;
    let layer = travel::open(world, of, trial.open, EMPTY)?;
    let run = Run {
        quest: id,
        others,
        until: None,
        moves: None,
        clock: None,
        foe: None,
        ends: None,
        still: false,
        arrived: None,
        leaves: BTreeMap::new(),
    };
    world.state_mut::<Trials>().0.insert(layer, run);
    Some(layer)
}

/// The character `uid` goes into the copy `layer`, where a trial is.
pub(super) fn go_in(world: &mut World, uid: u32, layer: Layer) {
    let there = travel::way_in(world, layer).expect("its world says it");
    travel::start_teleport(world, uid, there);
}

/// Whether the character `uid` can do nothing now, for the foe of its party speaks.
fn is_held(world: &World, uid: u32) -> bool {
    let layer = world.player(uid).map(|p| p.character.position.layer);
    let run = layer.and_then(|layer| world.state::<Trials>().0.get(&layer));
    run.is_some_and(|run| run.still)
}

/// The client of the character `uid` has loaded where it is. If that is a trial, it starts,
/// maybe with a scene.
fn entered(world: &mut World, uid: u32) {
    let layer = world.player(uid).map(|p| p.character.position.layer);
    let here = layer.and_then(|layer| world.state::<Trials>().0.get(&layer));
    give_up_others(world, uid, here.map(|run| run.quest));
    let trials = &mut world.state_mut::<Trials>().0;
    let run = layer.and_then(|layer| trials.get_mut(&layer));
    let Some(run) = run.filter(|run| run.clock.is_none()) else {
        return;
    };
    run.clock = Some(0);
    let (id, others) = (run.quest, run.others);
    let trial = of(world, id, others);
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
    let others = run.others;
    let trial = of(world, id, others);
    let lingers = match (&trial.calm, &trial.party) {
        (_, Some(_)) => RESTS,
        (Some(_), None) => FADES,
        (None, None) => 0,
    };
    if let Some(party) = &trial.party {
        world.says(monster, &party.dies);
    }
    if let Some(next) = of(world, id, 0).after(others + 1) {
        return next_comes(world, layer, (id, now), &trial, next);
    }
    let calm = trial.calm;
    match calm.filter(|_| world.body_state(killer) != BODY_STATE_BERSERK) {
        Some(calm) => tell(world, &[killer], &calm),
        None => pass(world, layer, id),
    }
    over(world, layer, id, now + lingers);
}

/// The foe of the `trial` in the copy `layer` died in the second `now`, and the one of the trial
/// `next` comes: in the same copy, or everybody goes into another one later.
fn next_comes(world: &mut World, layer: Layer, (id, now): (u32, u32), trial: &Trial, next: &Trial) {
    if next.world != trial.world {
        note(world, layer, |run| run.moves = Some(now + RESTS));
        for uid in there(world, layer, id) {
            journal::time_left(world, uid, id, None);
        }
        return;
    }
    note(world, layer, |run| {
        let until = run.until.unwrap_or(begins(trial) + trial.lasts);
        run.until = (next.lasts == 0).then(|| until - now);
        run.clock = Some(0);
        run.foe = None;
        run.others += 1;
    });
}

/// Who is alive in the copy `layer` and may stay in the trial of the quest `id` goes into the one
/// that comes after so many `others`. The rest is brought back.
fn move_on(world: &mut World, layer: Layer, id: u32, others: usize) {
    let mut all = world.characters_in(layer);
    all.retain(|uid| world.player(*uid).is_some_and(|player| !player.dead));
    all.retain(|uid| party::belongs(world, *uid, id));
    if let Some(next) = open(world, id, others) {
        for uid in all {
            go_in(world, uid, next);
        }
    }
    travel::close(world, layer);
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
    let (id, others, ends) = (run.quest, run.others, run.ends);
    let (until, moves) = (run.until, run.moves);
    let trial = of(world, id, others);
    if trial.party.is_some() {
        send_away(world, layer, id, now);
    }
    let (all, there) = (world.characters_in(layer), there(world, layer, id));
    let left = if trial.party.is_some() { &all } else { &there };
    if left.is_empty() || ends.is_some_and(|ends| now >= ends) {
        return travel::close(world, layer);
    }
    if moves.is_some_and(|moves| now >= moves) {
        return move_on(world, layer, id, others + 1);
    }
    if ends.or(moves).is_some() {
        return;
    }
    if let Some(escort) = &trial.escort {
        return escort::goes_on(world, layer, (there[0], now), &trial, escort);
    }
    let dead = |uid: &u32| world.player(*uid).is_some_and(|player| player.dead);
    let lost = trial.lost.as_ref();
    if let Some(lost) = lost.filter(|_| there.iter().all(dead)) {
        tell(world, &there, lost);
        return over(world, layer, id, now + FAREWELL);
    }
    let begins = begins(&trial);
    let half = begins + trial.lasts / 2;
    let end = until.unwrap_or(begins + trial.lasts);
    if now == trial.waits {
        let Some(foe) = &trial.foe else {
            pass(world, layer, id);
            return over(world, layer, id, now);
        };
        let foe = come_up(world, layer, foe);
        note(world, layer, |run| run.foe = Some(foe));
        if now < begins {
            hold_all(world, layer, begins - now);
        }
    }
    if let Some(party) = &trial.party {
        let said = now.checked_sub(trial.waits + SPEAKS);
        let said = said.filter(|said| said % SAID == 0);
        let said = said.map(|said| (said / SAID) as usize);
        if let Some((said, text)) = said.and_then(|said| Some((said, party.says.get(said)?))) {
            let foe = world.state::<Trials>().0[&layer].foe;
            let speaker = if said % 2 == 0 {
                foe
            } else {
                all.first().copied()
            };
            world.says(speaker.expect("both are there"), text);
        }
        if now == begins {
            tell(world, &all, &party.begins);
        }
        late(
            world,
            (&all, &there),
            id,
            end.saturating_sub(now),
            &party.late,
        );
    }
    if now == begins {
        note(world, layer, |run| run.still = false);
        if trial.lasts > 0 {
            time_left(world, &there, id, trial.lasts);
        }
    }
    let since = now.checked_sub(begins).filter(|_| now < half);
    if since.is_some_and(|since| since.checked_rem(trial.every).unwrap_or(since) == 0) {
        for helper in &trial.helpers {
            come_up(world, layer, helper);
        }
    }
    if now == half && trial.party.is_none() {
        if let Some(half) = &trial.half {
            tell(world, &all, half);
        }
        time_left(world, &there, id, trial.lasts / 2);
    }
    if now == end {
        let foe = world.state::<Trials>().0[&layer].foe;
        if let Some(party) = &trial.party {
            if let Some(foe) = foe {
                world.says(foe, &party.wins);
            }
            hold_all(world, layer, FADES);
            return over(world, layer, id, now + FADES);
        }
        if trial.calm.is_none() {
            pass(world, layer, id);
        }
        over(world, layer, id, now);
    }
}

/// In which second the fight of `trial` begins: when the foe comes up, or when all is said.
fn begins(trial: &Trial) -> u32 {
    let says = trial.party.as_ref().map(|party| party.says.len() as u32);
    trial.waits + says.map_or(0, |says| SPEAKS + SAID * says)
}

/// With so many seconds `left` of it, maybe the time of the quest `id` is running out: all players
/// read one of the `texts` then, and those who are `there` for the quest see the time.
fn late(
    world: &mut World,
    (all, there): (&[u32], &[u32]),
    id: u32,
    left: u32,
    texts: &[String; 2],
) {
    let mut texts = LATE.iter().zip(texts);
    if let Some((_, text)) = texts.find(|(late, _)| **late == left) {
        tell(world, all, text);
        time_left(world, there, id, left);
    }
}

/// Nobody in the copy `layer` does anything for so many `seconds`, for its foe speaks, or who goes
/// with the character does [F OpenVSRO, e404152d5].
fn hold_all(world: &mut World, layer: Layer, seconds: u32) {
    let until = world.steps() + u64::from(seconds) * STEPS_PER_SECOND;
    let monsters = world.monsters();
    let monsters = monsters.filter(|(_, monster)| monster.position.layer == layer);
    let monsters: Vec<u32> = monsters.map(|(uid, _)| uid).collect();
    for uid in world.characters_in(layer).into_iter().chain(monsters) {
        hold(world, uid, until);
    }
    note(world, layer, |run| run.still = true);
}

/// Who is in the copy `layer` and may not stay in the trial of the quest `id` is told that in the
/// second `now`, and goes back a little later.
fn send_away(world: &mut World, layer: Layer, id: u32, now: u32) {
    for uid in world.characters_in(layer) {
        let stays = party::belongs(world, uid, id);
        let trials = &mut world.state_mut::<Trials>().0;
        let leaves = &mut trials.get_mut(&layer).expect("it goes on").leaves;
        if stays {
            leaves.remove(&uid);
            continue;
        }
        let goes = *leaves.entry(uid).or_insert(now + WARNED);
        if goes == now + WARNED {
            tell(world, &[uid], HAS_TO_GO);
        } else if goes <= now {
            let player = world.player(uid).expect("it is in there");
            travel::start_teleport(world, uid, player.character.lasting_place());
        }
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
pub(super) fn tell(world: &mut World, there: &[u32], text: &str) {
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
    let trial = of(world, id, 0);
    let mut takes: Vec<u32> = trial.supply.things.iter().map(|(item, _)| *item).collect();
    let key = trial.party.as_ref().and_then(|party| party.key.as_ref());
    takes.extend(key.map(|key| key.item));
    for uid in there(world, layer, id) {
        if !trial.gives.is_empty() || trial.party.is_some() {
            hand_in(world, uid, &takes);
            hand_over(world, uid, &trial.gives);
        }
        journal::advance(world, uid, id, |quest, deeds| {
            deeds.extend(quest.trial().map(|(goal, _)| (goal, 1)));
        });
        if trial.then != Then::Npc {
            reward::give_here(world, uid, id);
        }
        if let Then::Next(next) = trial.then {
            journal::take(world, uid, next);
            if let Some(layer) = open(world, next, 0) {
                go_in(world, uid, layer);
            }
        }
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
