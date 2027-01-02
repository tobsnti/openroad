//! How a party gets into a trial: its leader uses an item or asks the NPC, and the others are asked
//! whether they come along.
//!
//! Idea: the leader goes at once, so that nobody waits for an answer. Who says yes follows, as
//! long as the copy is open. Who did the quest before may come to help, but the trial counts only
//! for who took it. All of it is [F OpenVSRO, e404152d5].

use std::collections::BTreeMap;
use std::iter::once;

use packets::agent::ingame::{InstanceOrder, InvitePetition, PETITION_INSTANCE};

use super::{journal, quest, trial, turns};
use crate::features::inventory::api::held;
use crate::features::travel::api as travel;
use crate::layer::Layer;
use crate::question::{ask, End, Question};
use crate::quests::{Key, Quest, Trial};
use crate::registrar::{Group, Registrar};
use crate::walk::distance;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Asked>();
}

/// How far from the leader who comes along may stand.
const NEAR: f32 = 1000.0;

/// What [`World::member_class`] says of the leader of a party.
const LEADS: u8 = 2;

/// The answer of who comes along.
const YES: End = End::Answer(1);

// What the question says of the world: it is for a list of members, who are asked.
const FOR_MEMBERS: u8 = 6;
const IF_THEY_LIKE: u8 = 2;

/// Into which copy who is asked may come, by the unique ids.
#[derive(Default)]
struct Asked(BTreeMap<u32, Layer>);

/// The quest of the character `uid` into whose trial its party gets with `item`, which is its key.
fn keyed(world: &World, uid: u32, item: u32) -> Option<(&Quest, &Trial, &Key)> {
    journal::open(world, uid).find_map(|(quest, goal)| {
        let trial = goal.trial()?;
        let key = trial.party.as_ref()?.key.as_ref();
        Some((quest, trial, key.filter(|key| key.item == item)?))
    })
}

/// Whether the character `uid` gets its party into a trial with `item` now, or the key of what
/// its client shows if it does not. `None` if `item` is not for that.
pub(super) fn opens(world: &World, uid: u32, item: u32) -> Option<Result<(), &str>> {
    let (_, trial, key) = keyed(world, uid, item)?;
    let here = world.player(uid)?.character.position;
    let mut places = key.places.iter();
    let there = places.any(|(place, reach)| distance(here, *place) <= *reach);
    let away = (!there).then_some(key.elsewhere.as_str());
    let obstacle = away.or_else(|| obstacle(world, uid, trial));
    Some(obstacle.map_or(Ok(()), Err))
}

/// The key of what the player reads whose character `uid` cannot get a party into `trial`: it is in
/// none that shares its EXP and its items, does not lead it, or has a transport.
pub(super) fn obstacle<'a>(world: &World, uid: u32, trial: &'a Trial) -> Option<&'a str> {
    let party = trial.party.as_ref()?;
    let character = world.player(uid)?.character.id;
    let leads = world.member_class(Group::Party, character) == LEADS;
    let cargo = world.cargo(uid).and(trial.cargo.as_deref());
    let obstacles = [
        (!turns::in_company(world, uid)).then_some(party.alone.as_str()),
        (!leads).then_some(party.follows.as_str()),
        cargo,
    ];
    obstacles.into_iter().flatten().next()
}

/// The character `uid` used `item`. If that gets its party into a trial, they [`set_out`]. Whether
/// `item` is for that.
pub(super) fn used(world: &mut World, uid: u32, item: u32) -> bool {
    let quest = keyed(world, uid, item).map(|(quest, ..)| quest.id);
    if let Some(quest) = quest {
        set_out(world, uid, quest);
    }
    quest.is_some()
}

/// The character `leader` goes into the trial of the quest `id`, and the others of its party are
/// asked.
pub(super) fn set_out(world: &mut World, leader: u32, id: u32) {
    let quest = quest(world, id).expect("the character took it");
    let (_, trial) = quest.trial().expect("it has a trial for a party");
    let (others, trial) = (others(world, leader, quest, trial), trial.clone());
    let Some(copy) = trial::open(world, id, 0) else {
        return;
    };
    let laden = |uid: &u32| trial.cargo.is_some() && world.cargo(*uid).is_some();
    let (laden, others): (Vec<u32>, Vec<u32>) = others.into_iter().partition(laden);
    if let Some(cargo) = &trial.cargo {
        trial::tell(world, &laden, cargo);
    }
    invite(world, leader, &trial, copy, &others);
    trial::go_in(world, leader, copy);
}

/// Who else of the party of the character `leader` may come along into the `trial` of `quest`: who
/// is near, and did the quest before or has the key too, or else what the NPC handed over.
fn others(world: &World, leader: u32, quest: &Quest, trial: &Trial) -> Vec<u32> {
    let key = trial.party.as_ref().and_then(|party| party.key.as_ref());
    let things: Vec<u32> = match key {
        Some(key) => vec![key.item],
        None => trial.supply.things.iter().map(|(item, _)| *item).collect(),
    };
    let place = |uid: u32| Some(world.player(uid)?.character.position);
    let near = |uid: u32| {
        let away = place(uid).zip(place(leader)).map(|(a, b)| distance(a, b));
        away.is_some_and(|away| away <= NEAR)
    };
    let has = |uid: u32| {
        let bag = world.player(uid).map(|player| &player.character.bag);
        bag.is_some_and(|bag| things.iter().all(|item| held(bag, *item) > 0))
    };
    let may = |uid: u32| {
        let takes = journal::state(world, uid, quest.id).is_some() && has(uid);
        takes || did(world, uid, quest)
    };
    let mut others = world.comrades(leader);
    others.retain(|uid| *uid != leader && world.session_of(*uid).is_some());
    others.retain(|uid| near(*uid) && may(*uid));
    others
}

/// Whether the character `uid` did `quest` before.
fn did(world: &World, uid: u32, quest: &Quest) -> bool {
    journal::times(world, uid, &quest.code).is_some_and(|times| times > 0)
}

/// Whether the character `uid` may stay in the trial of the quest `id`: it is in a party, and
/// took the quest or did it before.
pub(super) fn belongs(world: &World, uid: u32, id: u32) -> bool {
    let character = world.player(uid).map(|player| player.character.id);
    let in_party = |character| world.member_class(Group::Party, character) > 0;
    let took = || journal::state(world, uid, id).is_some();
    let did = || quest(world, id).is_some_and(|quest| did(world, uid, quest));
    character.is_some_and(in_party) && (took() || did())
}

/// The characters `others` are asked whether they follow the character `leader` into `copy`, where
/// the `trial` is.
fn invite(world: &mut World, leader: u32, trial: &Trial, copy: Layer, others: &[u32]) {
    let members = once(&leader).chain(others);
    let members: Vec<u32> = members.filter_map(|uid| world.jid(*uid)).collect();
    let order = InstanceOrder {
        leader: world.jid(leader).unwrap_or_default(),
        kind: FOR_MEMBERS,
        subject: 0,
        entry: IF_THEY_LIKE,
        unk_u8_0d: 1,
        open: trial.open,
        empty: trial::EMPTY,
        members,
    };
    let petition = InvitePetition {
        instance: Some(order),
        ..InvitePetition::new(PETITION_INSTANCE, leader)
    };
    for uid in others {
        if ask(world, *uid, petition.clone(), answered).is_ok() {
            world.state_mut::<Asked>().0.insert(*uid, copy);
        }
    }
}

/// Who was asked comes along if it says so and can: it is alive and in the shared world, and the
/// copy still takes it.
fn answered(world: &mut World, question: Question, end: End) {
    let uid = question.target;
    let copy = world.state_mut::<Asked>().0.remove(&uid);
    let can = world.player(uid).is_some_and(|player| {
        let shared = player.character.position.layer == Layer::SHARED;
        shared && !player.dead
    });
    if let Some(copy) = copy.filter(|_| can && end == YES) {
        if travel::may_enter(world, uid, copy).is_ok() {
            trial::go_in(world, uid, copy);
        }
    }
}
