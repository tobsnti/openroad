//! The game that some quests are instead of a hunt or a way: the character treats their NPC to
//! drinks until it has had just as much as it can take. Only then does it trade what it guards.
//!
//! Idea: each drink is an answer in the talk. What they are worth and what is said to them has the
//! list ([`Bet`]), so a round is only how much the NPC can take and how much it has had. It lasts
//! as long as the talk.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use packets::agent::quest::QuestNotice;

use super::gather::hand_in;
use super::talk::{last_word, say, PAGE};
use super::visit::hand_over;
use super::{journal, quest, reward, text};
use crate::features::inventory::api::{held, take, tell_gold, tell_left};
use crate::quests::{Bet, Text, Wants};
use crate::registrar::Registrar;
use crate::talk::{dismiss, Entry};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Rounds>();
    r.on_talk_end(forget);
}

/// The rounds that are on, by the unique ids of the characters.
#[derive(Default)]
struct Rounds(BTreeMap<u32, Round>);

#[derive(Clone, Copy)]
struct Round {
    /// How much the NPC can take, and how much it has had.
    limit: u32,
    had: u32,
}

fn forget(world: &mut World, uid: u32, _npc: u32) {
    world.state_mut::<Rounds>().0.remove(&uid);
}

/// The NPC of the quest `id` says `words` to the character `uid`, which can treat it from now on.
/// To one whose bag has no room for what it can win it says that before anything is drunk.
pub(super) fn begin(world: &mut World, uid: u32, id: u32, words: Option<String>) {
    let Some(bet) = quest(world, id).and_then(|quest| quest.bet.as_ref()) else {
        return dismiss(world, uid);
    };
    let [least, most, step] = bet.limit;
    if !reward::has_room(world, uid, id) {
        return full(world, uid, id);
    }
    let limit = least + step * world.chance().u32(0..=(most - least) / step);
    let round = Round { limit, had: 0 };
    world.state_mut::<Rounds>().0.insert(uid, round);
    goes_on(world, uid, id, words);
}

fn full(world: &mut World, uid: u32, id: u32) {
    let words = quest(world, id).and_then(|quest| text(quest, Text::NoRoom));
    last_word(world, uid, words);
}

/// The round of the character `uid`, and the game of the quest `id` that it is one of.
fn round(world: &World, uid: u32, id: u32) -> Option<(Bet, Round)> {
    let round = world.state::<Rounds>().0.get(&uid)?;
    Some((quest(world, id)?.bet.clone()?, *round))
}

/// How many pieces of `item` the character `uid` has.
fn has(world: &World, uid: u32, item: u32) -> u32 {
    let player = world.player(uid);
    player.map_or(0, |player| held(&player.character.bag, item))
}

/// The NPC says `words`, and the character can answer with each drink that it has. After the
/// first it can also ask for what it came for.
fn goes_on(world: &mut World, uid: u32, id: u32, words: Option<String>) {
    let Some((bet, round)) = round(world, uid, id) else {
        return dismiss(world, uid);
    };
    let drinks = (0..).zip(&bet.drinks);
    let drinks = drinks.filter(|(_, drink)| has(world, uid, drink.item) > 0);
    let offers = drinks.map(|(n, drink)| Entry::new(&drink.offered, treat, id + n * PAGE));
    let mut answers: Vec<Entry> = offers.collect();
    if round.had > 0 {
        answers.push(Entry::new(&bet.asks, ask, id));
    }
    say(world, uid, words, answers);
}

/// The character gives the NPC a drink: `about` is the number of the quest and which drink it is
/// ([`PAGE`]).
fn treat(world: &mut World, uid: u32, about: u32) {
    let (id, which) = (about % PAGE, (about / PAGE) as usize);
    let Some((mut bet, round)) = round(world, uid, id) else {
        return dismiss(world, uid);
    };
    if which >= bet.drinks.len() || has(world, uid, bet.drinks[which].item) == 0 {
        return dismiss(world, uid);
    }
    let drink = bet.drinks.swap_remove(which);
    pays(world, uid, drink.item);
    let had = round.had + drink.worth;
    let rounds = &mut world.state_mut::<Rounds>().0;
    rounds.insert(uid, Round { had, ..round });
    let words = match had.cmp(&round.limit) {
        Ordering::Greater => return loses(world, uid, Some(bet.much), bet.lost),
        Ordering::Equal => bet.enough,
        Ordering::Less if round.had == 0 => bet.first,
        Ordering::Less => drink.said,
    };
    goes_on(world, uid, id, Some(words));
}

/// The character `uid` hands over one piece of `item`.
fn pays(world: &mut World, uid: u32, item: u32) {
    let Some(session) = world.player(uid).map(|player| player.session) else {
        return;
    };
    for left in take(world, uid, item, 1) {
        tell_left(world, session, &left, 0);
    }
}

/// The game is over, and the character `uid` can begin another with the drinks that it has left.
fn loses(world: &mut World, uid: u32, words: Option<String>, lost: String) {
    tells(world, uid, lost);
    last_word(world, uid, words);
}

fn tells(world: &mut World, uid: u32, text: String) {
    if let Some(session) = world.session_of(uid) {
        world.send(session, QuestNotice { text }.into());
    }
}

/// The character asks for what it came for. Who has had just enough names its price.
fn ask(world: &mut World, uid: u32, id: u32) {
    let Some((bet, round)) = round(world, uid, id) else {
        return dismiss(world, uid);
    };
    if round.had != round.limit {
        return loses(world, uid, Some(bet.early), bet.lost);
    }
    let mut prices = (0..).zip(&bet.prices);
    let price = prices.find(|(_, price)| match price.wants {
        Wants::Item(item) => has(world, uid, item) > 0,
        Wants::Gold(_) => true,
    });
    let Some((n, price)) = price else {
        return dismiss(world, uid);
    };
    let answers = vec![
        Entry::new(&price.pays, trade, id + n * PAGE),
        Entry::new(&price.refuses, refuse, id),
    ];
    say(world, uid, Some(price.says.clone()), answers);
}

fn refuse(world: &mut World, uid: u32, id: u32) {
    let Some((bet, _)) = round(world, uid, id) else {
        return dismiss(world, uid);
    };
    loses(world, uid, None, bet.lost);
}

/// The character pays the price of the NPC, which keeps the other drinks as well, and its quest
/// is done: `about` is the number of the quest and which price it is ([`PAGE`]).
fn trade(world: &mut World, uid: u32, about: u32) {
    let (id, which) = (about % PAGE, (about / PAGE) as usize);
    let game = round(world, uid, id).filter(|(_, round)| round.had == round.limit);
    let Some((bet, gives)) = game
        .zip(quest(world, id))
        .map(|((bet, _), quest)| (bet, quest.items.clone()))
    else {
        return dismiss(world, uid);
    };
    let Some(price) = bet.prices.get(which) else {
        return dismiss(world, uid);
    };
    let owns = world.player(uid).map_or(0, |player| player.character.gold);
    let short = match price.wants {
        Wants::Item(item) => has(world, uid, item) == 0,
        Wants::Gold(gold) => owns < gold,
    };
    if short {
        return last_word(world, uid, price.poor.clone());
    }
    if !hand_over(world, uid, &gives) {
        return full(world, uid, id);
    }
    match price.wants {
        Wants::Item(item) => pays(world, uid, item),
        Wants::Gold(gold) => {
            if let Some(player) = world.player_mut(uid) {
                player.character.gold -= gold;
            }
            tell_gold(world, uid, 0);
        }
    }
    let drinks: Vec<u32> = bet.drinks.iter().map(|drink| drink.item).collect();
    hand_in(world, uid, &drinks);
    journal::finish(world, uid, id);
    tells(world, uid, bet.told);
    last_word(world, uid, Some(bet.won));
}
